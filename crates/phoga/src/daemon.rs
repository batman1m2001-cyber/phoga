//! The event loop: grab the keyboards, decide what each key means, type the result.

use anyhow::{bail, Context, Result};
use evdev::{EventSummary, KeyCode};
use phoga_engine::{Engine, Transform};
use phoga_input::{devices, keyboard, CharResolver, Mods, VirtualKeyboard};
use phoga_x11::Pool;
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::config::Config;
use crate::hotkey::{Hotkey, Watcher};

/// Something that happened and the loop has to react to.
enum Ev {
    /// A key event from a grabbed keyboard: `(code, value)`, value 1 press, 0 release,
    /// 2 auto-repeat.
    Key(KeyCode, i32),
    /// A mouse button went down somewhere, so the caret probably moved.
    Click,
}

/// How often to look for keyboards that have appeared or come back.
const RESCAN: Duration = Duration::from_millis(500);

/// Keeps every keyboard grabbed, including the ones that show up later.
///
/// Enumerating once at startup is not enough, and not just for the obvious reason that
/// people plug keyboards in. A USB device that is reset — by a flaky dongle, a power-save
/// quirk, or a user-installed watchdog that re-plugs an idle wireless keyboard — vanishes
/// from `/dev/input` and comes back as a fresh node. Its grab dies with it, and a daemon
/// that only scanned at startup silently stops composing from then on, with the keyboard
/// still working perfectly. That failure is invisible: everything types, just in ASCII.
#[derive(Clone)]
struct Supervisor {
    tx: Sender<Ev>,
    /// evdev node basename → the device name it had when we last dealt with it.
    ///
    /// Keyed by name as well as path because a reset device reuses its node number: the
    /// path alone cannot tell "already grabbed" from "a different device, same node".
    known: Arc<Mutex<HashMap<String, String>>>,
    ignore: Vec<String>,
    only: Vec<String>,
}

impl Supervisor {
    fn new(tx: Sender<Ev>, ignore: Vec<String>, only: Vec<String>) -> Self {
        Supervisor {
            tx,
            known: Arc::new(Mutex::new(HashMap::new())),
            ignore,
            only,
        }
    }

    /// Should this device be touched at all?
    fn wanted(&self, name: &str) -> bool {
        if !self.only.is_empty() {
            return self.only.iter().any(|p| name.contains(p.as_str()));
        }
        !self.ignore.iter().any(|p| name.contains(p.as_str()))
    }

    /// Grab every keyboard and watch every pointer we have not already dealt with.
    /// Returns how many keyboards were newly grabbed.
    fn scan(&self) -> usize {
        let Ok(dir) = std::fs::read_dir("/dev/input") else {
            return 0;
        };
        let mut nodes: Vec<String> = dir
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.starts_with("event"))
            .collect();
        nodes.sort();

        let mut added = 0;
        for base in nodes {
            let name = sysfs_name(&base).unwrap_or_default();
            if self.known.lock().unwrap().get(&base) == Some(&name) {
                continue;
            }
            // Record it before deciding what it is, so a device that turns out to be
            // neither keyboard nor pointer is not reopened twice a second forever.
            self.known
                .lock()
                .unwrap()
                .insert(base.clone(), name.clone());

            if name == devices::VIRTUAL_NAME {
                continue;
            }
            if !self.wanted(&name) {
                log::debug!("not touching {name} ({base})");
                continue;
            }

            let path = PathBuf::from("/dev/input").join(&base);
            let found = match devices::open(&path) {
                Ok(f) => f,
                Err(e) => {
                    // Probably disappeared between the listing and the open. Forget it so
                    // the next scan tries again.
                    log::debug!("{base}: {e:#}");
                    self.forget(&base);
                    continue;
                }
            };

            if devices::is_typing_keyboard(&found.device) {
                if self.grab(found, &base) {
                    added += 1;
                }
            } else if devices::is_pointer(&found.device) {
                self.watch_pointer(found, &base);
            }
        }
        added
    }

    /// Let this node be considered again on the next scan.
    fn forget(&self, base: &str) {
        self.known.lock().unwrap().remove(base);
    }

    fn grab(&self, found: devices::Found, base: &str) -> bool {
        let mut device = found.device;
        if let Err(e) = device.grab() {
            // Not fatal: another process may hold the grab, and the other keyboards are
            // still worth having.
            log::warn!("cannot grab {} ({base}): {e}", found.name);
            self.forget(base);
            return false;
        }
        log::info!("grabbed {} ({})", found.name, found.path.display());

        let tx = self.tx.clone();
        let known = Arc::clone(&self.known);
        let base = base.to_string();
        let name = found.name.clone();
        std::thread::spawn(move || {
            loop {
                match device.fetch_events() {
                    Ok(events) => {
                        for ev in events {
                            if let EventSummary::Key(_, code, value) = ev.destructure() {
                                if tx.send(Ev::Key(code, value)).is_err() {
                                    return;
                                }
                            }
                        }
                    }
                    Err(e) => {
                        log::warn!("lost {name} ({base}): {e}");
                        // Drop it from the known set so the supervisor regrabs it when it
                        // comes back, which for a reset device is a second later.
                        known.lock().unwrap().remove(&base);
                        return;
                    }
                }
            }
        });
        true
    }

    /// Pointers are watched, never grabbed: phoga has no business intercepting clicks, it
    /// only needs to know the caret moved so the word in progress is dropped.
    fn watch_pointer(&self, found: devices::Found, base: &str) {
        let mut device = found.device;
        let tx = self.tx.clone();
        let known = Arc::clone(&self.known);
        let base = base.to_string();
        std::thread::spawn(move || loop {
            match device.fetch_events() {
                Ok(events) => {
                    for ev in events {
                        if let EventSummary::Key(_, _, 1) = ev.destructure() {
                            if tx.send(Ev::Click).is_err() {
                                return;
                            }
                        }
                    }
                }
                Err(_) => {
                    known.lock().unwrap().remove(&base);
                    return;
                }
            }
        });
    }
}

