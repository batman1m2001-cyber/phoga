//! Syllable model: where a tone mark goes, and whether a syllable is possible at all.
//!
//! A Vietnamese syllable is `onset + nucleus + coda`. Everything interesting about tone
//! placement depends on that split, and two consonant clusters make the split subtle:
//! in `qu-` the `u` and in `gi-` the `i` belong to the onset, not the nucleus. That is
//! why `quá` takes its tone on the `a` and not the `u`, and `giá` on the `a` and not the
//! `i`. Getting this wrong is the single most visible way an IME feels "not like Unikey".

use crate::chars::{self, is_vowel};
use crate::{Tone, ToneStyle, VMod};

/// One typed letter plus whatever modifier has been applied to it so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Letter {
    /// ASCII letter, case preserved as typed.
    pub base: char,
    /// Vowel modifier: breve, circumflex or horn.
    pub vmod: VMod,
    /// `d` carrying a stroke, i.e. `đ`.
    pub dstroke: bool,
}

impl Letter {
    pub fn plain(base: char) -> Self {
        Letter {
            base,
            vmod: VMod::None,
            dstroke: false,
        }
    }

    pub fn is_vowel(&self) -> bool {
        is_vowel(self.base)
    }

    /// Render this letter, optionally carrying the syllable's tone.
    pub fn render(&self, tone: Tone) -> char {
        if self.dstroke {
            return if self.base.is_ascii_uppercase() {
                'Đ'
            } else {
                'đ'
            };
        }
        if self.is_vowel() {
            if let Some(c) = chars::vowel(self.base, self.vmod, tone) {
                return c;
            }
        }
        self.base
    }

    /// The letter without its tone, lowercased: the form used for dictionary-style checks.
    pub fn bare_lower(&self) -> char {
        if self.dstroke {
            return 'đ';
        }
        if self.is_vowel() {
            if let Some(c) = chars::vowel(self.base.to_ascii_lowercase(), self.vmod, Tone::None) {
                return c;
            }
        }
        self.base.to_ascii_lowercase()
    }
}

/// The `onset | nucleus | coda` split of a letter sequence, as index ranges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Split {
    pub nucleus: core::ops::Range<usize>,
}

impl Split {
    pub fn has_coda(&self, letters: &[Letter]) -> bool {
        self.nucleus.end < letters.len()
    }
}

/// Split a letter sequence, honouring the `qu-` and `gi-` onset clusters.
pub fn split(letters: &[Letter]) -> Option<Split> {
    let first_vowel = letters.iter().position(|l| l.is_vowel())?;
    let mut start = first_vowel;

    // `qu` and `gi`: the vowel is part of the onset, but only when a real nucleus follows.
    // `gì` and `quạ` keep their vowel as the nucleus because nothing follows it.
    let lower: Vec<char> = letters
        .iter()
        .map(|l| l.base.to_ascii_lowercase())
        .collect();
    let glide_onset = (lower.first() == Some(&'q') && lower.get(1) == Some(&'u'))
        || (lower.first() == Some(&'g')
            && lower.get(1) == Some(&'i')
            && letters.get(1).map(|l| l.vmod) == Some(VMod::None));
    if glide_onset && first_vowel == 1 && letters.get(2).is_some_and(|l| l.is_vowel()) {
        start = 2;
    }

    let mut end = start;
    while end < letters.len() && letters[end].is_vowel() {
        end += 1;
    }
    if start >= end {
        return None;
    }
    Some(Split {
        nucleus: start..end,
    })
}

