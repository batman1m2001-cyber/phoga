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
use crate::tray::{Cmd, Indicator};
use ksni::blocking::{Handle, TrayMethods};

/// Something that happened and the loop has to react to.
pub(crate) enum Ev {
    /// A key event from a grabbed keyboard: `(code, value)`, value 1 press, 0 release,
    /// 2 auto-repeat.
    Key(KeyCode, i32),
    /// A mouse button went down somewhere, so the caret probably moved.
    Click,
    /// The user asked for something from the indicator menu.
    Cmd(Cmd),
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
    /// How many scans in a row found this node with a key held down. See [`Self::grab`].
    busy: Arc<Mutex<HashMap<String, u32>>>,
    ignore: Vec<String>,
    only: Vec<String>,
}

/// Scans to wait for a keyboard to have no key down before grabbing it regardless.
/// Twenty scans is ten seconds, far longer than anyone holds a key while typing; past
/// that the key is more likely broken than held, and no grab at all would be worse.
const BUSY_SCANS: u32 = 20;

/// Is any key on this device down right now, as the kernel sees it?
fn any_key_down(device: &evdev::Device) -> bool {
    device
        .get_key_state()
        .map(|keys| keys.iter().next().is_some())
        .unwrap_or(false)
}

impl Supervisor {
    fn new(tx: Sender<Ev>, ignore: Vec<String>, only: Vec<String>) -> Self {
        Supervisor {
            tx,
            known: Arc::new(Mutex::new(HashMap::new())),
            busy: Arc::new(Mutex::new(HashMap::new())),
            ignore,
            only,
        }
    }

    /// Did the configuration ask for this device by name?
    fn named_explicitly(&self, name: &str) -> bool {
        self.only.iter().any(|p| name.contains(p.as_str()))
    }

