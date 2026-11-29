//! A typing session: what each key should do, with no platform in sight.
//!
//! [`Engine`] composes one word. A front end needs slightly more than that — when a word
//! ends, when to put raw keystrokes back, what the undo key can still reach — and those
//! rules are the same on every platform. Keeping them here means a front end only has to
//! translate its events into a [`Key`] and carry out an [`Outcome`], and the rules can be
//! tested without a keyboard or a display server.

use crate::{Config, Engine, Transform};

/// A key press, reduced to what matters for composition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// A key that types this character.
    Char(char),
    Backspace,
    /// The undo key: give back the raw keystrokes of the word just typed.
    Undo,
    /// Enter or Tab: the word ends where it stands, and what follows is not a character
    /// that could simply be typed again.
    Finish,
    /// Anything that moves the caret or is not typing at all: arrows, shortcuts, a mouse
    /// click, a held key repeating. The text before the caret is no longer known.
    Away,
}

/// What the front end should do with the key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Let the key through untouched.
    Pass,
    /// Swallow the key and perform this edit instead.
    Replace(Transform),
    /// Perform this edit, then let the key through after it.
    Before(Transform),
}

/// Composition state for one stream of typing.
#[derive(Clone, Debug)]
pub struct Session {
    engine: Engine,
    /// The word just finished, if it was changed and kept: `(composed, raw, the character
    /// that ended it)`. Good for exactly one more key, so the undo key still works
    /// straight after the space.
    undo: Option<(String, String, char)>,
}