/// Index of the letter that should carry the tone mark, or `None` if there is no vowel.
///
/// The rules, in priority order:
/// 1. A vowel carrying a modifier wins (`ấ`, `ế`, `ộ`, `ờ`); with two of them, the later
///    one wins, which is what makes `ươ` take its tone on `ơ` (`rượu`) and `iê` on `ê`.
/// 2. A single-vowel nucleus takes it.
/// 3. With a coda, the last vowel takes it (`hoán`, `nguyễn`).
/// 4. Without a coda, the second-to-last vowel takes it (`hoà`i → `oai` → `khoái`).
///    For the three ambiguous clusters `oa`, `oe` and `uy` this is exactly the split
///    between the two accepted orthographies, so [`ToneStyle`] decides: `hòa`/`thủy`
///    (traditional) or `hoà`/`thuỷ` (modern).
pub fn tone_index(letters: &[Letter], style: ToneStyle) -> Option<usize> {
    let sp = split(letters)?;
    let nucleus = &letters[sp.nucleus.clone()];

    // 1. a modified vowel always wins; the last one if there are several.
    if let Some(off) = nucleus.iter().rposition(|l| l.vmod != VMod::None) {
        return Some(sp.nucleus.start + off);
    }

    // 2. single vowel.
    if nucleus.len() == 1 {
        return Some(sp.nucleus.start);
    }

    // 3. closed syllable: last vowel.
    if sp.has_coda(letters) {
        return Some(sp.nucleus.end - 1);
    }

    // 4. open syllable: penultimate vowel, with the oa/oe/uy carve-out.
    let bare: String = nucleus.iter().map(|l| l.bare_lower()).collect();
    if style == ToneStyle::Modern && matches!(bare.as_str(), "oa" | "oe" | "uy") {
        return Some(sp.nucleus.end - 1);
    }
    Some(sp.nucleus.end - 2)
}

/// Render a whole syllable, placing the tone on the right letter.
pub fn render(letters: &[Letter], tone: Tone, style: ToneStyle) -> String {
    let idx = if tone == Tone::None {
        None
    } else {
        tone_index(letters, style)
    };
    letters
        .iter()
        .enumerate()
        .map(|(i, l)| l.render(if Some(i) == idx { tone } else { Tone::None }))
        .collect()
}

const ONSETS: &[&str] = &[
    "", "b", "c", "ch", "d", "đ", "g", "gh", "gi", "h", "k", "kh", "l", "m", "n", "ng", "ngh",
    "nh", "p", "ph", "qu", "r", "s", "t", "th", "tr", "v", "x",
];

const NUCLEI: &[&str] = &[
    // single
    "a", "ă", "â", "e", "ê", "i", "o", "ô", "ơ", "u", "ư", "y", // two vowels
    "ai", "ao", "au", "ay", "âu", "ây", "eo", "êu", "ia", "iê", "iu", "oa", "oă", "oe", "oi", "oo",
    "ôi", "ôô", "ơi", "ua", "uâ", "uê", "ui", "uo", "uô", "uơ", "ưa", "ưi", "ươ", "ưu", "uy", "ya",
    "yê", // three vowels
    "iêu", "oai", "oao", "oay", "oeo", "uai", "uay", "uây", "uôi", "ươi", "ươu", "uya", "uyê",
    "uyu", "yêu",
];

/// Is this string of bare vowels a nucleus Vietnamese has?
pub(crate) fn is_nucleus(bare: &str) -> bool {
    NUCLEI.contains(&bare)
}

const CODAS: &[&str] = &["", "c", "ch", "m", "n", "ng", "nh", "p", "t"];

/// Codas that stop the airflow. Vietnamese syllables ending in one of these carry only
/// the rising or the heavy tone, never the falling, asking or tumbling ones.
const STOP_CODAS: &[&str] = &["c", "ch", "p", "t"];

/// Could this letter sequence be a Vietnamese syllable?
///
/// Shape-level only: it answers "does this fit Vietnamese phonotactics", not "is this a
/// word". `tét` passes because its shape is fine, even though no such word exists; that
/// is the known ceiling of dictionary-free checking, and why [`crate::Config::spell_check`]
/// defaults to off.
pub fn is_possible(letters: &[Letter], tone: Tone, style: ToneStyle) -> bool {
    let Some(sp) = split(letters) else {
        // No vowel at all: fine while a word is still being typed, as long as no tone is
        // pinned to nothing.
        return tone == Tone::None;
    };
    let bare: Vec<char> = letters.iter().map(|l| l.bare_lower()).collect();
    let onset: String = bare[..sp.nucleus.start].iter().collect();
    let nucleus: String = bare[sp.nucleus.clone()].iter().collect();
    let coda: String = bare[sp.nucleus.end..].iter().collect();

    if !ONSETS.contains(&onset.as_str()) {
        return false;
    }
    if !NUCLEI.contains(&nucleus.as_str()) {
        return false;
    }
    if !CODAS.contains(&coda.as_str()) {
        return false;
    }
    if STOP_CODAS.contains(&coda.as_str()) && matches!(tone, Tone::Grave | Tone::Hook | Tone::Tilde)
    {
        return false;
    }
    // A tone must have somewhere to sit.
    tone == Tone::None || tone_index(letters, style).is_some()
}

