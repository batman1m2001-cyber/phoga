//! Input methods: which keystroke means which diacritic, and what it is allowed to touch.

use crate::{Tone, VMod};

/// What a keystroke asks the engine to do, before the engine checks whether it can.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Put this tone on the syllable.
    Tone(Tone),
    /// Strip the tone (Telex `z`, VNI `0`).
    ClearTone,
    /// Put this modifier on a vowel.
    Mod(VMod, Target),
    /// Turn `d` into `đ`.
    DStroke(Target),
    /// Telex `w`: horn on `o`/`u`, breve on `a`, and a bare `ư` when there is no vowel yet.
    Horn4W,
}

/// Which letter a modifier keystroke is allowed to land on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// Telex style: the key doubles the letter immediately before it, so `aa` is `â` but
    /// `oa` is left alone. Carries the base letter the key must match.
    Doubled(char),
    /// VNI style: scan back for the last vowel that can take this modifier, so `a6` and
    /// `ba6n` both work.
    LastAccepting,
}

/// Keyboard convention for typing Vietnamese.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "lowercase"))]
pub enum Method {
    /// Letters carry the diacritics: `s f r x j` for tones, `aa ee oo aw ow uw dd`.
    #[default]
    Telex,
    /// Digits carry the diacritics: `1..5` for tones, `6 7 8 9`, `0` to clear.
    Vni,
    /// Both at once. Convenient, at the cost of never being able to type a bare `w`
    /// or a digit straight after a vowel.
    Both,
}

impl Method {
    /// Map a keystroke to the action it requests, if any.
    ///
    /// Case is folded: `S` requests the rising tone just like `s`, because shifted typing
    /// has to keep working mid-word.
    pub fn action(self, key: char) -> Option<Action> {
        let k = key.to_ascii_lowercase();
        let telex = matches!(self, Method::Telex | Method::Both);
        let vni = matches!(self, Method::Vni | Method::Both);

        if telex {
            let a = match k {
                's' => Some(Action::Tone(Tone::Acute)),
                'f' => Some(Action::Tone(Tone::Grave)),
                'r' => Some(Action::Tone(Tone::Hook)),
                'x' => Some(Action::Tone(Tone::Tilde)),
                'j' => Some(Action::Tone(Tone::Dot)),
                'z' => Some(Action::ClearTone),
                'w' => Some(Action::Horn4W),
                'a' | 'e' | 'o' => Some(Action::Mod(VMod::Circumflex, Target::Doubled(k))),
                'd' => Some(Action::DStroke(Target::Doubled('d'))),
                _ => None,
            };
            if a.is_some() {
                return a;
            }
        }
        if vni {
            return match k {
                '1' => Some(Action::Tone(Tone::Acute)),
                '2' => Some(Action::Tone(Tone::Grave)),
                '3' => Some(Action::Tone(Tone::Hook)),
                '4' => Some(Action::Tone(Tone::Tilde)),
                '5' => Some(Action::Tone(Tone::Dot)),
                '0' => Some(Action::ClearTone),
                '6' => Some(Action::Mod(VMod::Circumflex, Target::LastAccepting)),
                '7' => Some(Action::Mod(VMod::Horn, Target::LastAccepting)),
                '8' => Some(Action::Mod(VMod::Breve, Target::LastAccepting)),
                '9' => Some(Action::DStroke(Target::LastAccepting)),
                _ => None,
            };
        }
        None
    }

    /// Does this key take part in composing a word?
    ///
    /// The daemon uses this to decide between feeding a key to the engine and treating it
    /// as a word break. Letters always compose; digits only do under VNI.
    pub fn composes(self, key: char) -> bool {
        if key.is_ascii_alphabetic() {
            return true;
        }
        if key.is_ascii_digit() {
            return matches!(self, Method::Vni | Method::Both);
        }
        false
    }
}