/// A device's name straight from sysfs, so we can tell devices apart without opening them.
fn sysfs_name(base: &str) -> Option<String> {
    let path = format!("/sys/class/input/{base}/device/name");
    Some(std::fs::read_to_string(path).ok()?.trim().to_string())
}

pub struct Daemon {
    engine: Engine,
    pool: Pool,
    vkbd: VirtualKeyboard,
    mods: Mods,
    /// Modifier keycodes currently held down, so they can be lifted around an edit.
    ///
    /// Keycodes rather than the booleans in [`Mods`] because releasing the modifier the
    /// user is actually holding matters: lifting `KEY_LEFTSHIFT` when they are holding
    /// the right one leaves the display server thinking shift is still down.
    held: BTreeSet<KeyCode>,
    /// Key presses phoga swallowed, whose releases must be swallowed too.
    consumed: BTreeSet<KeyCode>,
    toggle: Watcher,
}

impl Daemon {
    pub fn new(cfg: &Config) -> Result<Self> {
        let hotkey = Hotkey::parse(&cfg.toggle)?;
        let pool = Pool::connect(Duration::from_millis(cfg.remap_settle_ms))?;
        log::info!("X11 keycode pool: {} slots", pool.capacity());

        let vkbd = VirtualKeyboard::new()?;
        // The pool reads the keyboard mapping, and creating the virtual keyboard makes
        // the X server rebuild it. Doing it in this order and then reapplying means the
        // bindings survive our own device showing up.
        let mut daemon = Daemon {
            engine: Engine::new(cfg.engine()),
            pool,
            vkbd,
            mods: Mods::default(),
            held: BTreeSet::new(),
            consumed: BTreeSet::new(),
            toggle: Watcher::new(hotkey),
        };
        daemon.pool.reapply()?;
        daemon.engine.set_enabled(cfg.enabled_at_start);
        Ok(daemon)
    }

