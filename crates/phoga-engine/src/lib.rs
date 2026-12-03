//! Vietnamese input engine: keystrokes in, precomposed Vietnamese out.
//!
//! The engine holds no I/O and no platform code. It keeps one word of state and answers a
//! single question on every keystroke: *what edit turns what is on screen into what should
//! be on screen?* That answer is a [`Transform`] — a number of backspaces and a string to
//! type — which is all the daemon needs to drive a virtual keyboard.
//!
//! ```
//! use phoga_engine::{Config, Engine};
//!
//! let mut e = Engine::new(Config::default());
//! for c in "tieengs".chars() {
//!     e.key(c);
//! }
//! assert_eq!(e.text(), "tiếng");
//! ```
//!
//! # Why a diff and not a preedit
//!
//! IBus-based engines show an underlined "preedit" buffer and ask the application to
//! commit it. Applications disagree about how to render and when to commit it, which is
//! where the underline, the dropped characters and the Electron breakage come from. This
//! engine never asks for a preedit. It reports the edit, the daemon performs it with real
//! key events, and the application only ever sees finished text.
//!
//! The one invariant that makes this safe: every character the engine emits is a single
//! precomposed code point, so one visible character always costs exactly one backspace.
//! [`chars::all_non_ascii`] is the closed set of 134 such characters, and a test pins it.

pub mod chars;
pub mod lexicon;
pub mod method;
pub mod session;
pub mod syllable;

pub use method::{Action, Method, Target};
pub use session::{Key, Lang, Outcome, Session, Tuning};
pub use syllable::Letter;

/// The six Vietnamese tones. The discriminants index the rows in [`chars`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    /// ngang — no mark.
    #[default]
    None = 0,
    /// sắc — rising.
    Acute = 1,
    /// huyền — falling.
    Grave = 2,
    /// hỏi — asking.
    Hook = 3,
    /// ngã — tumbling.
    Tilde = 4,
    /// nặng — heavy.
    Dot = 5,
}

/// A mark that changes the vowel itself rather than its tone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VMod {
    #[default]
    None,
    /// ă
    Breve,
    /// â ê ô
    Circumflex,
    /// ơ ư
    Horn,
}

/// Which of the two accepted orthographies to use for `oa`, `oe` and `uy`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "lowercase"))]
pub enum ToneStyle {
    /// `hòa`, `thủy`, `qúy` — the mark sits on the first vowel. What Unikey does by
    /// default, and what most people have typed for twenty years.
    #[default]
    Traditional,
    /// `hoà`, `thuỷ`, `quý` — the mark sits on the last vowel. Unikey calls this
    /// "đặt dấu thanh kiểu mới".
    Modern,
}

/// Engine configuration.
#[derive(Clone, Copy, Debug, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, deny_unknown_fields))]
pub struct Config {
    pub method: Method,
    pub tone_style: ToneStyle,
    /// Refuse a diacritic when it would make the word impossible in Vietnamese, and take
    /// the keystroke literally instead, so `trong` + `f` does not silently become `tròng`
    /// in the middle of an English word.
    ///
    /// Off by default. The check is shape-level, not a dictionary, so it cannot save
    /// `test` from becoming `tét` — `tét` is a perfectly well-formed syllable. Turning it
    /// on trades predictability for a little less friction; the toggle hotkey is the
    /// reliable way to type English.
    pub spell_check: bool,
    /// English detection: give English words back as they were typed. Each finished
    /// word is judged on its shape, on how common it is in each language
    /// ([`lexicon`]) and on the words around it; see [`Session`] for the rules. Built so
    /// that everyday Vietnamese always types, and anything else can be swapped with Esc,
    /// which is remembered.
    ///
    /// Off by default.
    pub auto_restore: bool,
}

/// What happened when a word ended. See [`Engine::end_word`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WordEnd {
    /// The edit that puts the raw keystrokes back, when the word was judged not to be
    /// Vietnamese. Apply it before typing whatever ended the word.
    pub fix: Option<Transform>,
    /// `(composed, raw)` for a word the engine changed and kept. The caller can hold on
    /// to it to offer an undo after the fact.
    pub kept: Option<(String, String)>,
}

