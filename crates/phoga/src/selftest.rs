//! `phoga selftest`: prove the whole path works, without a human at the keyboard.
//!
//! `doctor` checks that the pieces are present. This checks that they add up: it builds a
//! fake keyboard for phoga to grab, starts a daemon, opens an X window to act as the
//! application, types into the fake keyboard and reads what actually arrives.
//!
//! That covers everything `doctor` cannot — the grab, the engine, the keycode pool, the
//! backspaces, and the X server's own interpretation of the keycodes phoga rebound. If
//! this passes, Vietnamese typing works on this machine.

use anyhow::{bail, Context, Result};
use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, EventType, InputEvent, KeyCode};
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt, CreateWindowAux, EventMask, InputFocus, WindowClass};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::COPY_DEPTH_FROM_PARENT;

use crate::config::Config;

/// Must not be phoga's own output device name, or the daemon would skip it.
const FAKE_NAME: &str = "phoga selftest keyboard";

/// Hard limit on the whole run. The daemon holds an exclusive grab on every keyboard
/// while this executes, so a hang would lock the user out of their own machine. The
/// watchdog kills the daemon no matter what else goes wrong.
const WATCHDOG: Duration = Duration::from_secs(40);

const KEYSYM_UNICODE_BASE: u32 = 0x0100_0000;
const KEYSYM_BACKSPACE: u32 = 0xff08;

pub fn run(cfg: &Config) -> Result<()> {
    println!("phoga selftest\n");
    println!("  This grabs your keyboards for a few seconds and takes window focus.");
    println!("  Do not type while it runs.\n");

    let mut fake = FakeKeyboard::new()?;
    println!("  [ .. ] fake keyboard created, waiting for udev");
    std::thread::sleep(Duration::from_millis(600));

    let mut daemon = Daemon::start()?;
    println!(
        "  [ .. ] daemon started (pid {}), waiting for the grab",
        daemon.id()
    );
    std::thread::sleep(Duration::from_millis(1500));

    let probe = Probe::new().context("opening the probe window")?;
    println!("  [ .. ] probe window focused\n");

    let cases: &[(&str, &str)] = match cfg.method {
        phoga_engine::Method::Vni => &[("tie6ng1", "tiếng"), ("d9ai5", "đại")],
        _ => &[
            ("tieengs", "tiếng"),
            ("nuowcs", "nước"),
            ("quas", "quá"),
            ("ddaij", "đại"),
            ("ruowuj", "rượu"),
        ],
    };

    let mut failures = 0;
    for (keys, want) in cases {
        let got = probe.type_and_read(&mut fake, keys)?;
        if got == *want {
            println!("  [ ok ] {keys:<10} → {got}");
        } else {
            println!("  [FAIL] {keys:<10} → {got:?}, expected {want:?}");
            failures += 1;
        }
    }

    // Backspace has its own path through the engine, so it gets its own case.
    let got = probe.type_and_read_with_backspace(&mut fake, "tieengs", 1)?;
    if got == "tiến" {
        println!("  [ ok ] {:<10} → {got}", "+backspace");
    } else {
        println!("  [FAIL] {:<10} → {got:?}, expected \"tiến\"", "+backspace");
        failures += 1;
    }

    daemon.stop();
    println!();
    if failures == 0 {
        println!("Vietnamese typing works end to end.");
        Ok(())
    } else {
        bail!("{failures} case(s) failed")
    }
}

/// A uinput keyboard that exists only to be grabbed and typed into.
struct FakeKeyboard {
    dev: VirtualDevice,
}

impl FakeKeyboard {
    fn new() -> Result<Self> {
        let mut keys = AttributeSet::<KeyCode>::new();
        for code in 1..=248u16 {
            keys.insert(KeyCode::new(code));
        }
        let dev = VirtualDevice::builder()
            .context("opening /dev/uinput")?
            .name(FAKE_NAME)
            .with_keys(&keys)
            .context("declaring keys")?
            .build()
            .context("creating the fake keyboard")?;
        Ok(FakeKeyboard { dev })
    }

    /// Press and release one key, as a human would.
    fn tap(&mut self, k: phoga_input::Keystroke) -> Result<()> {
        if k.shift {
            self.raw(KeyCode::KEY_LEFTSHIFT, 1)?;
        }
        self.raw(k.code, 1)?;
        self.raw(k.code, 0)?;
        if k.shift {
            self.raw(KeyCode::KEY_LEFTSHIFT, 0)?;
        }
        // Typing speed. Fast enough to be a real test of the daemon, slow enough that
        // what arrives can be attributed to what was sent.
        std::thread::sleep(Duration::from_millis(12));
        Ok(())
    }

    fn raw(&mut self, code: KeyCode, value: i32) -> Result<()> {
        self.dev
            .emit(&[InputEvent::new(EventType::KEY.0, code.code(), value)])
            .context("emitting into the fake keyboard")?;
        Ok(())
    }
}

/// The daemon under test, killed on drop and by a watchdog.
struct Daemon {
    child: Child,
}

