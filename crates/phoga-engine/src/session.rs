//! A typing session: what each key should do, with no platform in sight.
//!
//! [`Engine`] composes one word. A front end needs slightly more than that — when a word
//! ends, whether it was English after all, what the undo key can still reach — and those
//! rules are the same on every platform. Keeping them here means a front end only has to
//! translate its events into a [`Key`] and carry out an [`Outcome`], and the rules can be
//! tested without a keyboard or a display server.
//!
//! # Telling English from Vietnamese
//!
//! With [`Config::auto_restore`] on, every word the engine changed is judged when it
//! ends. Shape settles most of them: `windows` cannot be Vietnamese in any spelling. The
//! hard ones are English words whose Telex form is a real syllable — `test`/`tét`,
//! `this`/`thí`, `been`/`bên` — and for those the session weighs how common each form is
//! ([`crate::lexicon`]) and what language the words around it were in.
//!
//! The rules lean Vietnamese on purpose: a tie keeps the Vietnamese form, and an unknown
//! syllable is assumed to be a rare word rather than no word. Two things recover the
//! cases a single word cannot settle:
//!
//! - **The next word.** A close call that went English is reversed by a clear
//!   Vietnamese word right after it: `thí` becomes `this` on its own, and goes back to
//!   `thí` the moment `nghiệm` follows. Never the other way round.
//! - **Pairs.** `thí điểm`, `bố thí`, `rôm rả`: two syllables Vietnamese writes together
//!   settle both, in either direction ([`crate::lexicon::vi_pair`]).
//! - **Esc** straight after a word swaps it to the other form, and remembers: that word
//!   is decided that way from then on ([`Session::take_learned`]).

use crate::{lexicon, Config, Engine, Transform, WordInfo};
use std::collections::HashSet;

/// A key press, reduced to what matters for composition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// A key that types this character.
    Char(char),
    Backspace,
    /// The undo key: swap the word just typed for the other form — the raw keystrokes or
    /// the Vietnamese composition.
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

/// Which language a word was taken to be in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    Vi,
    En,
}

/// The weights behind the English/Vietnamese call. Measured, not guessed: see
/// `examples/eval.rs`, which types real text through a session and counts the damage.
#[derive(Clone, Copy, Debug)]
pub struct Tuning {
    /// How much more common the English word must be, in Zipf, before it wins. Positive
    /// leans Vietnamese.
    pub bias: f32,
    /// The pull of the previous clear word's language.
    pub context: f32,
    /// What a syllable missing from the table is taken to score. Missing is far more
    /// likely to mean rare than impossible.
    pub vi_floor: f32,
    /// A call closer than this can be reversed by the next word.
    pub ambiguous: f32,
    /// An unchanged word counts as English evidence only when at least this common.
    pub en_min: f32,
    /// A syllable at least this common is Vietnamese, full stop, unless the two words
    /// before it in the same sentence were plainly English. This is the promise that
    /// everyday Vietnamese always types.
    pub common: f32,
    /// In a Vietnamese sentence, a syllable at least this common stays Vietnamese.
    /// Below it — `tét`, `pót` — English may still win: `chạy test xong`.
    pub rare: f32,
}