    /// Grab every keyboard and run.
    pub fn run(&mut self, cfg: &Config) -> Result<()> {
        let (tx, rx) = channel();
        let supervisor = Supervisor::new(tx, cfg.ignore_devices.clone(), cfg.only_devices.clone());
        if !cfg.only_devices.is_empty() {
            log::info!("restricted to keyboards matching {:?}", cfg.only_devices);
        }
        let grabbed = supervisor.scan();
        if grabbed == 0 {
            // Nothing will be typed, so do not leave Vietnamese keysyms sitting in
            // someone's keymap on the way out.
            let _ = self.pool.release();
            bail!("no keyboard to grab");
        }
        log::info!(
            "phoga is running on {grabbed} keyboard(s); Vietnamese is {}",
            if self.engine.is_enabled() {
                "on"
            } else {
                "off"
            }
        );

        // Keep looking. A keyboard that is unplugged, reset or added later must be picked
        // up without a restart; see `Supervisor`.
        let rescanner = supervisor.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(RESCAN);
            rescanner.scan();
        });

        self.pump(rx)
    }

    fn pump(&mut self, rx: Receiver<Ev>) -> Result<()> {
        for ev in rx {
            match ev {
                Ev::Click => self.engine.reset(),
                Ev::Key(code, value) => {
                    if let Err(e) = self.on_key(code, value) {
                        // A failed edit must not take the daemon down: the keyboard is
                        // grabbed, so exiting here would strand the user mid-sentence.
                        log::error!("handling {code:?}: {e:#}");
                        self.engine.reset();
                    }
                }
            }

            // Someone else reloaded the layout and may have wiped the pool.
            if self.pool.mapping_changed() {
                log::info!("keyboard mapping changed, restoring the keycode pool");
                if let Err(e) = self.pool.reapply() {
                    log::error!("restoring the keycode pool: {e:#}");
                }
            }
        }
        Ok(())
    }

    fn on_key(&mut self, code: KeyCode, value: i32) -> Result<()> {
        if keyboard::is_modifier(code) {
            self.mods.update(code, value);
            if code != KeyCode::KEY_CAPSLOCK {
                if value == 0 {
                    self.held.remove(&code);
                } else {
                    self.held.insert(code);
                }
            }
            let fired = self.toggle.on_key(code, value, &self.mods);
            self.vkbd.raw(code, value)?;
            if fired {
                self.flip();
            }
            return Ok(());
        }

        if self.toggle.on_key(code, value, &self.mods) {
            self.flip();
            self.consumed.insert(code);
            return Ok(());
        }

        // Releases: swallow the ones whose press phoga swallowed, pass the rest.
        if value == 0 {
            if self.consumed.remove(&code) {
                return Ok(());
            }
            return self.vkbd.raw(code, value);
        }

        // Auto-repeat. Holding a key means the user wants that literal key over and over,
        // not a diacritic: held `a` is `aaaa`, not `â`. Dropping the buffer also makes a
        // held backspace delete Vietnamese characters one at a time, which is right,
        // because every character phoga emits is a single code point.
        if value == 2 {
            self.engine.reset();
            return self.vkbd.raw(code, value);
        }

        if self.mods.is_chord() {
            self.engine.reset();
            return self.vkbd.raw(code, value);
        }

        if code == KeyCode::KEY_BACKSPACE {
            return match self.engine.backspace() {
                Some(t) => {
                    self.consumed.insert(code);
                    self.apply(&t)
                }
                None => self.vkbd.raw(code, value),
            };
        }

        if keyboard::breaks_word(code) {
            self.engine.reset();
            return self.vkbd.raw(code, value);
        }

        let Some(ch) = self.typed_char(code) else {
            self.engine.reset();
            return self.vkbd.raw(code, value);
        };

        if !self.engine.composes(ch) {
            // Punctuation, or a digit under Telex: a word break that still has to be typed.
            self.engine.reset();
            return self.vkbd.raw(code, value);
        }

        let t = self.engine.key(ch);
        self.consumed.insert(code);
        self.apply(&t)
    }

    /// The character this keycode produces right now, Caps Lock included.
    fn typed_char(&self, code: KeyCode) -> Option<char> {
        let mut ch = keyboard::to_char(code, self.mods.shift)?;
        if self.mods.caps && ch.is_ascii_alphabetic() {
            ch = if self.mods.shift {
                ch.to_ascii_lowercase()
            } else {
                ch.to_ascii_uppercase()
            };
        }
        Some(ch)
    }

    /// Carry out an edit on the virtual keyboard.
    fn apply(&mut self, t: &Transform) -> Result<()> {
        if t.is_noop() {
            return Ok(());
        }
        let held: Vec<KeyCode> = self.held.iter().copied().collect();
        let (vkbd, pool) = (&mut self.vkbd, &mut self.pool);
        vkbd.without_mods(&held, |vk| {
            vk.backspace(t.backspaces)?;
            for c in t.insert.chars() {
                match pool.resolve(c) {
                    Some(k) => vk.send(k)?,
                    None => log::error!("no keycode available for {c:?}, dropping it"),
                }
            }
            Ok(())
        })
        .context("applying an edit")
    }

    fn flip(&mut self) {
        let on = !self.engine.is_enabled();
        self.engine.set_enabled(on);
        log::info!("Vietnamese {}", if on { "on" } else { "off" });
    }
}
