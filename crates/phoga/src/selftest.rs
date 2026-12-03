//! `phoga selftest`: prove the whole path works, without a human at the keyboard and
//! without disturbing the session it runs in.
//!
//! `doctor` checks that the pieces are present. This checks that they add up: it builds a
//! fake keyboard for a throwaway daemon to grab, types into it, and reads back the keys
//! that daemon emits — resolving each one against the live X keyboard mapping, which is
//! the question that matters. Does the X server agree that this keycode means `ế`?
//!
//! # Staying out of the way
//!
//! An earlier version of this test took keyboard focus with a 1×1 window and read
//! `KeyPress` events. It worked, and it was unusable: for as long as it ran, everything
//! the person at the machine typed went into an invisible window instead of their editor,
//! so their desktop appeared to hang. Worse, their keystrokes landed in the test and
//! corrupted its results — a measurement that destroys what it measures.
//!
//! So this version touches nothing:
//!
//! - The daemon under test runs with `--only-device`, restricted to the fake keyboard. The
//!   real keyboards are never grabbed, so typing keeps working normally throughout.
//! - Its output is intercepted with `EVIOCGRAB` on its own virtual keyboard, at the kernel
//!   level, so the X server never receives it and nothing is typed into any application.
//! - No window is created and focus is never changed.
//!
//! What this does not cover is the last hop, X server to toolkit to text field.
//!
//! # The window between creating a keyboard and it being grabbed
//!
//! The fake keyboard is a real input device the moment it is created, so until the daemon
//! grabs it, anything typed on it goes straight to the X server and into whoever has
//! focus. Sleeping and hoping is not good enough — and when it is not enough, the symptom
//! is both a bogus failure *and* junk text in someone's editor. So the test waits for
//! proof: the daemon's `/proc/<pid>/fd` must contain the fake keyboard's node before a
//! single key is sent.

use anyhow::{bail, Context, Result};
use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, Device, EventSummary, EventType, InputEvent, KeyCode};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use x11rb::protocol::xproto::ConnectionExt;
use x11rb::rust_connection::RustConnection;

use crate::config::Config;

/// The fake keyboard's name. Every daemon ignores it except one started with
/// `--only-device` naming it, which is how this test gets exclusive use.
const FAKE_NAME: &str = phoga_input::devices::SELFTEST_NAME;

/// The daemon's output device, which this test intercepts.
const SINK_NAME: &str = phoga_input::devices::SELFTEST_SINK_NAME;

/// Hard limit on the daemon's life. It is restricted to the fake keyboard, so a hang
/// cannot lock anyone out — but it would still be a stray process holding a uinput device.
const WATCHDOG: Duration = Duration::from_secs(25);

const KEYSYM_UNICODE_BASE: u32 = 0x0100_0000;

