//! How common a word is, in each language: the evidence for telling English from Vietnamese.
//!
//! Shape alone cannot do it. `test` composes to `tét` and `this` to `thí`, both perfectly
//! formed syllables, and `been` to `bên`, which is a very common one. What separates them
//! is how often each form is actually written. Both tables use the same scale, Zipf:
//! log10 of occurrences per billion words, so `7` is a word like `the` or `là` and `3` is
//! a word most people meet a few times a year.
//!
//! - `data/en.tsv`: English words, from the `wordfreq` project's frequency data.
//! - `data/vi.tsv`: Vietnamese syllables, counted on a few million words of real
//!   Vietnamese text and kept only when they are well-formed syllables (see
//!   `examples/lexgen.rs`).
//! - `data/vi2.tsv`: pairs of Vietnamese syllables that are written together — `thí
//!   điểm`, `bố thí`, `tất cả` — kept only where one of the two is also what some
//!   English word turns into under Telex. A pair is the strongest evidence there is: a
//!   single `thí` could be `this`, but `thí điểm` is not English.

use std::collections::HashMap;
use std::sync::OnceLock;

static EN_TSV: &str = include_str!("../data/en.tsv");
static VI_TSV: &str = include_str!("../data/vi.tsv");
static VI2_TSV: &str = include_str!("../data/vi2.tsv");

fn load(tsv: &'static str) -> HashMap<&'static str, f32> {
    tsv.lines()
        .filter_map(|l| {
            let (w, z) = l.split_once('\t')?;
            Some((w, z.parse().ok()?))
        })
        .collect()
}

fn en() -> &'static HashMap<&'static str, f32> {
    static T: OnceLock<HashMap<&'static str, f32>> = OnceLock::new();
    T.get_or_init(|| load(EN_TSV))
}

fn vi() -> &'static HashMap<&'static str, f32> {
    static T: OnceLock<HashMap<&'static str, f32>> = OnceLock::new();
    T.get_or_init(|| load(VI_TSV))
}

fn vi2() -> &'static std::collections::HashSet<&'static str> {
    static T: OnceLock<std::collections::HashSet<&'static str>> = OnceLock::new();
    T.get_or_init(|| {
        VI2_TSV
            .lines()
            .filter_map(|l| l.split_once('\t'))
            .map(|p| p.0)
            .collect()
    })
}

/// Are these two syllables, lowercase, a pair Vietnamese writes together?
pub fn vi_pair(first: &str, second: &str) -> bool {
    let mut key = String::with_capacity(first.len() + second.len() + 1);
    key.push_str(first);
    key.push(' ');
    key.push_str(second);
    vi2().contains(key.as_str())
}

/// Zipf frequency of an English word, lowercase; 0 when it is not in the table.
pub fn en_zipf(word: &str) -> f32 {
    en().get(word).copied().unwrap_or(0.0)
}

/// Is this, lowercase, an English word — or up to four common ones run together, the
/// way names in code are written (`mooncake`, `mongodb`, `googlellmservice`)?
pub fn en_like(word: &str) -> bool {
    // A short word deep in the long tail (`aaf`, `oof`) is more likely a Vietnamese
    // interjection or typo than English.
    let z = en_zipf(word);
    if z >= 3.0 || (word.len() >= 4 && z > 0.0) {
        return true;
    }
    if !word.is_ascii() || word.len() > 64 {
        return false;
    }
    // parts[i]: fewest pieces that spell word[..i], each a common-enough English word.
    let n = word.len();
    let mut parts = vec![u8::MAX; n + 1];
    parts[0] = 0;
    for end in 3..=n {
        for start in 0..=end - 3 {
            if parts[start] < 4 && en_zipf(&word[start..end]) >= 3.5 {
                parts[end] = parts[end].min(parts[start] + 1);
            }
        }
    }
    (2..=4).contains(&parts[n])
}

/// Zipf frequency of a Vietnamese syllable, lowercase; 0 when it is not in the table.
pub fn vi_zipf(syllable: &str) -> f32 {
    vi().get(syllable).copied().unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_load() {
        assert!(en_zipf("the") > 7.0);
        assert!(vi_zipf("là") > 6.0);
        assert_eq!(en_zipf("xyzzyq"), 0.0);
        assert!(vi_zipf("bên") > en_zipf("been") - 1.0);
        assert!(vi_pair("tất", "cả"));
        assert!(en_like("mooncake") && en_like("deepgram") && en_like("datapipeline"));
        assert!(!en_like("khoongng") && !en_like("tooii"));
        assert!(!vi_pair("cả", "windows"));
    }
}