impl Daemon {
    fn start() -> Result<Self> {
        let exe = std::env::current_exe().context("finding our own binary")?;
        let child = Command::new(&exe)
            .arg("run")
            .env("RUST_LOG", "warn")
            .spawn()
            .with_context(|| format!("starting {} run", exe.display()))?;

        // Belt and braces: even a panic in this process must not leave the keyboard
        // grabbed, and `panic = "abort"` in release builds skips every destructor.
        let pid = child.id();
        std::thread::spawn(move || {
            std::thread::sleep(WATCHDOG);
            let _ = Command::new("kill")
                .arg("-TERM")
                .arg(pid.to_string())
                .status();
        });
        Ok(Daemon { child })
    }

    fn id(&self) -> u32 {
        self.child.id()
    }

    fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.stop();
    }
}

/// An X client standing in for a text field.
struct Probe {
    conn: RustConnection,
    window: u32,
}

impl Probe {
    fn new() -> Result<Self> {
        let (conn, screen_num) = x11rb::connect(None).context("connecting to X")?;
        let screen = &conn.setup().roots[screen_num];
        let window = conn.generate_id().context("allocating a window id")?;
        conn.create_window(
            COPY_DEPTH_FROM_PARENT,
            window,
            screen.root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_OUTPUT,
            screen.root_visual,
            // Key presses, and the mapping changes phoga makes: a real application
            // refreshes its keymap on MappingNotify, and so must this.
            &CreateWindowAux::new()
                .event_mask(EventMask::KEY_PRESS | EventMask::STRUCTURE_NOTIFY)
                .override_redirect(1),
        )
        .context("creating the probe window")?;
        conn.map_window(window)
            .context("mapping the probe window")?;
        conn.flush().context("flushing")?;
        std::thread::sleep(Duration::from_millis(250));

        conn.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME)
            .context("focusing the probe window")?;
        conn.flush().context("flushing")?;

        let focus = conn
            .get_input_focus()
            .context("asking who has focus")?
            .reply()
            .context("reading focus")?;
        if focus.focus != window {
            bail!(
                "could not take keyboard focus (it went to {}); a compositor may be holding it",
                focus.focus
            );
        }
        Ok(Probe { conn, window })
    }

    fn type_and_read(&self, fake: &mut FakeKeyboard, keys: &str) -> Result<String> {
        self.type_and_read_with_backspace(fake, keys, 0)
    }

    /// Type `keys`, then `backspaces` backspaces, and return the text that arrived.
    fn type_and_read_with_backspace(
        &self,
        fake: &mut FakeKeyboard,
        keys: &str,
        backspaces: usize,
    ) -> Result<String> {
        self.drain();
        for c in keys.chars() {
            let k = phoga_input::keyboard::from_char(c)
                .with_context(|| format!("{c:?} is not on a US layout"))?;
            fake.tap(k)?;
        }
        for _ in 0..backspaces {
            fake.tap(phoga_input::Keystroke {
                code: KeyCode::KEY_BACKSPACE,
                shift: false,
            })?;
        }
        // Let the last edit land: a keycode-pool miss costs an X round trip plus the
        // configured settle time.
        std::thread::sleep(Duration::from_millis(400));
        let text = self.collect();

        // Clear the daemon's word buffer so cases cannot bleed into each other.
        fake.tap(phoga_input::Keystroke {
            code: KeyCode::KEY_SPACE,
            shift: false,
        })?;
        std::thread::sleep(Duration::from_millis(80));
        self.drain();
        Ok(text)
    }

    fn drain(&self) {
        while let Ok(Some(_)) = self.conn.poll_for_event() {}
    }

    /// Replay the key presses that arrived into a buffer, the way a text field would.
    fn collect(&self) -> String {
        let mut out = String::new();
        let deadline = Instant::now() + Duration::from_millis(200);
        while Instant::now() < deadline {
            let Ok(Some(event)) = self.conn.poll_for_event() else {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            };
            if let Event::KeyPress(e) = event {
                // Resolve the keycode now rather than from a cached map: phoga rebinds
                // keycodes as it goes, and the whole point is to read what the server
                // currently believes they mean.
                let shift = e.state.contains(x11rb::protocol::xproto::KeyButMask::SHIFT);
                match self.keysym(e.detail, shift) {
                    Some(KEYSYM_BACKSPACE) => {
                        out.pop();
                    }
                    Some(ks) if ks >= KEYSYM_UNICODE_BASE => {
                        if let Some(c) = char::from_u32(ks - KEYSYM_UNICODE_BASE) {
                            out.push(c);
                        }
                    }
                    Some(ks) if (0x20..0x100).contains(&ks) => {
                        if let Some(c) = char::from_u32(ks) {
                            out.push(c);
                        }
                    }
                    _ => {}
                }
            }
        }
        out
    }

    fn keysym(&self, keycode: u8, shift: bool) -> Option<u32> {
        let map = self
            .conn
            .get_keyboard_mapping(keycode, 1)
            .ok()?
            .reply()
            .ok()?;
        let per = map.keysyms_per_keycode as usize;
        if per == 0 {
            return None;
        }
        let level = if shift && per > 1 { 1 } else { 0 };
        let sym = *map.keysyms.get(level)?;
        // A key with nothing at the shifted level still produces the unshifted keysym.
        if sym == x11rb::NO_SYMBOL {
            map.keysyms
                .first()
                .copied()
                .filter(|s| *s != x11rb::NO_SYMBOL)
        } else {
            Some(sym)
        }
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        let _ = self.conn.destroy_window(self.window);
        let _ = self.conn.flush();
    }
}