pub fn run(cfg: &Config) -> Result<()> {
    println!("phoga selftest");
    println!("  Your keyboards are not touched and focus is not changed.\n");

    let mut fake = FakeKeyboard::new()?;
    let node = wait_for_node(FAKE_NAME, Duration::from_secs(3))?;

    let mut daemon = Daemon::start()?;
    let sink =
        Sink::open(Duration::from_secs(5)).context("intercepting the daemon's virtual keyboard")?;

    // Nothing may be typed until the daemon holds the fake keyboard, or the keystrokes
    // reach the X server and land in whatever window has focus.
    wait_until_grabbed(daemon.id(), &node, Duration::from_secs(5))?;
    let taps = warm_up(&mut fake, &sink)?;
    println!(
        "  daemon pid {}, keyboard grabbed, output intercepted, pipe live after {taps} tap(s)\n",
        daemon.id()
    );

    let cases: &[(&str, &str)] = match cfg.method {
        phoga_engine::Method::Vni => &[("tie6ng1", "tiếng"), ("d9ai5", "đại")],
        _ => &[
            ("tieengs", "tiếng"),
            ("nuowcs", "nước"),
            ("quas", "quá"),
            ("ddaij", "đại"),
            ("ruowuj", "rượu"),
            ("nguoiwf", "người"),
            ("hoaf", "hòa"),
            ("soongs", "sống"),
            ("cuxng", "cũng"),
            ("maast", "mất"),
            ("cuoois", "cuối"),
        ],
    };

    let mut failures = 0;
    for (keys, want) in cases {
        let got = run_case(&mut fake, &sink, keys, &[])?;
        failures += report(keys, &got, want);
    }

    // Fast typing: keys overlap.
    if cfg.method != phoga_engine::Method::Vni {
        for (keys, want) in [
            ("soongs", "sống"),
            ("cuxng", "cũng"),
            ("maast", "mất"),
            ("tieesng", "tiếng"),
        ] {
            let got = run_rollover(&mut fake, &sink, keys)?;
            failures += report(&format!("{keys} fast"), &got, want);
        }
    }

    // Backspace has its own path through the engine.
    let got = run_case(&mut fake, &sink, "tieengs", &[KeyCode::KEY_BACKSPACE])?;
    failures += report("+backspace", &got, "tiến");

    if cfg.method == phoga_engine::Method::Telex {
        let got = run_case(&mut fake, &sink, "ww", &[])?;
        failures += report("ww", &got, "w");
        for (keys, want) in [("Tieengs", "Tiếng"), ("VIEEJT", "VIỆT"), ("DDaij", "Đại")] {
            let got = run_case(&mut fake, &sink, keys, &[])?;
            failures += report(keys, &got, want);
        }
        // Caps Lock: the same keys in capitals, and Shift gives lowercase back.
        let caps = phoga_input::Keystroke {
            code: KeyCode::KEY_CAPSLOCK,
            shift: false,
        };
        fake.tap(caps)?;
        let got = run_case(&mut fake, &sink, "tieengs", &[])?;
        failures += report("Caps tieengs", &got, "TIẾNG");
        let got = run_case(&mut fake, &sink, "xin", &[])?;
        failures += report("Caps xin", &got, "XIN");
        let got = run_case(&mut fake, &sink, "Xin", &[])?;
        failures += report("Caps Xin", &got, "xIN");
        fake.tap(caps)?;
        let got = run_case(&mut fake, &sink, "xin", &[])?;
        failures += report("Caps off", &got, "xin");

        // Auto-restore is off by default, so an English word is left as composed...
        let got = run_case(&mut fake, &sink, "windows", &[KeyCode::KEY_SPACE])?;
        failures += report("windows␣", &got, "wíndow ");
        // ...and the undo key still gives it back.
        let tail = [KeyCode::KEY_SPACE, KeyCode::KEY_ESC];
        let got = run_case(&mut fake, &sink, "windows", &tail)?;
        failures += report("windows␣+Esc", &got, "windows ");
        // One that looks Vietnamese needs the undo key: mid-word...
        let got = run_case(&mut fake, &sink, "test", &[KeyCode::KEY_ESC])?;
        failures += report("test+Esc", &got, "test");
        // ...or just after the space.
        let tail = [KeyCode::KEY_SPACE, KeyCode::KEY_ESC];
        let got = run_case(&mut fake, &sink, "is", &tail)?;
        failures += report("is␣+Esc", &got, "is ");
        // And real Vietnamese is left exactly as composed.
        let got = run_case(&mut fake, &sink, "thuowr", &[KeyCode::KEY_SPACE])?;
        failures += report("thuowr␣", &got, "thuở ");
    }

    // Unplug the keyboard and plug it back in.
    //
    // This is the one case that passing the others does not imply. A grab dies with its
    // device, so a daemon that only enumerated at startup keeps running happily and
    // silently stops composing — everything still types, just in ASCII. Any USB reset
    // does this, including the idle-reset watchdogs people run for flaky wireless
    // keyboards, so on some machines it happens every few minutes.
    //
    // The tell is specific: a failure here returns the raw keystrokes, `tieengs`.
    drop(fake);
    std::thread::sleep(Duration::from_millis(300));
    let mut fake = FakeKeyboard::new().context("recreating the fake keyboard")?;
    let node = wait_for_node(FAKE_NAME, Duration::from_secs(3))?;
    // Waiting for the regrab *is* the assertion: before the supervisor existed this
    // never happened, and the wait would time out rather than quietly type ASCII.
    let regrabbed = wait_until_grabbed(daemon.id(), &node, Duration::from_secs(5));
    match regrabbed {
        Ok(()) => {
            warm_up(&mut fake, &sink)?;
            let got = run_case(&mut fake, &sink, "tieengs", &[])?;
            failures += report("replugged", &got, "tiếng");
        }
        Err(e) => {
            println!(
                "  [FAIL] {:<11} the daemon never regrabbed it: {e:#}",
                "replugged"
            );
            failures += 1;
        }
    }

    daemon.stop();
    println!();
    if failures == 0 {
        println!("Vietnamese typing works: engine, keycode pool, backspace and replug.");
        Ok(())
    } else {
        bail!("{failures} case(s) failed")
    }
}

