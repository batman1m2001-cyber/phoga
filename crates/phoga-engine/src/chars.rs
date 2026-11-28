//! Precomposed Vietnamese character tables.
//!
//! Every Vietnamese vowel is a (base letter, vowel modifier, tone) triple. We keep one
//! row per (base, modifier) and index it by tone, which makes composing and decomposing
//! a character a pair of table lookups instead of Unicode normalisation work.
//!
//! All output is NFC (single precomposed code point per letter). That matters for the
//! daemon: one character on screen must cost exactly one backspace to erase.

use crate::{Tone, VMod};

/// Rows are indexed by [`Tone`] as `usize`: none, acute, grave, hook, tilde, dot.
const ROWS: &[(char, VMod, [char; 6])] = &[
    ('a', VMod::None, ['a', 'á', 'à', 'ả', 'ã', 'ạ']),
    ('a', VMod::Breve, ['ă', 'ắ', 'ằ', 'ẳ', 'ẵ', 'ặ']),
    ('a', VMod::Circumflex, ['â', 'ấ', 'ầ', 'ẩ', 'ẫ', 'ậ']),
    ('e', VMod::None, ['e', 'é', 'è', 'ẻ', 'ẽ', 'ẹ']),
    ('e', VMod::Circumflex, ['ê', 'ế', 'ề', 'ể', 'ễ', 'ệ']),
    ('i', VMod::None, ['i', 'í', 'ì', 'ỉ', 'ĩ', 'ị']),
    ('o', VMod::None, ['o', 'ó', 'ò', 'ỏ', 'õ', 'ọ']),
    ('o', VMod::Circumflex, ['ô', 'ố', 'ồ', 'ổ', 'ỗ', 'ộ']),
    ('o', VMod::Horn, ['ơ', 'ớ', 'ờ', 'ở', 'ỡ', 'ợ']),
    ('u', VMod::None, ['u', 'ú', 'ù', 'ủ', 'ũ', 'ụ']),
    ('u', VMod::Horn, ['ư', 'ứ', 'ừ', 'ử', 'ữ', 'ự']),
    ('y', VMod::None, ['y', 'ý', 'ỳ', 'ỷ', 'ỹ', 'ỵ']),
];

/// Build the rendered character for a vowel triple. Returns `None` when the
/// (base, modifier) pair does not exist in Vietnamese, e.g. `i` with a horn.
pub fn vowel(base: char, vmod: VMod, tone: Tone) -> Option<char> {
    let lower = base.to_ascii_lowercase();
    let row = ROWS.iter().find(|(b, m, _)| *b == lower && *m == vmod)?;
    let c = row.2[tone as usize];
    Some(if base.is_ascii_uppercase() {
        upper(c)
    } else {
        c
    })
}

/// Uppercase a single precomposed Vietnamese character.
///
/// `char::to_uppercase` yields an iterator because some scripts grow when cased;
/// no Vietnamese letter does, so we take the single code point and keep the
/// signature infallible.
pub fn upper(c: char) -> char {
    c.to_uppercase().next().unwrap_or(c)
}

/// Is this ASCII letter a Vietnamese vowel letter?
pub fn is_vowel(base: char) -> bool {
    matches!(base.to_ascii_lowercase(), 'a' | 'e' | 'i' | 'o' | 'u' | 'y')
}

/// The set of non-ASCII characters the engine can ever emit, lowercase and uppercase.
///
/// The X11 backend needs this to size its keycode pool, and `phoga doctor` prints the
/// count. It is 134 characters: 66 lowercase vowels plus `đ`, and their uppercase forms.
pub fn all_non_ascii() -> Vec<char> {
    let mut out = Vec::with_capacity(134);
    for (_, _, row) in ROWS {
        for &c in row {
            if !c.is_ascii() {
                out.push(c);
                out.push(upper(c));
            }
        }
    }
    out.push('đ');
    out.push('Đ');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composes_each_triple() {
        assert_eq!(vowel('a', VMod::Circumflex, Tone::Acute), Some('ấ'));
        assert_eq!(vowel('u', VMod::Horn, Tone::Dot), Some('ự'));
        assert_eq!(vowel('e', VMod::None, Tone::None), Some('e'));
        assert_eq!(vowel('y', VMod::None, Tone::Hook), Some('ỷ'));
    }

    #[test]
    fn keeps_case() {
        assert_eq!(vowel('A', VMod::Circumflex, Tone::Acute), Some('Ấ'));
        assert_eq!(vowel('O', VMod::Horn, Tone::Grave), Some('Ờ'));
    }

    #[test]
    fn rejects_impossible_pairs() {
        assert_eq!(vowel('i', VMod::Horn, Tone::None), None);
        assert_eq!(vowel('e', VMod::Breve, Tone::None), None);
        assert_eq!(vowel('u', VMod::Circumflex, Tone::None), None);
    }

    #[test]
    fn every_emitted_char_is_one_code_point() {
        // The diff emitter assumes one rendered character costs one backspace.
        for c in all_non_ascii() {
            assert_eq!(
                c.to_string().chars().count(),
                1,
                "{c} is not a single code point"
            );
        }
    }

    #[test]
    fn non_ascii_set_is_complete_and_unique() {
        let all = all_non_ascii();
        assert_eq!(
            all.len(),
            134,
            "expected 134 non-ASCII Vietnamese characters"
        );
        let mut sorted = all.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(
            sorted.len(),
            all.len(),
            "duplicate characters in the emit set"
        );
    }
}
