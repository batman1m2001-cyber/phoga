//! The event loop: grab the keyboards, decide what each key means, type the result.

use anyhow::{bail, Context, Result};
use evdev::{EventSummary, KeyCode};
use phoga_engine::{Engine, Transform};
use phoga_input::{devices, keyboard, CharResolver, Mods, VirtualKeyboard};
use phoga_x11::Pool;
use std::collections::BTreeSet;
use std::sync::mpsc::{channel, Receiver, Sender};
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
    /// A reader thread died — usually the device was unplugged.
    DeviceGone(String),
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

    /// Grab every keyboard and run until all of them are gone.
    pub fn run(&mut self, cfg: &Config) -> Result<()> {
        let (tx, rx) = channel();
        let grabbed = self.spawn_readers(cfg, &tx)?;
        if grabbed == 0 {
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

        self.pump(rx, grabbed)
    }

    fn spawn_readers(&mut self, cfg: &Config, tx: &Sender<Ev>) -> Result<usize> {
        let mut grabbed = 0;
        for found in devices::keyboards() {
            if cfg
                .ignore_devices
                .iter()
                .any(|p| found.name.contains(p.as_str()))
            {
                log::info!("ignoring {} ({})", found.name, found.path.display());
                continue;
            }
            let mut device = found.device;
            if let Err(e) = device.grab() {
                // Not fatal: another process may hold the grab, and the rest of the
                // keyboards are still worth having.
                log::warn!("cannot grab {} ({}): {e}", found.name, found.path.display());
                continue;
            }
            log::info!("grabbed {} ({})", found.name, found.path.display());
            let tx = tx.clone();
            let name = found.name.clone();
            std::thread::spawn(move || loop {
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
                        log::warn!("{name}: {e}");
                        let _ = tx.send(Ev::DeviceGone(name));
                        return;
                    }
                }
            });
            grabbed += 1;
        }

        // Pointers are watched, never grabbed: phoga has no business intercepting clicks,
        // it only needs to know the caret moved so the word in progress is dropped.
        for found in devices::pointers() {
            let mut device = found.device;
            let tx = tx.clone();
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
                    Err(_) => return,
                }
            });
        }
        Ok(grabbed)
    }

    fn pump(&mut self, rx: Receiver<Ev>, mut live: usize) -> Result<()> {
        for ev in rx {
            match ev {
                Ev::Click => self.engine.reset(),
                Ev::DeviceGone(name) => {
                    live -= 1;
                    log::warn!("lost {name}, {live} keyboard(s) left");
                    if live == 0 {
                        log::info!("no keyboards left, exiting");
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

            // Something reloaded the layout and may have wiped the pool.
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