fn report(label: &str, got: &str, want: &str) -> usize {
    if got == want {
        println!("  [ ok ] {label:<11} → {got}");
        0
    } else {
        println!("  [FAIL] {label:<11} → {got:?}, expected {want:?}");
        1
    }
}

/// Tap the space bar until one makes it all the way through the daemon.
///
/// Holding the device open is not quite the same as being ready to read it. Rather than
/// guess at a delay, send a key that changes nothing — space only resets the word
/// buffer — until it is seen coming out the other end, and report how many it took.
fn warm_up(fake: &mut FakeKeyboard, sink: &Sink) -> Result<usize> {
    for attempt in 1..=20 {
        sink.reset();
        fake.tap(phoga_input::Keystroke {
            code: KeyCode::KEY_SPACE,
            shift: false,
        })?;
        std::thread::sleep(Duration::from_millis(60));
        if sink.presses() > 0 {
            return Ok(attempt);
        }
    }
    bail!("no key made it through the daemon in 20 attempts")
}

/// Type `keys`, then the `tail` keys, and return the text the daemon produced.
fn run_case(fake: &mut FakeKeyboard, sink: &Sink, keys: &str, tail: &[KeyCode]) -> Result<String> {
    sink.reset();
    for c in keys.chars() {
        let k = phoga_input::keyboard::from_char(c)
            .with_context(|| format!("{c:?} is not on a US layout"))?;
        fake.tap(k)?;
    }
    for code in tail {
        fake.tap(phoga_input::Keystroke {
            code: *code,
            shift: false,
        })?;
    }

    // Let the last edit land: a pool miss costs an X round trip plus the settle time, and
    // a long edit is paced.
    std::thread::sleep(Duration::from_millis(350));
    let text = sink.text();

    // Clear the daemon's word buffer so cases cannot bleed into each other.
    fake.tap(phoga_input::Keystroke {
        code: KeyCode::KEY_SPACE,
        shift: false,
    })?;
    std::thread::sleep(Duration::from_millis(60));
    Ok(text)
}

/// Type `keys` the way a fast typist does: each key goes down before the one before it
/// comes up. This is what exposed a daemon that let a letter's own key through and then
/// retyped that letter while it was still held — the kernel drops a press of a key that
/// is already down, so `soongs` came out `sốn`.
fn run_rollover(fake: &mut FakeKeyboard, sink: &Sink, keys: &str) -> Result<String> {
    sink.reset();
    let mut prev: Option<KeyCode> = None;
    for c in keys.chars() {
        let k = phoga_input::keyboard::from_char(c)
            .with_context(|| format!("{c:?} is not on a US layout"))?;
        // The same key twice cannot overlap with itself: it has to come up first.
        if prev == Some(k.code) {
            fake.raw(k.code, 0)?;
            prev = None;
        }
        fake.raw(k.code, 1)?;
        std::thread::sleep(Duration::from_millis(8));
        if let Some(p) = prev.take() {
            fake.raw(p, 0)?;
        }
        std::thread::sleep(Duration::from_millis(8));
        prev = Some(k.code);
    }
    if let Some(p) = prev {
        fake.raw(p, 0)?;
    }
    std::thread::sleep(Duration::from_millis(350));
    let text = sink.text();
    fake.tap(phoga_input::Keystroke {
        code: KeyCode::KEY_SPACE,
        shift: false,
    })?;
    std::thread::sleep(Duration::from_millis(60));
    Ok(text)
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
        std::thread::sleep(Duration::from_millis(10));
        Ok(())
    }

    fn raw(&mut self, code: KeyCode, value: i32) -> Result<()> {
        self.dev
            .emit(&[InputEvent::new(EventType::KEY.0, code.code(), value)])
            .context("emitting into the fake keyboard")?;
        Ok(())
    }
}

/// What the daemon has typed, as a text field would show it.
#[derive(Default)]
struct Screen {
    text: String,
    shift: bool,
    caps: bool,
    /// Key presses seen since the last reset, of any kind.
    presses: usize,
}

