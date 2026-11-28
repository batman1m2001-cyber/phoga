//! Parsing and recognising the on/off combination.

use anyhow::{bail, Result};
use evdev::KeyCode;

/// A parsed toggle combination.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub meta: bool,
    /// The non-modifier key, if the combination has one.
    pub key: Option<KeyCode>,
}

impl Hotkey {
    /// Parse a string like `ctrl+shift` or `super+space`.
    pub fn parse(spec: &str) -> Result<Self> {
        let mut hk = Hotkey {
            ctrl: false,
            shift: false,
            alt: false,
            meta: false,
            key: None,
        };
        for part in spec.split('+').map(str::trim).filter(|p| !p.is_empty()) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => hk.ctrl = true,
                "shift" => hk.shift = true,
                "alt" => hk.alt = true,
                "super" | "meta" | "win" => hk.meta = true,
                "space" => hk.key = Some(KeyCode::KEY_SPACE),
                "backslash" => hk.key = Some(KeyCode::KEY_BACKSLASH),
                "grave" | "backtick" => hk.key = Some(KeyCode::KEY_GRAVE),
                other => {
                    // A single letter or digit, e.g. `ctrl+alt+v`.
                    let mut cs = other.chars();
                    match (cs.next(), cs.next()) {
                        (Some(c), None) => match phoga_input::keyboard::from_char(c) {
                            Some(k) => hk.key = Some(k.code),
                            None => bail!("unknown key {other:?} in toggle {spec:?}"),
                        },
                        _ => bail!("unknown key {other:?} in toggle {spec:?}"),
                    }
                }
            }
        }
        if !(hk.ctrl || hk.shift || hk.alt || hk.meta) && hk.key.is_none() {
            bail!("toggle {spec:?} is empty");
        }
        Ok(hk)
    }
}

/// Tracks progress towards the toggle combination.
///
/// A modifiers-only combination is deliberately awkward to detect: `Ctrl`+`Shift` must
/// fire when the user presses and releases them *by themselves*, and must not fire when
/// they were held as part of `Ctrl`+`Shift`+`T`. So the watcher arms when the modifiers
/// are all down and disarms the moment any other key is pressed.
#[derive(Debug)]
pub struct Watcher {
    hotkey: Hotkey,
    armed: bool,
}

impl Watcher {
    pub fn new(hotkey: Hotkey) -> Self {
        Watcher {
            hotkey,
            armed: false,
        }
    }

    /// Feed a key event and a current modifier state. Returns true when the user asked to
    /// toggle.
    pub fn on_key(&mut self, code: KeyCode, value: i32, mods: &phoga_input::Mods) -> bool {
        let want = &self.hotkey;
        let mods_held = mods.ctrl == want.ctrl
            && mods.shift == want.shift
            && mods.alt == want.alt
            && mods.meta == want.meta;

        if let Some(key) = want.key {
            // With a real key in the combination, the press of that key is the signal.
            return value == 1 && code == key && mods_held;
        }

        if phoga_input::is_modifier(code) {
            if value == 1 {
                self.armed = mods_held;
            } else if value == 0 && self.armed {
                // A modifier came back up while the combination was intact.
                self.armed = false;
                return true;
            }
        } else if value != 0 {
            // Any other key means those modifiers were a shortcut, not the toggle.
            self.armed = false;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoga_input::Mods;

    fn mods(ctrl: bool, shift: bool) -> Mods {
        Mods {
            ctrl,
            shift,
            ..Mods::default()
        }
    }

    #[test]
    fn parses_modifier_combinations() {
        let hk = Hotkey::parse("ctrl+shift").unwrap();
        assert!(hk.ctrl && hk.shift && !hk.alt && hk.key.is_none());

        let hk = Hotkey::parse("super+space").unwrap();
        assert!(hk.meta);
        assert_eq!(hk.key, Some(KeyCode::KEY_SPACE));

        let hk = Hotkey::parse("ctrl+alt+v").unwrap();
        assert_eq!(hk.key, Some(KeyCode::KEY_V));
    }

    #[test]
    fn rejects_nonsense() {
        assert!(Hotkey::parse("").is_err());
        assert!(Hotkey::parse("ctrl+nope").is_err());
    }

    #[test]
    fn ctrl_shift_fires_when_pressed_alone() {
        let mut w = Watcher::new(Hotkey::parse("ctrl+shift").unwrap());
        assert!(!w.on_key(KeyCode::KEY_LEFTCTRL, 1, &mods(true, false)));
        assert!(!w.on_key(KeyCode::KEY_LEFTSHIFT, 1, &mods(true, true)));
        assert!(w.on_key(KeyCode::KEY_LEFTSHIFT, 0, &mods(true, false)));
    }

    #[test]
    fn ctrl_shift_t_does_not_toggle() {
        // The thing that makes a modifiers-only hotkey usable: it must stay out of the
        // way of every Ctrl+Shift shortcut the user already has.
        let mut w = Watcher::new(Hotkey::parse("ctrl+shift").unwrap());
        w.on_key(KeyCode::KEY_LEFTCTRL, 1, &mods(true, false));
        w.on_key(KeyCode::KEY_LEFTSHIFT, 1, &mods(true, true));
        assert!(!w.on_key(KeyCode::KEY_T, 1, &mods(true, true)));
        assert!(!w.on_key(KeyCode::KEY_T, 0, &mods(true, true)));
        assert!(!w.on_key(KeyCode::KEY_LEFTSHIFT, 0, &mods(true, false)));
    }

    #[test]
    fn key_combination_fires_on_the_key_press() {
        let mut w = Watcher::new(Hotkey::parse("ctrl+space").unwrap());
        assert!(!w.on_key(KeyCode::KEY_LEFTCTRL, 1, &mods(true, false)));
        assert!(w.on_key(KeyCode::KEY_SPACE, 1, &mods(true, false)));
        // Wrong modifiers: not the toggle.
        assert!(!w.on_key(KeyCode::KEY_SPACE, 1, &mods(true, true)));
    }
}