impl Session {
    pub fn new(cfg: Config) -> Self {
        Session {
            engine: Engine::new(cfg),
            undo: None,
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.engine.is_enabled()
    }

    pub fn set_enabled(&mut self, on: bool) {
        self.engine.set_enabled(on);
        self.undo = None;
    }

    /// The word in progress, as composed.
    pub fn text(&self) -> &str {
        self.engine.text()
    }

    pub fn on_key(&mut self, key: Key) -> Outcome {
        // The undo offer lasts for one key. Whatever this key is, the offer is spent.
        let undo = self.undo.take();
        if !self.engine.is_enabled() {
            return Outcome::Pass;
        }

        match key {
            Key::Char(c) if self.engine.composes(c) => {
                let edit = self.engine.key(c);
                if edit == Transform::literal(c) {
                    // The key types exactly what the engine wants: leave the real key
                    // alone rather than swallowing it and typing a copy.
                    Outcome::Pass
                } else {
                    Outcome::Replace(edit)
                }
            }
            // A space, a punctuation mark, a digit under Telex: the word ends here.
            Key::Char(c) => self.finish(Some(c)),
            Key::Finish => self.finish(None),
            Key::Backspace => match self.engine.backspace() {
                // Deleting one character is what the real key does anyway.
                Some(edit) if edit.backspaces == 1 && edit.insert.is_empty() => Outcome::Pass,
                Some(edit) => Outcome::Replace(edit),
                None => Outcome::Pass,
            },
            Key::Undo => {
                let edit = self.engine.restore().or_else(|| {
                    undo.map(|(composed, raw, ended_by)| Transform {
                        backspaces: composed.chars().count() + 1,
                        insert: format!("{raw}{ended_by}"),
                    })
                });
                match edit {
                    Some(edit) => Outcome::Replace(edit),
                    None => {
                        // Nothing to undo, so the key is whatever it normally is —
                        // and for Escape that means the word is over.
                        self.engine.reset();
                        Outcome::Pass
                    }
                }
            }
            Key::Away => {
                self.engine.reset();
                Outcome::Pass
            }
        }
    }

    fn finish(&mut self, ended_by: Option<char>) -> Outcome {
        let end = self.engine.end_word();
        self.undo = match (end.kept, ended_by) {
            (Some((composed, raw)), Some(c)) => Some((composed, raw, c)),
            _ => None,
        };
        match end.fix {
            Some(fix) => Outcome::Before(fix),
            None => Outcome::Pass,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Type keys into a session and return what a text field would show.
    fn screen(keys: &[Key]) -> String {
        screen_with(Config::default(), keys)
    }

    fn restoring(keys: &[Key]) -> String {
        let cfg = Config {
            auto_restore: true,
            ..Config::default()
        };
        screen_with(cfg, keys)
    }

    fn screen_with(cfg: Config, keys: &[Key]) -> String {
        let mut s = Session::new(cfg);
        let mut out = String::new();
        let apply = |t: &Transform, out: &mut String| {
            for _ in 0..t.backspaces {
                out.pop();
            }
            out.push_str(&t.insert);
        };
        for &key in keys {
            let pass = |out: &mut String| match key {
                Key::Char(c) => out.push(c),
                Key::Backspace => {
                    out.pop();
                }
                _ => {}
            };
            match s.on_key(key) {
                Outcome::Pass => pass(&mut out),
                Outcome::Replace(t) => apply(&t, &mut out),
                Outcome::Before(t) => {
                    apply(&t, &mut out);
                    pass(&mut out);
                }
            }
        }
        out
    }

    fn chars(s: &str) -> Vec<Key> {
        s.chars().map(Key::Char).collect()
    }

    #[test]
    fn composes_a_sentence() {
        assert_eq!(
            screen(&chars(
                "xin chaof Vieejt Nam, tooi ddang gox tieengs Vieejt."
            )),
            "xin chào Việt Nam, tôi đang gõ tiếng Việt."
        );
    }

    #[test]
    fn english_comes_back_at_the_space() {
        assert_eq!(restoring(&chars("windows server ")), "windows server ");
        assert_eq!(restoring(&chars("your password, ")), "your password, ");
    }

    #[test]
    fn finish_restores_too() {
        let mut keys = chars("windows");
        keys.push(Key::Finish);
        assert_eq!(restoring(&keys), "windows");
    }

    #[test]
    fn undo_mid_word() {
        let mut keys = chars("test");
        keys.push(Key::Undo);
        assert_eq!(screen(&keys), "test");
    }

    #[test]
    fn undo_just_after_the_space() {
        let mut keys = chars("this is ");
        keys.push(Key::Undo);
        // Only the last word is still within reach.
        assert_eq!(screen(&keys), "thí is ");
    }

    #[test]
    fn the_undo_offer_lasts_one_key() {
        let mut keys = chars("is a");
        keys.push(Key::Undo);
        assert_eq!(screen(&keys), "í a");
    }

    #[test]
    fn undo_with_nothing_to_undo_passes_through() {
        let mut s = Session::new(Config::default());
        for k in chars("xin") {
            s.on_key(k);
        }
        assert_eq!(s.on_key(Key::Undo), Outcome::Pass);
        assert_eq!(s.text(), "", "Escape still ends the word");
    }

    #[test]
    fn backspace_edits_what_is_seen() {
        let mut keys = chars("tieengs");
        keys.push(Key::Backspace);
        keys.extend(chars("g "));
        assert_eq!(screen(&keys), "tiếng ");
    }

    #[test]
    fn moving_away_forgets_the_word() {
        let mut keys = chars("tie");
        keys.push(Key::Away);
        keys.extend(chars("es"));
        // `es` starts a new word; it must not reach back into `tie`.
        assert_eq!(screen(&keys), "tieé");
    }

    #[test]
    fn plain_letters_are_passed_not_replaced() {
        let mut s = Session::new(Config::default());
        assert_eq!(s.on_key(Key::Char('t')), Outcome::Pass);
        assert_eq!(s.on_key(Key::Char('a')), Outcome::Pass);
        assert!(matches!(s.on_key(Key::Char('s')), Outcome::Replace(_)));
    }

    #[test]
    fn disabled_passes_everything() {
        let mut s = Session::new(Config::default());
        s.set_enabled(false);
        for k in chars("tieengs ") {
            assert_eq!(s.on_key(k), Outcome::Pass);
        }
    }
}