/// The daemon's virtual keyboard, grabbed so its output goes nowhere else.
///
/// Read by a dedicated thread that blocks on the device. The kernel keeps only about 64
/// events per reader, so a reader that polls every few milliseconds loses events during a
/// long edit and reports failures the daemon did not commit. Reading as events arrive
/// also means each keycode is resolved against the X keymap while the answer is current,
/// which matters because the pool rebinds keycodes as it goes.
struct Sink {
    screen: Arc<Mutex<Screen>>,
}

impl Sink {
    /// Wait for the daemon's virtual keyboard to appear, then take it.
    fn open(timeout: Duration) -> Result<Self> {
        let deadline = Instant::now() + timeout;
        let mut device = loop {
            if let Some(path) = find_device(SINK_NAME) {
                let mut device =
                    Device::open(&path).with_context(|| format!("opening {}", path.display()))?;
                // The point of the whole exercise: with this grab, nothing the daemon
                // types reaches the X server, so nothing lands in anyone's editor.
                device
                    .grab()
                    .with_context(|| format!("grabbing {}", path.display()))?;
                break device;
            }
            if Instant::now() > deadline {
                bail!("the daemon never created its virtual keyboard");
            }
            std::thread::sleep(Duration::from_millis(50));
        };

        let keymap = Keymap::connect()?;
        let screen = Arc::new(Mutex::new(Screen::default()));
        let shared = Arc::clone(&screen);
        let trace = std::env::var_os("PHOGA_TRACE").is_some();
        // Two stages. The first does nothing but empty the kernel's queue, because that
        // queue is short and anything slower than a bare read loses events. The second
        // asks the X server what each keycode means, which is a round trip per key.
        let (tx, rx) = std::sync::mpsc::channel::<(KeyCode, i32)>();
        std::thread::spawn(move || loop {
            // Ends when the daemon exits and its device disappears.
            let Ok(events) = device.fetch_events() else {
                return;
            };
            for ev in events {
                if let EventSummary::Key(_, code, value) = ev.destructure() {
                    if tx.send((code, value)).is_err() {
                        return;
                    }
                }
            }
        });
        std::thread::spawn(move || {
            for (code, value) in rx {
                // Resolve before taking the lock, so readers of the screen never wait on X.
                // Caps Lock flips Shift for letter keys, as the X server would.
                let shift = {
                    let scr = shared.lock().unwrap();
                    let letter = phoga_input::keyboard::to_char(code, false)
                        .is_some_and(|c| c.is_ascii_alphabetic());
                    scr.shift ^ (scr.caps && letter)
                };
                let is_char_key = value == 1
                    && !matches!(
                        code,
                        KeyCode::KEY_LEFTSHIFT
                            | KeyCode::KEY_RIGHTSHIFT
                            | KeyCode::KEY_BACKSPACE
                            | KeyCode::KEY_CAPSLOCK
                    );
                let c = if is_char_key {
                    keymap.char_for(code, shift)
                } else {
                    None
                };
                if trace && value == 1 {
                    eprintln!("    out: {code:?} -> {c:?}");
                }
                let mut scr = shared.lock().unwrap();
                if value == 1 {
                    scr.presses += 1;
                }
                match code {
                    KeyCode::KEY_LEFTSHIFT | KeyCode::KEY_RIGHTSHIFT => scr.shift = value != 0,
                    KeyCode::KEY_CAPSLOCK if value == 1 => scr.caps = !scr.caps,
                    KeyCode::KEY_CAPSLOCK => {}
                    KeyCode::KEY_BACKSPACE if value == 1 => {
                        scr.text.pop();
                    }
                    _ => {
                        if let Some(c) = c {
                            scr.text.push(c);
                        }
                    }
                }
            }
        });
        Ok(Sink { screen })
    }

    fn reset(&self) {
        // Caps Lock outlives a case, like it outlives a word on a real keyboard.
        let mut scr = self.screen.lock().unwrap();
        *scr = Screen {
            caps: scr.caps,
            ..Screen::default()
        };
    }

    fn text(&self) -> String {
        self.screen.lock().unwrap().text.clone()
    }

    fn presses(&self) -> usize {
        self.screen.lock().unwrap().presses
    }
}