    /// Should this device be touched at all?
    ///
    /// `only` is explicit intent and overrides everything, which is how `phoga selftest`
    /// gets to grab the fake keyboard that every other daemon is required to ignore.
    fn wanted(&self, name: &str) -> bool {
        if !self.only.is_empty() {
            return self.named_explicitly(name);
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

            // phoga's own devices are off limits unless --only-device names one, which
            // is how the test harness gets at its fake keyboard.
            if devices::is_own_device(&name) && !self.named_explicitly(&name) {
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

    /// Take the keyboard for ourselves — but only between keystrokes.
    ///
    /// A grab cuts the display server off from the device mid-sentence. If a key is down
    /// at that instant the server has seen the press and will never see the release: it
    /// believes the key is held, and auto-repeats it for as long as the grab lasts. That
    /// is not just stray characters. A key repeating forever means the session is never
    /// idle, which silently breaks everything that waits for idleness — screen blanking,
    /// and the watchdog that revives a sleeping wireless dongle. So a keyboard with a key
    /// down is left alone until the next scan.
    fn grab(&self, found: devices::Found, base: &str) -> bool {
        let mut device = found.device;
        let waited = {
            let mut busy = self.busy.lock().unwrap();
            let n = busy.entry(base.to_string()).or_insert(0);
            *n += 1;
            *n
        };
        let patient = waited <= BUSY_SCANS;
        if patient && any_key_down(&device) {
            log::debug!("{} ({base}) has a key down, grabbing it later", found.name);
            self.forget(base);
            return false;
        }
        if let Err(e) = device.grab() {
            // Not fatal: another process may hold the grab, and the other keyboards are
            // still worth having.
            log::warn!("cannot grab {} ({base}): {e}", found.name);
            self.forget(base);
            return false;
        }
        // A key can still land between the check and the grab. The kernel's view after
        // the grab settles it: anything down now was pressed where the server saw it.
        if patient && any_key_down(&device) {
            let _ = device.ungrab();
            self.forget(base);
            return false;
        }
        self.busy.lock().unwrap().remove(base);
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
    cfg: Config,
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
    /// The word just finished, if phoga changed it: `(composed, raw, the character that
    /// ended it)`. Lives for exactly one keystroke, so `Esc` right after the space can
    /// still give the raw keys back.
    undo: Option<(String, String, char)>,
    toggle: Watcher,
    /// The panel indicator, absent until it has registered — and for good if no
    /// status-notifier host is running.
    tray: Arc<Mutex<Option<Handle<Indicator>>>>,
}

impl Daemon {
    pub fn new(cfg: &Config) -> Result<Self> {
        let hotkey = Hotkey::parse(&cfg.toggle)?;
        let pool = Pool::connect(Duration::from_millis(cfg.remap_settle_ms))?;
        log::info!("X11 keycode pool: {} slots", pool.capacity());

        let vkbd = VirtualKeyboard::new(&cfg.virtual_name)?;
        // Order matters: a keymap change reaches only the keyboard devices that exist
        // when it is made, so the bindings are written after our own device is created.
        let mut daemon = Daemon {
            cfg: cfg.clone(),
            engine: Engine::new(cfg.engine()),
            pool,
            vkbd,
            mods: Mods::default(),
            held: BTreeSet::new(),
            consumed: BTreeSet::new(),
            undo: None,
            toggle: Watcher::new(hotkey),
            tray: Arc::new(Mutex::new(None)),
        };
        if !daemon
            .pool
            .wait_for_device(&cfg.virtual_name, Duration::from_secs(3))
        {
            log::warn!("the X server has not picked up the virtual keyboard yet");
        }
        daemon.pool.establish()?;
        daemon.engine.set_enabled(cfg.enabled_at_start);
        // Caps Lock may already be on. The test harness is the exception: what it types
        // never reaches the X server, so the server's lock says nothing about it.
        if cfg.only_devices.is_empty() {
            daemon.mods.caps = daemon.pool.caps_lock().unwrap_or(false);
        }
        Ok(daemon)
    }

    /// Grab every keyboard and run.
    pub fn run(&mut self) -> Result<()> {
        let (tx, rx) = channel();
        let supervisor = Supervisor::new(
            tx.clone(),
            self.cfg.ignore_devices.clone(),
            self.cfg.only_devices.clone(),
        );
        if !self.cfg.only_devices.is_empty() {
            log::info!(
                "restricted to keyboards matching {:?}",
                self.cfg.only_devices
            );
        }
        // A keyboard with a key down is skipped, so give the typist a moment to let go.
        let mut grabbed = supervisor.scan();
        for _ in 0..30 {
            if grabbed > 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
            grabbed = supervisor.scan();
        }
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

        // The indicator is optional on purpose. A missing status-notifier host — a bare
        // window manager, a GNOME without the AppIndicator extension — is a reason to go
        // without an icon, never a reason to refuse to type.
        if self.cfg.tray {
            self.start_tray(tx);
        }

        self.pump(rx)
    }

    /// Bring up the panel indicator, off the event loop.
    ///
    /// Registering with the status-notifier host is a D-Bus round trip to GNOME Shell,
    /// and it is not always quick: it has been seen to take forty seconds on a busy
    /// shell. Doing it on the main thread would stall the event loop for that long, and
    /// because the keyboards are already grabbed by then, the keystrokes would not be
    /// lost — they would queue up and all land at once when it finished, which is worse.
    fn start_tray(&mut self, tx: Sender<Ev>) {
        let slot = Arc::clone(&self.tray);
        let indicator = Indicator::new(
            tx,
            self.engine.is_enabled(),
            self.cfg.method,
            self.cfg.tone_style,
            self.cfg.spell_check,
            self.cfg.toggle.clone(),
        );
        std::thread::spawn(move || match indicator.spawn() {
            Ok(handle) => {
                log::info!("panel indicator registered");
                *slot.lock().unwrap() = Some(handle);
            }
            // Not fatal: a bare window manager, or a GNOME without the AppIndicator
            // extension, is a reason to go without an icon, never a reason not to type.
            Err(e) => log::warn!("no panel indicator: {e}"),
        });
    }

    /// Push the current state out to the indicator.
    ///
    /// The daemon owns the state and the menu only ever asks; this is what keeps the icon
    /// honest when the state changes by hotkey rather than by click.
    fn sync_tray(&self) {
        let (enabled, method, tone_style, spell_check) = (
            self.engine.is_enabled(),
            self.cfg.method,
            self.cfg.tone_style,
            self.cfg.spell_check,
        );
        if let Some(tray) = self.tray.lock().unwrap().as_ref() {
            tray.update(move |i: &mut Indicator| {
                i.enabled = enabled;
                i.method = method;
                i.tone_style = tone_style;
                i.spell_check = spell_check;
            });
        }
    }

    /// Persist a setting changed from the menu, so it survives a restart.
    fn persist(&self) {
        match self.cfg.save() {
            Ok(path) => log::info!("saved {}", path.display()),
            Err(e) => log::error!("could not save the config: {e:#}"),
        }
    }

    /// Carry out a menu request. Returns true when the daemon should stop.
    fn handle_cmd(&mut self, cmd: Cmd) -> bool {
        match cmd {
            Cmd::SetEnabled(on) => {
                self.engine.set_enabled(on);
                log::info!("Vietnamese {}", if on { "on" } else { "off" });
            }
            Cmd::SetMethod(m) => {
                self.cfg.method = m;
                self.engine.set_config(self.cfg.engine());
                log::info!("input method: {m:?}");
                self.persist();
            }
            Cmd::SetToneStyle(st) => {
                self.cfg.tone_style = st;
                self.engine.set_config(self.cfg.engine());
                log::info!("tone style: {st:?}");
                self.persist();
            }
            Cmd::SetSpellCheck(on) => {
                self.cfg.spell_check = on;
                self.engine.set_config(self.cfg.engine());
                log::info!("spell check: {on}");
                self.persist();
            }
            Cmd::OpenConfig => {
                let path = Config::path();
                if !path.exists() {
                    self.persist();
                }
                if let Err(e) = std::process::Command::new("xdg-open").arg(&path).spawn() {
                    log::error!("could not open {}: {e}", path.display());
                }
            }
            Cmd::Quit => {
                log::info!("quitting on request from the indicator");
                return true;
            }
        }
        self.sync_tray();
        false
    }

    fn pump(&mut self, rx: Receiver<Ev>) -> Result<()> {
        for ev in rx {
            match ev {
                Ev::Click => self.engine.reset(),
                Ev::Cmd(cmd) => {
                    if self.handle_cmd(cmd) {
                        // Hand the keycodes back before the grabs are dropped, so the
                        // keymap is left as it was found.
                        let _ = self.pool.release();
                        return Ok(());
                    }
                }
                Ev::Key(code, value) => {
                    if let Err(e) = self.on_key(code, value) {
                        // A failed edit must not take the daemon down: the keyboard is
                        // grabbed, so exiting here would strand the user mid-sentence.
                        log::error!("handling {code:?}: {e:#}");
                        self.engine.reset();
                    }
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

        // The undo offer is good for one keystroke only: any other key means the user has
        // moved on, and the text before the cursor is no longer what we remember.
        let undo = self.undo.take();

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

        if code == KeyCode::KEY_ESC && self.cfg.esc_restores {
            // Undo: give back exactly what was typed. Mid-word that is the engine's own
            // buffer; straight after a word break it is the word we just let go of.
            let edit = self.engine.restore().or_else(|| {
                undo.map(|(composed, raw, ended_by)| Transform {
                    backspaces: composed.chars().count() + 1,
                    insert: format!("{raw}{ended_by}"),
                })
            });
            if let Some(t) = edit {
                self.consumed.insert(code);
                return self.apply(&t);
            }
            // Nothing to undo: Esc is just Esc.
        }

        if keyboard::breaks_word(code) {
            // Space, Enter and Tab finish a word in place, so a mangled English word can
            // still be put right before they land. The rest move the cursor away, and
            // editing behind it would be editing blind.
            match code {
                KeyCode::KEY_SPACE => self.end_word(Some(' '))?,
                KeyCode::KEY_ENTER | KeyCode::KEY_KPENTER | KeyCode::KEY_TAB => {
                    self.end_word(None)?
                }
                _ => self.engine.reset(),
            }
            return self.vkbd.raw(code, value);
        }

        let Some(ch) = self.typed_char(code) else {
            self.engine.reset();
            return self.vkbd.raw(code, value);
        };

        if !self.engine.composes(ch) {
            // Punctuation, or a digit under Telex: a word break that still has to be typed.
            self.end_word(Some(ch))?;
            return self.vkbd.raw(code, value);
        }

        let t = self.engine.key(ch);
        self.consumed.insert(code);
        self.apply(&t)
    }

    /// Finish the word in progress because `ended_by` is about to be typed after it.
    ///
    /// If the engine judges the word not to be Vietnamese, the raw keystrokes are put
    /// back first. Otherwise, if the word was changed, it is remembered for one keystroke
    /// so `Esc` can still undo it — but only when we know which character follows it,
    /// since undoing means retyping that character too.
    fn end_word(&mut self, ended_by: Option<char>) -> Result<()> {
        let end = self.engine.end_word();
        if let Some(fix) = end.fix {
            self.apply(&fix)?;
        }
        self.undo = match (end.kept, ended_by) {
            (Some((composed, raw)), Some(ch)) => Some((composed, raw, ch)),
            _ => None,
        };
        Ok(())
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
        // Under Caps Lock the server flips the case of every letter key, so ask for the
        // opposite of what we want: plain `t` for `T`, and Shift+`t` for `t`.
        let caps = self.mods.caps;
        let (vkbd, pool) = (&mut self.vkbd, &mut self.pool);
        vkbd.without_mods(&held, |vk| {
            vk.backspace(t.backspaces)?;
            for c in t.insert.chars() {
                match pool.resolve(c) {
                    Some(mut k) => {
                        if caps && c.is_ascii_alphabetic() {
                            k.shift = !k.shift;
                        }
                        vk.send(k)?
                    }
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
        self.sync_tray();
    }
}
