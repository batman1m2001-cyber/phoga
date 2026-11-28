//! The US layout, and the two directions we need it in.
//!
//! Reading: a keycode plus the shift state gives the character the user typed, which is
//! what the engine consumes. Writing: a character gives back the keycode and shift state
//! that produces it, which is what the virtual keyboard needs.
//!
//! Only ASCII lives here. Vietnamese characters have no keycode on any normal layout, so
//! resolving them is a platform job — see `phoga-x11`.

use evdev::KeyCode;

/// `(keycode, unshifted, shifted)` for every key that produces a character.
#[rustfmt::skip]
const US: &[(KeyCode, char, char)] = &[
    (KeyCode::KEY_A, 'a', 'A'), (KeyCode::KEY_B, 'b', 'B'), (KeyCode::KEY_C, 'c', 'C'),
    (KeyCode::KEY_D, 'd', 'D'), (KeyCode::KEY_E, 'e', 'E'), (KeyCode::KEY_F, 'f', 'F'),
    (KeyCode::KEY_G, 'g', 'G'), (KeyCode::KEY_H, 'h', 'H'), (KeyCode::KEY_I, 'i', 'I'),
    (KeyCode::KEY_J, 'j', 'J'), (KeyCode::KEY_K, 'k', 'K'), (KeyCode::KEY_L, 'l', 'L'),
    (KeyCode::KEY_M, 'm', 'M'), (KeyCode::KEY_N, 'n', 'N'), (KeyCode::KEY_O, 'o', 'O'),
    (KeyCode::KEY_P, 'p', 'P'), (KeyCode::KEY_Q, 'q', 'Q'), (KeyCode::KEY_R, 'r', 'R'),
    (KeyCode::KEY_S, 's', 'S'), (KeyCode::KEY_T, 't', 'T'), (KeyCode::KEY_U, 'u', 'U'),
    (KeyCode::KEY_V, 'v', 'V'), (KeyCode::KEY_W, 'w', 'W'), (KeyCode::KEY_X, 'x', 'X'),
    (KeyCode::KEY_Y, 'y', 'Y'), (KeyCode::KEY_Z, 'z', 'Z'),
    (KeyCode::KEY_1, '1', '!'), (KeyCode::KEY_2, '2', '@'), (KeyCode::KEY_3, '3', '#'),
    (KeyCode::KEY_4, '4', '$'), (KeyCode::KEY_5, '5', '%'), (KeyCode::KEY_6, '6', '^'),
    (KeyCode::KEY_7, '7', '&'), (KeyCode::KEY_8, '8', '*'), (KeyCode::KEY_9, '9', '('),
    (KeyCode::KEY_0, '0', ')'),
    (KeyCode::KEY_MINUS, '-', '_'), (KeyCode::KEY_EQUAL, '=', '+'),
    (KeyCode::KEY_LEFTBRACE, '[', '{'), (KeyCode::KEY_RIGHTBRACE, ']', '}'),
    (KeyCode::KEY_BACKSLASH, '\\', '|'), (KeyCode::KEY_SEMICOLON, ';', ':'),
    (KeyCode::KEY_APOSTROPHE, '\'', '"'), (KeyCode::KEY_GRAVE, '`', '~'),
    (KeyCode::KEY_COMMA, ',', '<'), (KeyCode::KEY_DOT, '.', '>'),
    (KeyCode::KEY_SLASH, '/', '?'), (KeyCode::KEY_SPACE, ' ', ' '),
];

/// The character a keycode produces, given the shift state.
pub fn to_char(code: KeyCode, shift: bool) -> Option<char> {
    US.iter()
        .find(|(k, _, _)| *k == code)
        .map(|(_, lo, hi)| if shift { *hi } else { *lo })
}

/// A key on the virtual keyboard: a code, and whether shift must be held with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keystroke {
    pub code: KeyCode,
    pub shift: bool,
}

/// The keystroke that produces an ASCII character.
pub fn from_char(c: char) -> Option<Keystroke> {
    US.iter().find_map(|(code, lo, hi)| {
        if *lo == c {
            Some(Keystroke {
                code: *code,
                shift: false,
            })
        } else if *hi == c {
            Some(Keystroke {
                code: *code,
                shift: true,
            })
        } else {
            None
        }
    })
}

/// Turn a character into a keystroke on the virtual keyboard.
///
/// The ASCII implementation is in this crate; `phoga-x11` wraps it with a pool of spare
/// X11 keycodes so that Vietnamese characters resolve too.
pub trait CharResolver {
    /// `None` means "this character cannot be typed", and the caller must drop it rather
    /// than emit the wrong key.
    fn resolve(&mut self, c: char) -> Option<Keystroke>;

    /// Called once before a run of [`CharResolver::resolve`] calls, so an implementation
    /// that has to reprogram the keyboard can batch its work.
    fn begin(&mut self, _text: &str) {}
}

/// Resolves ASCII only. Useful on its own for testing the daemon without a display.
#[derive(Clone, Copy, Debug, Default)]
pub struct AsciiResolver;