/// A read-only view of the X keyboard mapping.
///
/// This is the half of the test that cannot be faked: phoga types Vietnamese by binding
/// keysyms to spare keycodes, and the only authority on what a keycode now means is the
/// X server itself.
struct Keymap {
    conn: RustConnection,
}

impl Keymap {
    fn connect() -> Result<Self> {
        let (conn, _) = x11rb::connect(None).context("connecting to X")?;
        Ok(Keymap { conn })
    }

    fn char_for(&self, code: KeyCode, shift: bool) -> Option<char> {
        // X11 keycode `n` is Linux evdev keycode `n - 8`.
        let x_keycode = u8::try_from(code.code() + 8).ok()?;
        let map = self
            .conn
            .get_keyboard_mapping(x_keycode, 1)
            .ok()?
            .reply()
            .ok()?;
        let per = map.keysyms_per_keycode as usize;
        let level = if shift && per > 1 { 1 } else { 0 };
        let mut sym = *map.keysyms.get(level)?;
        if sym == x11rb::NO_SYMBOL {
            sym = *map.keysyms.first()?;
        }
        if sym >= KEYSYM_UNICODE_BASE {
            char::from_u32(sym - KEYSYM_UNICODE_BASE)
        } else if (0x20..0x100).contains(&sym) {
            char::from_u32(sym)
        } else {
            None
        }
    }
}

/// Wait for a device with this name to show up in `/dev/input`.
fn wait_for_node(name: &str, timeout: Duration) -> Result<PathBuf> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(path) = find_device(name) {
            return Ok(path);
        }
        if Instant::now() > deadline {
            bail!("{name} never appeared in /dev/input");
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Wait until the daemon has the device open, which means it has grabbed it.
///
/// Reading the daemon's open file descriptors is a direct observation of the thing that
/// matters, where a sleep is only a guess. It is also what turns the replug case into a
/// real assertion rather than a hopeful pause.
fn wait_until_grabbed(pid: u32, path: &Path, timeout: Duration) -> Result<()> {
    let deadline = Instant::now() + timeout;
    loop {
        if holds_open(pid, path) {
            // The grab lands with the open, but give the daemon a moment to get back to
            // reading before the first key is sent.
            std::thread::sleep(Duration::from_millis(80));
            return Ok(());
        }
        if Instant::now() > deadline {
            bail!("pid {pid} never opened {}", path.display());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn holds_open(pid: u32, path: &Path) -> bool {
    let Ok(dir) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
        return false;
    };
    dir.flatten()
        .any(|e| std::fs::read_link(e.path()).is_ok_and(|target| target == path))
}

/// The `/dev/input` node of a device with this exact name.
fn find_device(name: &str) -> Option<PathBuf> {
    let dir = std::fs::read_dir("/dev/input").ok()?;
    for entry in dir.flatten() {
        let base = entry.file_name().into_string().ok()?;
        if !base.starts_with("event") {
            continue;
        }
        let sysfs = format!("/sys/class/input/{base}/device/name");
        if std::fs::read_to_string(sysfs).is_ok_and(|n| n.trim() == name) {
            return Some(entry.path());
        }
    }
    None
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
            // The safety belt: this daemon can only ever grab the fake keyboard, so it
            // cannot take over the keyboard someone is typing on.
            .arg("--only-device")
            .arg(FAKE_NAME)
            // A second icon appearing in the panel for ten seconds would just be
            // confusing, and the indicator is not what is under test here.
            .arg("--no-tray")
            // Give this daemon's output a name of its own, so the sink cannot grab a
            // service daemon's virtual keyboard by mistake and swallow the user's typing.
            .arg("--virtual-name")
            .arg(SINK_NAME)
            // The cases below describe the defaults, so the daemon under test must not
            // pick up whatever the person running this has in their own config file.
            .env(
                "XDG_CONFIG_HOME",
                std::env::temp_dir().join(format!("phoga-selftest-{}", std::process::id())),
            )
            // Pass the parent's level through so the daemon can be debugged from here.
            .env(
                "RUST_LOG",
                std::env::var("RUST_LOG").unwrap_or_else(|_| "warn".into()),
            )
            .spawn()
            .with_context(|| format!("starting {} run", exe.display()))?;

        // Belt and braces: `panic = "abort"` in release builds skips every destructor.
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