/// A finished word, as the engine saw it: what was typed and what it became.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WordInfo {
    /// The keystrokes exactly as typed.
    pub raw: String,
    /// What the engine put on screen.
    pub shown: String,
    /// Has at least one vowel. Words without one (`đc`, `đt`) are never second-guessed.
    pub has_vowel: bool,
    /// What is on screen is a well-formed Vietnamese syllable.
    pub well_formed: bool,
    /// The typist reshaped a letter on purpose — `aa`, `dd`, `ow` — which nobody does
    /// by accident in English. A lone `w` turned `ư` does not count.
    pub marked: bool,
    /// Esc forced this word to be composed: it is Vietnamese, whatever it looks like.
    pub forced: bool,
    /// The letters fit Vietnamese spelling if diacritics are ignored — `duoc`, `nhieu`,
    /// typed without marks. A word that fails even this (`numpy`) is foreign.
    pub loose_shape: bool,
    /// A diacritic key was pressed twice to type it as a letter (`tesst` → `test`).
    pub escaped: bool,
}

impl WordInfo {
    pub fn changed(&self) -> bool {
        self.raw != self.shown
    }
}

/// The edit that turns the text currently on screen into the text that should be there.
///
/// Apply it in order: send `backspaces` backspaces, then type `insert`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Transform {
    pub backspaces: usize,
    pub insert: String,
}

impl Transform {
    /// Type one character with no deletion: what a key that the engine does not touch does.
    pub fn literal(c: char) -> Self {
        Transform {
            backspaces: 0,
            insert: c.to_string(),
        }
    }

    pub fn is_noop(&self) -> bool {
        self.backspaces == 0 && self.insert.is_empty()
    }
}

/// One word's worth of composition state.
#[derive(Clone, Debug)]
pub struct Engine {
    cfg: Config,
    letters: Vec<Letter>,
    tone: Tone,
    /// What the engine last told the daemon to put on screen. The diff baseline.
    shown: String,
    /// The keystrokes of this word exactly as typed, for putting them back.
    raw: String,
    /// A tone key was pressed twice to get the letter instead (`ass` → `as`). From there
    /// to the end of the word tone keys are plain letters, so `asss` is `ass` and not `ás`.
    no_tone: bool,
    /// The same for the keys that reshape a letter (`aaa` → `aa`, `ww` → `w`, `ddd` → `dd`).
    no_mod: bool,
    /// The `ư` that a lone Telex `w` turned into: its index, and the key as typed, so a
    /// second `w` can turn it back into the letter.
    w_letter: Option<(usize, char)>,
    /// The word cannot be Vietnamese, so the keys go through as typed until it ends.
    /// Only with [`Config::auto_restore`].
    locked: bool,
    /// Esc on a locked word: compose it after all, and do not lock it again.
    forced: bool,
    enabled: bool,
}

impl Engine {
    pub fn new(cfg: Config) -> Self {
        Engine {
            cfg,
            letters: Vec::with_capacity(16),
            tone: Tone::None,
            shown: String::new(),
            raw: String::new(),
            no_tone: false,
            no_mod: false,
            w_letter: None,
            locked: false,
            forced: false,
            enabled: true,
        }
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }

    /// Replace the configuration. Drops the word in progress, since the new method may
    /// read the same keystrokes differently.
    pub fn set_config(&mut self, cfg: Config) {
        self.cfg = cfg;
        self.reset();
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Turn Vietnamese composition on or off. Disabling drops the word in progress so the
    /// next keystroke starts clean.
    pub fn set_enabled(&mut self, on: bool) {
        self.enabled = on;
        self.reset();
    }

    /// The Vietnamese text of the word in progress.
    pub fn text(&self) -> &str {
        &self.shown
    }

    /// Forget the word in progress without emitting anything. Called on a word break: a
    /// space, a punctuation mark, an arrow key, a click.
    pub fn reset(&mut self) {
        self.letters.clear();
        self.tone = Tone::None;
        self.shown.clear();
        self.raw.clear();
        self.no_tone = false;
        self.no_mod = false;
        self.w_letter = None;
        self.locked = false;
        self.forced = false;
    }

    /// The keystrokes of the word in progress, exactly as typed.
    pub fn keys(&self) -> &str {
        &self.raw
    }

    /// Take up a finished word again, as when Backspace deletes the space after it:
    /// replay its keys so the next key edits it. `shown` is what is on screen for it;
    /// false, with nothing in progress, when no replay puts exactly that there.
    pub fn resume(&mut self, keys: &str, shown: &str) -> bool {
        // Replaying is quadratic in the word; nobody edits the tone of a 40-letter word.
        if keys.chars().count() > 24 {
            self.reset();
            return false;
        }
        for forced in [false, true] {
            self.reset();
            self.forced = forced;
            for c in keys.chars() {
                self.key(c);
            }
            if self.shown == shown {
                return true;
            }
        }
        self.reset();
        if keys == shown && !keys.is_empty() {
            // Given back as typed: carry on as typed.
            self.raw = keys.to_string();
            self.shown = keys.to_string();
            self.letters = keys.chars().map(Letter::plain).collect();
            self.locked = true;
            return true;
        }
        false
    }

    /// Has the word been given up on as not Vietnamese?
    pub fn is_locked(&self) -> bool {
        self.locked
    }

    /// No word in progress.
    pub fn is_empty(&self) -> bool {
        self.raw.is_empty() && self.letters.is_empty()
    }

    /// The word in progress, for judging it before it ends.
    pub fn word(&self) -> WordInfo {
        let has_vowel = self.letters.iter().any(|l| l.is_vowel());
        WordInfo {
            // A key pressed twice to get the letter (`tesst` → `test`) already chose
            // what is on screen: there is nothing to put back.
            raw: self.raw.clone(),
            escaped: self.escaped(),
            shown: self.shown.clone(),
            has_vowel,
            well_formed: has_vowel && syllable::is_word(&self.letters, self.tone),
            marked: self.marked(),
            forced: self.forced,
            loose_shape: has_vowel && syllable::is_word_loose(&self.letters),
        }
    }

    /// A diacritic key was pressed twice to type it as a letter.
    fn escaped(&self) -> bool {
        self.no_tone || self.no_mod
    }

    /// See [`WordInfo::marked`].
    fn marked(&self) -> bool {
        self.letters.iter().enumerate().any(|(i, l)| {
            l.dstroke || (l.vmod != VMod::None && self.w_letter.map(|w| w.0) != Some(i))
        })
    }

    /// End the word, putting the raw keystrokes back if `restore`. Returns the edit that
    /// does it, if any. The caller has already decided; see [`Session`] for how.
    pub fn end_word_as(&mut self, restore: bool) -> Option<Transform> {
        let fix = (restore && self.changed()).then(|| self.undo_edit());
        self.reset();
        fix
    }

    /// Has the engine turned this word into something other than what was typed?
    pub fn changed(&self) -> bool {
        self.raw != self.shown
    }

    /// The edit from what is on screen to the raw keystrokes.
    fn undo_edit(&self) -> Transform {
        let common = self
            .shown
            .chars()
            .zip(self.raw.chars())
            .take_while(|(a, b)| a == b)
            .count();
        Transform {
            backspaces: self.shown.chars().count() - common,
            insert: self.raw.chars().skip(common).collect(),
        }
    }

    /// Put back exactly what was typed and end the word. The undo key.
    ///
    /// Returns `None` when there is nothing to undo, so the caller can let the key do
    /// whatever it normally does.
    pub fn restore(&mut self) -> Option<Transform> {
        if self.locked {
            // The keys went through as typed because the word looked foreign. Undo
            // means the opposite here: compose them after all.
            let raw = std::mem::take(&mut self.raw);
            let shown = std::mem::take(&mut self.shown);
            self.reset();
            self.forced = true;
            for c in raw.chars() {
                self.key(c);
            }
            let next = std::mem::replace(&mut self.shown, shown);
            let edit = self.diff_to(&next);
            self.shown = next;
            return (!edit.is_noop()).then_some(edit);
        }
        if !self.changed() {
            return None;
        }
        let edit = self.undo_edit();
        self.reset();
        Some(edit)
    }

    /// End the word because a space, punctuation mark or the like is about to be typed.
    ///
    /// If the engine changed the word and the result is not a well-formed Vietnamese
    /// syllable, the user was almost certainly typing something else — English, a
    /// command, a name — and [`WordEnd::fix`] carries the edit that puts their keystrokes
    /// back. Words with no vowel are never touched: `đc`, `đt` and friends are things
    /// people type on purpose.
    pub fn end_word(&mut self) -> WordEnd {
        let mut out = WordEnd::default();
        if self.changed() {
            let has_vowel = self.letters.iter().any(|l| l.is_vowel());
            if self.cfg.auto_restore && has_vowel && !syllable::is_word(&self.letters, self.tone) {
                out.fix = Some(self.undo_edit());
            } else {
                out.kept = Some((self.shown.clone(), self.raw.clone()));
            }
        }
        self.reset();
        out
    }

    /// Does this key take part in composing a word under the current method?
    pub fn composes(&self, key: char) -> bool {
        self.enabled && self.cfg.method.composes(key)
    }

    /// Feed one composing keystroke and get back the edit to perform.
    ///
    /// Only call this for keys where [`Engine::composes`] is true. Anything else is a word
    /// break: call [`Engine::reset`] and let the key through untouched.
    pub fn key(&mut self, c: char) -> Transform {
        if !self.enabled {
            return Transform::literal(c);
        }
        self.raw.push(c);
        if self.locked {
            self.letters.push(Letter::plain(c));
            return self.flush();
        }
        let snapshot = (self.letters.clone(), self.tone);
        let was_escaped = self.escaped();
        let consumed = match self.cfg.method.action(c) {
            Some(Action::Tone(_) | Action::ClearTone) if self.no_tone => false,
            Some(Action::Mod(..) | Action::DStroke(_) | Action::Horn4W) if self.no_mod => false,
            Some(action) => self.act(action, c),
            None => false,
        };
        if !consumed {
            self.letters.push(Letter::plain(c));
        }

        if self.cfg.spell_check
            && consumed
            && !syllable::is_possible(&self.letters, self.tone, self.cfg.tone_style)
        {
            // The diacritic made the word impossible. Take the keystroke at face value.
            let (letters, tone) = snapshot.clone();
            self.letters = letters;
            self.tone = tone;
            self.letters.push(Letter::plain(c));
        }
        if self.cfg.auto_restore
            && !self.forced
            && !self.escaped()
            && !self.marked()
            && !syllable::could_be(&self.letters)
        {
            // Not Vietnamese whatever comes next: put back what was typed and stop
            // composing, so `windows` never shows a `ư` on the way. Not when a letter
            // was reshaped on purpose: `khôngg` is a slip, and the end of the word
            // decides it.
            self.locked = true;
            self.tone = Tone::None;
            self.w_letter = None;
            self.letters = self.raw.chars().map(Letter::plain).collect();
        } else if self.cfg.auto_restore
            && !self.forced
            && was_escaped
            && !syllable::could_be(&self.letters)
        {
            // The same after a key pressed twice (`passsword`), except that the screen,
            // not the raw keys, is what the person chose: keep it and add this key as typed.
            let (letters, tone) = snapshot.clone();
            self.locked = true;
            self.letters = letters;
            self.tone = tone;
            self.w_letter = None;
            self.letters.push(Letter::plain(c));
        }
        self.flush()
    }

    /// Handle a backspace.
    ///
    /// Returns `None` when there is no word in progress, which means the daemon should let
    /// the physical backspace reach the application untouched. Otherwise it returns the
    /// edit that removes one *visible* character — not one keystroke. Backspacing `tiếng`
    /// gives `tiến`, keeping the tone, because that is what the user sees happening.
    pub fn backspace(&mut self) -> Option<Transform> {
        if self.letters.is_empty() {
            self.reset();
            return None;
        }
        let carries_tone = syllable::tone_index(&self.letters, self.cfg.tone_style);
        let removed = self.letters.len() - 1;
        self.letters.pop();
        if carries_tone == Some(removed) || self.letters.is_empty() {
            self.tone = Tone::None;
        }
        // Editing by hand is a fresh start: whatever was escaped earlier can be typed again.
        self.no_tone = false;
        self.no_mod = false;
        if self.w_letter.is_some_and(|(i, _)| i >= self.letters.len()) {
            self.w_letter = None;
        }
        let edit = self.flush();
        // After an edit by hand the original keystrokes no longer describe the word, so
        // what is on screen becomes the new baseline and there is nothing to put back.
        self.raw = self.shown.clone();
        Some(edit)
    }

    /// Keep `uơ`, `ưo` and `ươ` apart, which depends on what follows.
    ///
    /// Vietnamese has no open `ươ`: with nothing after it the pair is written `uơ`
    /// (`thuở`, `huơ`), and with a final consonant or glide it is `ươ` (`nước`, `người`,
    /// `rượu`). The typist presses the same keys either way, so the `u` gains or loses
    /// its horn as the word grows.
    fn settle_uo(&mut self) {
        let Some(sp) = syllable::split(&self.letters) else {
            return;
        };
        let n = sp.nucleus;
        for i in n.start..n.end.saturating_sub(1) {
            let is_pair = self.letters[i].base.eq_ignore_ascii_case(&'u')
                && self.letters[i + 1].base.eq_ignore_ascii_case(&'o')
                && self.letters[i + 1].vmod == VMod::Horn;
            let open = i + 2 == self.letters.len();
            if is_pair {
                self.letters[i].vmod = if open { VMod::None } else { VMod::Horn };
            }
            // And the other way round: `ưo` with something after it can only be `ươ`, so
            // `truwong` is `trương` without a second `w`.
            let half = self.letters[i].base.eq_ignore_ascii_case(&'u')
                && self.letters[i].vmod == VMod::Horn
                && self.letters[i + 1].base.eq_ignore_ascii_case(&'o')
                && self.letters[i + 1].vmod == VMod::None;
            if half && !open {
                self.letters[i + 1].vmod = VMod::Horn;
            }
        }
    }

    /// The edit from what is on screen to `next`.
    fn diff_to(&self, next: &str) -> Transform {
        let common = self
            .shown
            .chars()
            .zip(next.chars())
            .take_while(|(a, b)| a == b)
            .count();
        Transform {
            backspaces: self.shown.chars().count() - common,
            insert: next.chars().skip(common).collect(),
        }
    }

    /// Re-render and diff against what is on screen.
    fn flush(&mut self) -> Transform {
        if !self.locked {
            self.settle_uo();
        }
        let next = syllable::render(&self.letters, self.tone, self.cfg.tone_style);
        let common = self
            .shown
            .chars()
            .zip(next.chars())
            .take_while(|(a, b)| a == b)
            .count();
        let backspaces = self.shown.chars().count() - common;
        let insert: String = next.chars().skip(common).collect();
        self.shown = next;
        Transform { backspaces, insert }
    }

    /// Carry out an action. Returns true when the keystroke was absorbed by the diacritic
    /// and should not also appear as a letter.
    fn act(&mut self, action: Action, key: char) -> bool {
        match action {
            Action::Tone(t) => {
                if self.tone == t {
                    // Same tone key twice: undo it and take the key literally (`ass` → `as`).
                    self.tone = Tone::None;
                    self.no_tone = true;
                    false
                } else if syllable::tone_index(&self.letters, self.cfg.tone_style).is_some() {
                    self.tone = t;
                    true
                } else {
                    false
                }
            }
            Action::ClearTone => {
                if self.tone != Tone::None {
                    self.tone = Tone::None;
                    true
                } else {
                    false
                }
            }
            Action::Mod(vmod, target) => {
                // VNI `7` shares the `uo` rule with Telex `w`: both vowels or neither.
                if vmod == VMod::Horn && target == Target::LastAccepting {
                    if let Some(done) = self.act_horn_pair() {
                        return done;
                    }
                }
                match self.find_mod_target(vmod, target) {
                    Some(i) => self.set_vmod(i, vmod),
                    None => false,
                }
            }
            Action::DStroke(target) => {
                let found = match target {
                    Target::Doubled(_) => self
                        .letters
                        .last()
                        .filter(|l| l.base.eq_ignore_ascii_case(&'d'))
                        .map(|_| self.letters.len() - 1)
                        .or_else(|| self.late_d()),
                    Target::LastAccepting => self
                        .letters
                        .iter()
                        .rposition(|l| l.base.eq_ignore_ascii_case(&'d')),
                };
                match found {
                    Some(i) if self.letters[i].dstroke => {
                        self.letters[i].dstroke = false;
                        self.no_mod = true;
                        false
                    }
                    Some(i) => {
                        self.letters[i].dstroke = true;
                        true
                    }
                    None => false,
                }
            }
            Action::Horn4W => self.act_w(key),
        }
    }

    /// Telex `w`, which has three jobs depending on what it follows.
    fn act_w(&mut self, key: char) -> bool {
        // `ww`: the first `w` became `ư`, the second says a `w` was what was wanted.
        if let Some((i, typed)) = self.w_letter {
            if i + 1 == self.letters.len() {
                self.letters[i] = Letter::plain(typed);
                self.w_letter = None;
                self.no_mod = true;
                return true;
            }
        }

        let Some(nucleus) = syllable::split(&self.letters).map(|s| s.nucleus) else {
            // No vowel yet: `w` is itself the vowel `ư`. `tw` → `tư`.
            let base = if key.is_ascii_uppercase() { 'U' } else { 'u' };
            self.w_letter = Some((self.letters.len(), key));
            self.letters.push(Letter {
                base,
                vmod: VMod::Horn,
                dstroke: false,
            });
            return true;
        };

        if let Some(done) = self.act_horn_pair() {
            return done;
        }

        // A second `w` takes back what the first one did: `aww` → `aw`, `muaww` → `muaw`.
        let marked = |l: &Letter| matches!(l.vmod, VMod::Horn | VMod::Breve);
        if self.letters[nucleus.clone()].iter().any(marked) {
            for i in nucleus {
                if marked(&self.letters[i]) {
                    self.letters[i].vmod = VMod::None;
                }
                if let Some((_, typed)) = self.w_letter.filter(|&(w, _)| w == i) {
                    self.letters[i] = Letter::plain(typed);
                    self.w_letter = None;
                }
            }
            self.no_mod = true;
            return false;
        }

        // Otherwise one of the `a`, `o`, `u` of the nucleus takes the mark, and its own
        // identity decides which: a breve for `a`, a horn for `o` and `u`. The last one
        // that leaves a real Vietnamese nucleus wins, which gives `hoăc` for `hoawc` but
        // `mưa` for `muaw` and `hưu` for `huuw`: there is no `uă` or `uư`.
        let mark = |l: &Letter| {
            if l.base.eq_ignore_ascii_case(&'a') {
                VMod::Breve
            } else {
                VMod::Horn
            }
        };
        let candidates: Vec<usize> = nucleus
            .clone()
            .rev()
            .filter(|&i| matches!(self.letters[i].base.to_ascii_lowercase(), 'a' | 'o' | 'u'))
            .collect();
        let fits = |&i: &usize| {
            let mut trial = self.letters[nucleus.clone()].to_vec();
            trial[i - nucleus.start].vmod = mark(&self.letters[i]);
            let bare: String = trial.iter().map(|l| l.bare_lower()).collect();
            syllable::is_nucleus(&bare)
        };
        let found = candidates
            .iter()
            .copied()
            .find(|i| fits(i))
            .or(candidates.first().copied());
        match found {
            Some(i) => {
                let vmod = mark(&self.letters[i]);
                self.set_vmod(i, vmod)
            }
            None => false,
        }
    }

    /// Put the horn on an adjacent `uo` inside the nucleus, or take it off both.
    ///
    /// `ươ` is one unit in Vietnamese and is always written with both horns, so a single
    /// keystroke has to mark both vowels. The pair can sit anywhere in the nucleus —
    /// `uo` in `nước`, `uoi` in `người`, `uou` in `rượu` — which is why this scans the
    /// nucleus instead of looking only at the last two letters.
    ///
    /// Returns `None` when there is no such pair, leaving the caller to its own rules.
    fn act_horn_pair(&mut self) -> Option<bool> {
        let nucleus = syllable::split(&self.letters)?.nucleus;
        let (a, b) = (nucleus.start..nucleus.end.saturating_sub(1))
            .find(|&i| {
                self.letters[i].base.eq_ignore_ascii_case(&'u')
                    && self.letters[i + 1].base.eq_ignore_ascii_case(&'o')
            })
            .map(|i| (i, i + 1))?;

        // The `o` alone tells whether the horn is on: the `u` follows it, see `settle_uo`.
        if self.letters[b].vmod == VMod::Horn {
            self.letters[a].vmod = VMod::None;
            self.letters[b].vmod = VMod::None;
            self.no_mod = true;
            return Some(false);
        }
        self.letters[a].vmod = VMod::Horn;
        self.letters[b].vmod = VMod::Horn;
        Some(true)
    }

    /// Set a vowel modifier, or clear it when it is already there.
    ///
    /// Returns true when the keystroke was absorbed; false means it was a repeat, the
    /// mark is now gone, and the key should land as a plain letter (`aaa` → `aa`).
    fn set_vmod(&mut self, i: usize, vmod: VMod) -> bool {
        if self.letters[i].vmod == vmod {
            self.letters[i].vmod = VMod::None;
            self.no_mod = true;
            false
        } else {
            self.letters[i].vmod = vmod;
            true
        }
    }

    /// The `d` that opens the word, for a second `d` typed later on: `dangd` → `đang`.
    ///
    /// People type the stroke when they notice it is missing, which is often after the
    /// rest of the syllable. Only taken when the word so far is shaped like Vietnamese,
    /// so `decided` is left alone.
    fn late_d(&self) -> Option<usize> {
        let first = self.letters.first()?;
        if !first.base.eq_ignore_ascii_case(&'d') {
            return None;
        }
        if first.dstroke {
            // Already there: the caller takes it off again, like any repeated key.
            return Some(0);
        }
        let mut trial = self.letters.clone();
        trial[0].dstroke = true;
        syllable::is_possible(&trial, self.tone, self.cfg.tone_style).then_some(0)
    }

    /// A vowel in the nucleus for a doubling key typed later on: `tiengse` → `tiếng`,
    /// `caua` → `câu`. Same idea as [`Engine::late_d`], and the same guard: the result
    /// has to be a possible syllable, which is what keeps `ngoeo` from becoming `ngôe`.
    fn late_vowel(&self, key: char, vmod: VMod) -> Option<usize> {
        let nucleus = syllable::split(&self.letters)?.nucleus;
        let matches = |i: &usize| self.letters[*i].base.eq_ignore_ascii_case(&key);
        if let Some(i) = nucleus
            .clone()
            .rev()
            .filter(matches)
            .find(|&i| self.letters[i].vmod == vmod)
        {
            return Some(i);
        }
        nucleus.rev().filter(matches).find(|&i| {
            if self.letters[i].vmod != VMod::None {
                return false;
            }
            let mut trial = self.letters.clone();
            trial[i].vmod = vmod;
            syllable::is_possible(&trial, self.tone, self.cfg.tone_style)
        })
    }

    fn find_mod_target(&self, vmod: VMod, target: Target) -> Option<usize> {
        let accepts = |l: &Letter| {
            l.vmod == vmod || (l.is_vowel() && chars::vowel(l.base, vmod, Tone::None).is_some())
        };
        match target {
            Target::Doubled(k) => {
                let i = self.letters.len().checked_sub(1)?;
                let l = &self.letters[i];
                if l.base.eq_ignore_ascii_case(&k) && accepts(l) {
                    return Some(i);
                }
                self.late_vowel(k, vmod)
            }
            Target::LastAccepting => self.letters.iter().rposition(accepts),
        }
    }
}

impl Default for Engine {
    fn default() -> Self {
        Engine::new(Config::default())
    }
}