impl Default for Tuning {
    fn default() -> Self {
        Tuning {
            bias: 0.5,
            context: 1.0,
            vi_floor: 3.0,
            ambiguous: 1.5,
            en_min: 3.0,
            common: 4.0,
            rare: 3.3,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Verdict {
    restore: bool,
    ambiguous: bool,
    evidence: Option<Lang>,
    /// Kept Vietnamese only because it is common, though English is a real
    /// possibility (`This` → `Thí`). A plainly English word right after it, at least
    /// this common, turns it back: `This is`, `These are`. Nothing else does.
    english_if_followed: Option<f32>,
}

/// The last finished word, while it can still be reached: nothing but separators has
/// been typed after it.
#[derive(Clone, Debug)]
struct Done {
    /// What is on screen for it.
    shown: String,
    /// The other form, if there is one: raw keystrokes or the composition.
    other: Option<String>,
    /// The language of `shown`.
    lang: Lang,
    /// A close call, which the next clear word may reverse.
    ambiguous: bool,
    /// See [`Verdict::english_if_followed`].
    english_if_followed: Option<f32>,
    /// The keystrokes, lowercase, for remembering a correction.
    raw: String,
    /// What was typed after it: spaces, punctuation.
    sep: String,
    /// The keystrokes exactly as typed, to take the word up again.
    keys: String,
}

/// Composition state for one stream of typing.
#[derive(Clone, Debug)]
pub struct Session {
    engine: Engine,
    tuning: Tuning,
    /// The language of the last word that was clearly one or the other.
    context: Option<Lang>,
    /// How many plainly English words in a row this sentence has just had.
    en_run: u32,
    /// The character typed right before the word in progress, if it was not a space:
    /// `/` in `/usr`, `_` in `foo_bar`, `.` in `self.session`.
    glued: Option<char>,
    /// The word in progress was taken up again by Backspace; see [`Session::on_key`].
    resumed: bool,
    last: Option<Done>,
    user_en: HashSet<String>,
    user_vi: HashSet<String>,
    learned: Vec<(String, Lang)>,
}

/// Does this end a sentence, as far as the language of the next word goes? Enter and
/// Tab (`None`) do.
fn ends_sentence(c: Option<char>) -> bool {
    c.map_or(true, |c| matches!(c, '.' | '!' | '?' | ':' | ';' | '\n'))
}

impl Session {
    pub fn new(cfg: Config) -> Self {
        Session::with_tuning(cfg, Tuning::default())
    }

    pub fn with_tuning(cfg: Config, tuning: Tuning) -> Self {
        Session {
            engine: Engine::new(cfg),
            tuning,
            context: None,
            en_run: 0,
            glued: None,
            resumed: false,
            last: None,
            user_en: HashSet::new(),
            user_vi: HashSet::new(),
            learned: Vec::new(),
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.engine.is_enabled()
    }

    pub fn set_enabled(&mut self, on: bool) {
        self.engine.set_enabled(on);
        self.forget();
    }

    /// Replace the configuration. Drops the word in progress and what came before it.
    pub fn set_config(&mut self, cfg: Config) {
        self.engine.set_config(cfg);
        self.forget();
    }

    pub fn config(&self) -> &Config {
        self.engine.config()
    }

    /// The word in progress, as composed.
    pub fn text(&self) -> &str {
        self.engine.text()
    }

    /// Decide this word, typed exactly so, as always English or always Vietnamese.
    pub fn add_user_word(&mut self, raw: &str, lang: Lang) {
        let w = raw.trim().to_lowercase();
        if w.is_empty() {
            return;
        }
        let (add, remove) = match lang {
            Lang::En => (&mut self.user_en, &mut self.user_vi),
            Lang::Vi => (&mut self.user_vi, &mut self.user_en),
        };
        remove.remove(&w);
        add.insert(w);
    }

    /// Words the user corrected with Esc since the last call, for the front end to save.
    pub fn take_learned(&mut self) -> Vec<(String, Lang)> {
        std::mem::take(&mut self.learned)
    }

    fn forget(&mut self) {
        self.last = None;
        self.context = None;
        self.en_run = 0;
        self.glued = None;
    }

    pub fn on_key(&mut self, key: Key) -> Outcome {
        if !self.engine.is_enabled() {
            return Outcome::Pass;
        }

        let resumed = std::mem::take(&mut self.resumed);
        match key {
            Key::Char(c) if self.engine.composes(c) => {
                if resumed {
                    // Only a key that reshapes the word taken up again belongs to it
                    // (`tiếng` + `f` is `tiềng`); a letter starts a word of its own
                    // (`tiếng` + `anh` is `tiếnganh`).
                    let before = self.engine.clone();
                    let len = self.engine.text().chars().count();
                    let edit = self.engine.key(c);
                    if self.engine.text().chars().count() == len {
                        return Outcome::Replace(edit);
                    }
                    self.engine = before;
                    self.engine.reset();
                }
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
            Key::Backspace => {
                if self.engine.is_empty() {
                    // Deleting the one space or mark after the last word puts the caret
                    // back at its end: take it up again, so a tone key still edits it
                    // (`tieengs`, space, Backspace, `f` is `tiềng`). Deleting further
                    // into what came before: it is no longer what we remember.
                    if let Some(last) = self.last.take() {
                        if last.sep.chars().count() == 1
                            && self.engine.resume(&last.keys, &last.shown)
                        {
                            self.resumed = true;
                            self.glued = None;
                            return Outcome::Pass;
                        }
                    }
                    self.glued = None;
                    return Outcome::Pass;
                }
                match self.engine.backspace() {
                    // Deleting one character is what the real key does anyway.
                    Some(edit) if edit.backspaces == 1 && edit.insert.is_empty() => Outcome::Pass,
                    Some(edit) => Outcome::Replace(edit),
                    None => Outcome::Pass,
                }
            }
            Key::Undo => self.undo(),
            Key::Away => {
                self.engine.reset();
                self.forget();
                Outcome::Pass
            }
        }
    }

    fn undo(&mut self) -> Outcome {
        if !self.engine.is_empty() {
            return match self.engine.restore() {
                Some(edit) => Outcome::Replace(edit),
                None => {
                    // Nothing to undo, so the key is whatever it normally is — and for
                    // Escape that means the word is over.
                    self.engine.reset();
                    self.last = None;
                    Outcome::Pass
                }
            };
        }
        let Some(last) = self.last.as_mut() else {
            return Outcome::Pass;
        };
        let Some(other) = last.other.take() else {
            self.last = None;
            return Outcome::Pass;
        };
        let edit = Transform {
            backspaces: last.shown.chars().count() + last.sep.chars().count(),
            insert: format!("{other}{}", last.sep),
        };
        last.other = Some(std::mem::replace(&mut last.shown, other));
        last.lang = match last.lang {
            Lang::Vi => Lang::En,
            Lang::En => Lang::Vi,
        };
        last.ambiguous = false;
        last.english_if_followed = None;
        let (raw, lang) = (last.raw.clone(), last.lang);
        self.context = Some(lang);
        self.add_user_word(&raw, lang);
        self.learned.push((raw, lang));
        Outcome::Replace(edit)
    }

    /// The Vietnamese form of the last word, when it sits right before the word in
    /// progress with only spaces between: the word a pair would start with.
    fn prev_vi(&self) -> Option<String> {
        let last = self.last.as_ref()?;
        if last.sep.is_empty() || !last.sep.chars().all(|c| c == ' ') {
            return None;
        }
        let vi = match last.lang {
            Lang::Vi => &last.shown,
            Lang::En => last.other.as_ref()?,
        };
        Some(vi.to_lowercase())
    }

    /// Judge a finished word. See the module docs for the rules.
    fn judge(&self, w: &WordInfo, ended_by: Option<char>) -> Verdict {
        let t = &self.tuning;
        let raw = w.raw.to_lowercase();
        let none = Verdict::default();
        if w.escaped && !w.forced {
            // A key pressed twice: the Telex way to get the letter (`tesst` → `test`),
            // or just English with a double letter (`sorry`, `boss`, `www`). The
            // dictionary tells them apart.
            // Telex's way only when it gave a word: a Vietnamese syllable (`test`) or an
            // English one (`windows`, `password`); `dâtets` from `datasets` is neither.
            let shown = w.shown.to_lowercase();
            let en = if raw.len() >= 3 && lexicon::en_zipf(&raw) >= t.en_min {
                true
            } else if lexicon::en_zipf(&shown) >= t.en_min {
                false
            } else {
                lexicon::en_like(&raw) || !w.well_formed
            };
            return Verdict {
                restore: en,
                evidence: en.then_some(Lang::En),
                ..none
            };
        }
        if w.forced {
            // Esc said compose it: that is the last word on the matter.
            return Verdict {
                evidence: Some(Lang::Vi),
                ..none
            };
        }
        if !w.has_vowel {
            // `đc`, `ntn` are typed on purpose, and so is `ww` for `w`; but `www` lost
            // a `w` to the escape rule, and an English word typed in full gets it back.
            let en = lexicon::en_zipf(&raw);
            return Verdict {
                restore: w.changed() && !w.marked && raw.len() >= 3 && en >= t.en_min,
                ..none
            };
        }
        if raw.chars().count() == 1 {
            // A single key — `w` for `ư` — is too little to call English.
            return none;
        }
        // Glued to code punctuation on either side (`/usr/`, `foo_bar`, `.com`): code, not
        // prose, since Vietnamese words are separated by spaces. Still Vietnamese when a
        // letter was reshaped on purpose (`và/hoặc`), or when the syllable is everyday
        // and commoner than the English reading (`có/không`, `lý/quy`; but `foo/bar`).
        let code =
            |c: Option<char>| matches!(c, Some('/' | '_' | '.' | '@' | '=' | '\\' | '#' | '$'));
        let glued = code(self.glued) || (code(ended_by) && ended_by != Some('.'));
        // What Esc taught wins over the glue: `#rút` once corrected stays `#rút`.
        let taught = self.user_en.contains(&raw) || self.user_vi.contains(&raw);
        if glued && w.changed() && !w.marked && !taught {
            let vi = lexicon::vi_zipf(&w.shown.to_lowercase());
            // A hashtag is English or written without marks far more often than not:
            // `#rust`, `#test`; but `#hoàng`, where no English word is spelt so.
            let hashtag = self.glued == Some('#') && lexicon::en_zipf(&raw) >= t.en_min;
            if hashtag || vi < t.common || lexicon::en_zipf(&raw) > vi {
                return Verdict {
                    restore: true,
                    evidence: Some(Lang::En),
                    ..none
                };
            }
        }
        let user = if self.user_en.contains(&raw) {
            Some(Lang::En)
        } else if self.user_vi.contains(&raw) {
            Some(Lang::Vi)
        } else {
            None
        };

        if !w.changed() {
            // Nothing to decide, but the word still says something about the language.
            let en = lexicon::en_zipf(&raw);
            let vi = if w.well_formed {
                lexicon::vi_zipf(&raw)
            } else {
                0.0
            };
            let evidence = user.or(if !w.loose_shape && raw.len() >= 3 {
                // Not Vietnamese even without its marks: `numpy`, `json`.
                Some(Lang::En)
            } else if !w.well_formed || vi == 0.0 {
                (en >= t.en_min).then_some(Lang::En)
            } else if en == 0.0 || vi - en > t.ambiguous {
                Some(Lang::Vi)
            } else if en - vi > t.ambiguous {
                Some(Lang::En)
            } else {
                None
            });
            return Verdict { evidence, ..none };
        }

        if let Some(lang) = user {
            return Verdict {
                restore: lang == Lang::En,
                ambiguous: false,
                evidence: Some(lang),
                english_if_followed: None,
            };
        }
        let en = lexicon::en_zipf(&raw);
        if !w.well_formed {
            // Not Vietnamese in any spelling. A known English word goes back to its
            // keystrokes; so does anything else, unless a letter was reshaped on
            // purpose — `khôngng` and `tôii` are slips in Vietnamese, and the raw
            // `khoongng` would be worse than the slip. Only a real English word says
            // the language is English.
            return Verdict {
                // Nine keys or more is not a slip on one syllable (`nghieengx` is the
                // longest there is, and it is well-formed): it is a name or identifier.
                restore: !w.marked || raw.len() >= 9 || lexicon::en_like(&raw),
                ambiguous: false,
                evidence: (en >= t.en_min).then_some(Lang::En),
                english_if_followed: None,
            };
        }

        let shown = w.shown.to_lowercase();
        // A pair settles it when the last word was Vietnamese, or when both were typed
        // with diacritic keys — `Rôm Rả` — but not on the back of a word nobody had to
        // compose: `this is a` must not become `this í a` because `í a` is a pair.
        let prev_is_vi = self.last.as_ref().is_some_and(|l| l.lang == Lang::Vi);
        let prev_composed = self.last.as_ref().is_some_and(|l| l.other.is_some());
        if (prev_is_vi || prev_composed)
            && self.prev_vi().is_some_and(|p| lexicon::vi_pair(&p, &shown))
        {
            // `bố thí`, `tất cả`: a pair Vietnamese writes, so this half is Vietnamese.
            return Verdict {
                restore: false,
                ambiguous: false,
                evidence: Some(Lang::Vi),
                english_if_followed: None,
            };
        }
        let vi_known = lexicon::vi_zipf(&shown);
        if vi_known >= t.common {
            // Everyday Vietnamese. Only a sentence that is already plainly English can
            // claim it.
            let restore = self.en_run >= 2 && en - vi_known > t.bias;
            return Verdict {
                restore,
                ambiguous: false,
                evidence: if restore {
                    Some(Lang::En)
                } else if en > vi_known - t.ambiguous {
                    None
                } else {
                    Some(Lang::Vi)
                },
                // Likelier English on its own: any plainly English word may follow.
                // A close call (`these`/`thế`, `been`/`bên`): only a very common one.
                english_if_followed: if restore {
                    None
                } else if en > vi_known + t.bias {
                    Some(0.0)
                } else if en > vi_known - 1.0 {
                    Some(6.0)
                } else {
                    None
                },
            };
        }
        if self.context == Some(Lang::Vi) && vi_known >= t.rare {
            // A real syllable in a Vietnamese sentence: `tôi nơ`, `ốc sên`.
            return Verdict {
                restore: false,
                ambiguous: en > vi_known,
                evidence: (en <= vi_known).then_some(Lang::Vi),
                english_if_followed: None,
            };
        }
        let vi = match vi_known {
            z if z > 0.0 => z,
            _ => t.vi_floor,
        };
        let pull = match self.context {
            Some(Lang::En) => t.context,
            Some(Lang::Vi) => -t.context,
            None => 0.0,
        };
        let margin = en - vi - t.bias;
        let restore = en > 0.0 && margin + pull > 0.0;
        let ambiguous = en > 0.0 && margin.abs() < t.ambiguous;
        Verdict {
            restore,
            ambiguous,
            evidence: (!ambiguous).then_some(if restore { Lang::En } else { Lang::Vi }),
            english_if_followed: None,
        }
    }

    fn finish(&mut self, ended_by: Option<char>) -> Outcome {
        let out = self.finish_word(ended_by);
        // Whatever comes next is glued to this character unless it is a space.
        self.glued = ended_by.filter(|c| !c.is_whitespace());
        out
    }

    fn finish_word(&mut self, ended_by: Option<char>) -> Outcome {
        if self.engine.is_empty() {
            // Another separator: it becomes part of what follows the last word. The end
            // of a sentence also ends what it says about the language.
            if ends_sentence(ended_by) {
                self.context = None;
                self.en_run = 0;
            }
            match (ended_by, self.last.as_mut()) {
                (Some(c), Some(last)) => last.sep.push(c),
                _ => self.last = None,
            }
            return Outcome::Pass;
        }

        // A word locked mid-way shows its keys as typed. Esc after it must still give
        // the Vietnamese composition, and a word Esc taught as Vietnamese composes.
        let mut pre = None;
        let mut locked_vi = None;
        if self.engine.is_locked() {
            let raw = self.engine.word().raw;
            if self.user_vi.contains(&raw.to_lowercase()) {
                pre = self.engine.restore();
            } else {
                let mut e = Engine::new(Config {
                    auto_restore: false,
                    ..*self.engine.config()
                });
                for c in raw.chars() {
                    e.key(c);
                }
                locked_vi = Some(e.text().to_string()).filter(|v| *v != raw);
            }
        }

        let w = self.engine.word();
        let keys = self.engine.keys().to_string();
        let verdict = if self.engine.config().auto_restore {
            self.judge(&w, ended_by)
        } else {
            Verdict::default()
        };
        // Does this word complete a pair with the Vietnamese form of the last one?
        let pair = self.engine.config().auto_restore
            && self
                .prev_vi()
                .is_some_and(|p| lexicon::vi_pair(&p, &w.shown.to_lowercase()));
        let mut edit = self.engine.end_word_as(verdict.restore);
        let (now, other) = if verdict.restore {
            (w.raw.clone(), w.shown.clone())
        } else {
            (w.shown.clone(), w.raw.clone())
        };

        // A pair gives back the diacritics the word before it lost: `room` + `rả` is
        // `rôm rả`. A Vietnamese word alone does not: `chạy test xong` is how mixed
        // writing looks, and `xong` is no reason to doubt `test`.
        if let Some(last) = self.last.as_mut() {
            let reverse = last.lang == Lang::En
                && last.other.is_some()
                && !verdict.restore
                && pair
                && w.changed();
            // `Thí` kept only for being common, then a plainly English word: `This is`.
            let to_english = last.lang == Lang::Vi
                && last
                    .english_if_followed
                    .is_some_and(|need| lexicon::en_zipf(&w.raw.to_lowercase()) >= need)
                && last.sep == " "
                && last.other.is_some()
                && verdict.evidence == Some(Lang::En)
                && !pair;
            if reverse || to_english {
                let prev = last.other.take().unwrap_or_default();
                edit = Some(Transform {
                    backspaces: w.shown.chars().count()
                        + last.sep.chars().count()
                        + last.shown.chars().count(),
                    insert: format!("{prev}{}{now}", last.sep),
                });
            }
        }

        if let Some(ev) = verdict.evidence {
            self.context = Some(ev);
            self.en_run = if ev == Lang::En { self.en_run + 1 } else { 0 };
        }
        if ends_sentence(ended_by) {
            self.context = None;
            self.en_run = 0;
        }
        let locked = locked_vi.is_some();
        self.last = ended_by.map(|c| Done {
            other: locked_vi.or(w.changed().then_some(other)),
            shown: now,
            lang: if verdict.restore || locked {
                Lang::En
            } else {
                Lang::Vi
            },
            ambiguous: verdict.ambiguous,
            english_if_followed: verdict.english_if_followed,
            raw: w.raw.to_lowercase(),
            sep: c.to_string(),
            keys: keys.clone(),
        });
        match chain(pre, edit) {
            Some(edit) => Outcome::Before(edit),
            None => Outcome::Pass,
        }
    }
}

/// One edit after the other, as a single edit.
fn chain(a: Option<Transform>, b: Option<Transform>) -> Option<Transform> {
    match (a, b) {
        (None, b) => b,
        (a, None) => a,
        (Some(a), Some(b)) => {
            let n = a.insert.chars().count();
            Some(if b.backspaces <= n {
                Transform {
                    backspaces: a.backspaces,
                    insert: a.insert.chars().take(n - b.backspaces).collect::<String>() + &b.insert,
                }
            } else {
                Transform {
                    backspaces: a.backspaces + b.backspaces - n,
                    insert: b.insert,
                }
            })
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

    /// Telex keys for a sentence written with diacritics, tone key at the end of each
    /// word: what a person types.
    fn telex(text: &str) -> Vec<Key> {
        let mut keys = String::new();
        for word in text.split_inclusive(|c: char| !c.is_alphabetic()) {
            let (w, tail): (String, String) = word.chars().partition(|c| c.is_alphabetic());
            match crate::syllable::parse(&w) {
                Some((letters, tone)) if !w.is_ascii() => {
                    for (i, l) in letters.iter().enumerate() {
                        keys.push(l.base);
                        if l.dstroke {
                            keys.push('d');
                        }
                        match l.vmod {
                            crate::VMod::Circumflex => keys.push(l.base.to_ascii_lowercase()),
                            crate::VMod::Breve => keys.push('w'),
                            crate::VMod::Horn => {
                                let pair = letters
                                    .get(i + 1)
                                    .is_some_and(|n| n.vmod == crate::VMod::Horn);
                                if !(l.base.eq_ignore_ascii_case(&'u') && pair) {
                                    keys.push('w');
                                }
                            }
                            crate::VMod::None => {}
                        }
                    }
                    keys.extend(match tone {
                        crate::Tone::Acute => Some('s'),
                        crate::Tone::Grave => Some('f'),
                        crate::Tone::Hook => Some('r'),
                        crate::Tone::Tilde => Some('x'),
                        crate::Tone::Dot => Some('j'),
                        crate::Tone::None => None,
                    });
                }
                _ => keys.push_str(&w),
            }
            keys.push_str(&tail);
        }
        chars(&keys)
    }

    /// Type it with detection on; it must come out exactly as written.
    fn types_as_written(text: &str) {
        let mut keys = telex(text);
        keys.push(Key::Finish);
        assert_eq!(restoring(&keys), text, "typing {text:?}");
    }

    #[test]
    fn everyday_vietnamese_is_never_taken_for_english() {
        for s in [
            "tôi ở bên này",
            "bên cạnh đó thì sao",
            "tất cả mọi người",
            "thế à, vậy thì thôi",
            "thí sinh đi thi",
            "kết quả thí điểm rất tốt",
            "anh ấy hay bố thí",
            "ăn ít thôi",
            "lát nữa gọi lại",
            "rút tiền ở đâu",
            "đi về nhà",
            "cả nhà đều khỏe",
            "nhớ đừng quên nhé",
            "châu Á",
            "ốc sên bò chậm",
            "tôi nơ cái hộp",
            "giải Rôm Rả",
            "validate bên Telco",
        ] {
            types_as_written(s);
        }
    }

    #[test]
    fn english_in_a_vietnamese_sentence_needs_no_fixing() {
        for s in [
            "chạy test lại đi",
            "deploy model lên server",
            "push code lên git",
            "check data rồi post lên group",
            "xem log ở đâu",
            "fix bug xong chưa",
            "mở windows ra",
            "dùng class này",
        ] {
            types_as_written(s);
        }
    }

    #[test]
    fn english_sentences_type_as_english() {
        for s in [
            "This is a test",
            "this function works",
            "if this is true",
            "see the list of options",
            "www",
            "the data pipeline",
        ] {
            types_as_written(s);
        }
    }

    #[test]
    fn a_vietnamese_word_after_a_close_call_wins_it_back() {
        // `thí` alone leans `this`; `nghiệm` settles it.
        types_as_written("thí nghiệm");
    }

    #[test]
    fn esc_after_a_word_swaps_it_and_remembers() {
        let cfg = Config {
            auto_restore: true,
            ..Config::default()
        };
        let mut s = Session::new(cfg);
        let mut out = String::new();
        let feed = |s: &mut Session, keys: Vec<Key>, out: &mut String| {
            for k in keys {
                match s.on_key(k) {
                    Outcome::Pass => {
                        if let Key::Char(c) = k {
                            out.push(c)
                        }
                    }
                    Outcome::Replace(t) | Outcome::Before(t) if matches!(k, Key::Undo) => {
                        for _ in 0..t.backspaces {
                            out.pop();
                        }
                        out.push_str(&t.insert);
                    }
                    Outcome::Replace(t) => {
                        for _ in 0..t.backspaces {
                            out.pop();
                        }
                        out.push_str(&t.insert);
                    }
                    Outcome::Before(t) => {
                        for _ in 0..t.backspaces {
                            out.pop();
                        }
                        out.push_str(&t.insert);
                        if let Key::Char(c) = k {
                            out.push(c)
                        }
                    }
                }
            }
        };
        // `docs` loses to `dóc` in a Vietnamese sentence — the price of never losing
        // Vietnamese. One Esc, once, and it is `docs` from then on.
        feed(&mut s, telex("đọc docs "), &mut out);
        assert_eq!(out, "đọc dóc ");
        feed(&mut s, vec![Key::Undo], &mut out);
        assert_eq!(out, "đọc docs ");
        assert_eq!(s.take_learned(), vec![("docs".to_string(), Lang::En)]);
        feed(&mut s, telex("đọc docs "), &mut out);
        assert_eq!(out, "đọc docs đọc docs ");
        out.clear();
        s.on_key(Key::Away);

        // `tét` is rare enough that `test` wins on its own...
        feed(&mut s, chars("test "), &mut out);
        assert_eq!(out, "test ");
        // ...Esc gives `tét`, and from then on `tét` it is.
        feed(&mut s, vec![Key::Undo], &mut out);
        assert_eq!(out, "tét ");
        assert_eq!(s.take_learned(), vec![("test".to_string(), Lang::Vi)]);
        feed(&mut s, chars("test "), &mut out);
        assert_eq!(out, "tét tét ");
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