/// Every rime of written Vietnamese: the vowel nucleus together with its final consonant.
///
/// [`is_possible`] checks the nucleus and the coda separately, which is the right amount
/// of leniency while a word is still being typed. This table is for the opposite job,
/// judging a *finished* word, where the pairing matters: `oe` is a nucleus and `m` is a
/// coda, but `oem` is not a Vietnamese rime.
///
/// It errs on the side of inclusion — loan rimes like `oong`, `ooc` and `eng` are here,
/// and so is `êng`, which only occurs after `gi` (`giêng`). A real word that is missing
/// would be "restored" into raw keystrokes when the user hits space, which is far worse
/// than letting an English word through.
#[rustfmt::skip]
const RIMES: &[&str] = &[
    "a", "ac", "ach", "ai", "am", "an", "ang", "anh", "ao", "ap", "at", "au", "ay",
    "ăc", "ăm", "ăn", "ăng", "ăp", "ăt",
    "âc", "âm", "ân", "âng", "âp", "ât", "âu", "ây",
    "e", "ec", "em", "en", "eng", "eo", "ep", "et",
    "ê", "êc", "êch", "êm", "ên", "êng", "ênh", "êp", "êt", "êu",
    "i", "ia", "ich", "iêc", "iêm", "iên", "iêng", "iêp", "iêt", "iêu", "im", "in",
    "inh", "ip", "it", "iu",
    "o", "oa", "oac", "oach", "oai", "oam", "oan", "oang", "oanh", "oao", "oap", "oat",
    "oay", "oăc", "oăm", "oăn", "oăng", "oăt", "oc", "oe", "oen", "oeo", "oet", "oi",
    "om", "on", "ong", "ooc", "oong", "op", "ot",
    "ô", "ôc", "ôi", "ôm", "ôn", "ông", "ôp", "ôt",
    "ơ", "ơi", "ơm", "ơn", "ơp", "ơt",
    "u", "ua", "uân", "uâng", "uât", "uây", "uc", "uê", "uêch", "uênh", "ui", "um",
    "un", "ung", "uôc", "uôi", "uôm", "uôn", "uông", "uôt", "uơ", "up", "ut", "uy",
    "uya", "uych", "uyên", "uyêt", "uynh", "uyp", "uyt", "uyu",
    "ư", "ưa", "ưc", "ưi", "ưm", "ưn", "ưng", "ươc", "ươi", "ươm", "ươn", "ương",
    "ươp", "ươt", "ươu", "ưt", "ưu",
    "y", "yêm", "yên", "yêng", "yêt", "yêu", "ynh", "yt",
];

/// Is this finished word a well-formed Vietnamese syllable?
///
/// Stricter than [`is_possible`]: the onset must be a real onset and the nucleus and coda
/// must form a real rime together. Used when a word ends, to decide whether what the
/// engine composed is Vietnamese or an English word it mangled.
///
/// Still a shape check and not a dictionary. `dơn` passes, because `d` and `ơn` are both
/// fine even though no such word exists; so do `í`, `á` and `tét`, which are real
/// syllables that happen to be what `is`, `as` and `test` turn into.
pub fn is_word(letters: &[Letter], tone: Tone) -> bool {
    let Some(sp) = split(letters) else {
        return false;
    };
    let bare: Vec<char> = letters.iter().map(|l| l.bare_lower()).collect();
    let onset: String = bare[..sp.nucleus.start].iter().collect();
    let mut rime: String = bare[sp.nucleus.start..].iter().collect();
    // `k` is written for final `c` in names from the Central Highlands: Đắk Lắk.
    if rime.ends_with('k') {
        rime.pop();
        rime.push('c');
    }
    if !ONSETS.contains(&onset.as_str()) || !RIMES.contains(&rime.as_str()) {
        return false;
    }
    // A stop coda takes only the rising or the heavy tone. No tone at all is let through:
    // that is a Vietnamese word with its mark still missing, not an English one.
    let stop = ["c", "ch", "p", "t"].iter().any(|c| rime.ends_with(c));
    !(stop && matches!(tone, Tone::Grave | Tone::Hook | Tone::Tilde))
}