impl CharResolver for AsciiResolver {
    fn resolve(&mut self, c: char) -> Option<Keystroke> {
        from_char(c)
    }
}

/// Keys that end the word being composed.
///
/// Anything that moves the cursor or inserts a separator invalidates the engine's idea of
/// what is on screen, so the buffer has to be dropped. Erring towards resetting is safe:
/// the worst case is that a diacritic has to be retyped. Not resetting is what produces
/// edits landing in the wrong place.
pub fn breaks_word(code: KeyCode) -> bool {
    use KeyCode as K;
    matches!(
        code,
        K::KEY_SPACE
            | K::KEY_ENTER
            | K::KEY_KPENTER
            | K::KEY_TAB
            | K::KEY_ESC
            | K::KEY_LEFT
            | K::KEY_RIGHT
            | K::KEY_UP
            | K::KEY_DOWN
            | K::KEY_HOME
            | K::KEY_END
            | K::KEY_PAGEUP
            | K::KEY_PAGEDOWN
            | K::KEY_DELETE
            | K::KEY_INSERT
            | K::KEY_F1
            | K::KEY_F2
            | K::KEY_F3
            | K::KEY_F4
            | K::KEY_F5
            | K::KEY_F6
            | K::KEY_F7
            | K::KEY_F8
            | K::KEY_F9
            | K::KEY_F10
            | K::KEY_F11
            | K::KEY_F12
    )
}

/// Is this a modifier key we need to track rather than pass to the engine?
pub fn is_modifier(code: KeyCode) -> bool {
    use KeyCode as K;
    matches!(
        code,
        K::KEY_LEFTSHIFT
            | K::KEY_RIGHTSHIFT
            | K::KEY_LEFTCTRL
            | K::KEY_RIGHTCTRL
            | K::KEY_LEFTALT
            | K::KEY_RIGHTALT
            | K::KEY_LEFTMETA
            | K::KEY_RIGHTMETA
            | K::KEY_CAPSLOCK
    )
}

/// Which modifiers are currently held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
    pub caps: bool,
}

impl Mods {
    /// Update from a key event. `value` is 1 for press, 0 for release, 2 for auto-repeat.
    pub fn update(&mut self, code: KeyCode, value: i32) {
        use KeyCode as K;
        let down = value != 0;
        match code {
            K::KEY_LEFTSHIFT | K::KEY_RIGHTSHIFT => self.shift = down,
            K::KEY_LEFTCTRL | K::KEY_RIGHTCTRL => self.ctrl = down,
            K::KEY_LEFTALT | K::KEY_RIGHTALT => self.alt = down,
            K::KEY_LEFTMETA | K::KEY_RIGHTMETA => self.meta = down,
            // Caps Lock is a latch: it toggles on press and ignores the release.
            K::KEY_CAPSLOCK if value == 1 => self.caps = !self.caps,
            _ => {}
        }
    }

    /// Does a chord with Ctrl, Alt or Super make this a shortcut rather than typing?
    pub fn is_chord(&self) -> bool {
        self.ctrl || self.alt || self.meta
    }

    /// The effective shift state for a letter, folding in Caps Lock.
    pub fn letter_shift(&self) -> bool {
        self.shift ^ self.caps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_every_ascii_key() {
        for (code, lo, hi) in US {
            assert_eq!(to_char(*code, false), Some(*lo));
            assert_eq!(to_char(*code, true), Some(*hi));
            assert_eq!(
                from_char(*lo),
                Some(Keystroke {
                    code: *code,
                    shift: false
                })
            );
            if lo != hi {
                assert_eq!(
                    from_char(*hi),
                    Some(Keystroke {
                        code: *code,
                        shift: true
                    })
                );
            }
        }
    }

    #[test]
    fn resolves_every_character_the_engine_can_emit_as_ascii_or_not_at_all() {
        // Vietnamese characters must come back as None here, not as some wrong key.
        for c in phoga_engine_chars() {
            assert_eq!(from_char(c), None, "{c} must not resolve on a US layout");
        }
    }

    fn phoga_engine_chars() -> Vec<char> {
        "áàảãạăắằẳẵặâấầẩẫậéèẻẽẹêếềểễệíìỉĩịóòỏõọôốồổỗộơớờởỡợúùủũụưứừửữựýỳỷỹỵđ"
            .chars()
            .collect()
    }

    #[test]
    fn caps_lock_latches_on_press_only() {
        let mut m = Mods::default();
        m.update(KeyCode::KEY_CAPSLOCK, 1);
        assert!(m.caps);
        m.update(KeyCode::KEY_CAPSLOCK, 0);
        assert!(m.caps, "release must not clear the latch");
        m.update(KeyCode::KEY_CAPSLOCK, 1);
        assert!(!m.caps);
    }

    #[test]
    fn shift_and_caps_cancel_out() {
        let mut m = Mods::default();
        m.update(KeyCode::KEY_CAPSLOCK, 1);
        m.update(KeyCode::KEY_LEFTSHIFT, 1);
        assert!(!m.letter_shift(), "Caps + Shift is lowercase");
    }
}
