//! Build `data/vi.tsv` from token counts: keeps only well-formed syllables.
//!
//! ```text
//! cargo run -p phoga-engine --example lexgen -- MIN_COUNT < counts.tsv > data/vi.tsv
//! ```
//! Input: `token<TAB>count`, lowercase. Output: `syllable<TAB>zipf`, where zipf is
//! log10 of occurrences per billion tokens — the same scale wordfreq uses for English.
use phoga_engine::syllable;
use std::io::BufRead;

fn main() {
    let min: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(2);
    let rows: Vec<(String, u64)> = std::io::stdin()
        .lock()
        .lines()
        .map_while(Result::ok)
        .filter_map(|l| {
            let (w, n) = l.split_once('\t')?;
            Some((w.to_string(), n.trim().parse().ok()?))
        })
        .collect();
    let total: u64 = rows.iter().map(|r| r.1).sum();
    let mut out: Vec<(String, f64)> = rows
        .into_iter()
        .filter(|(w, n)| {
            *n >= min
                && syllable::parse(w).is_some_and(|(l, t)| {
                    l.iter().any(|x| x.is_vowel()) && syllable::is_word(&l, t)
                })
        })
        .map(|(w, n)| (w, (n as f64 / total as f64 * 1e9).log10()))
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    for (w, z) in out {
        println!("{w}\t{z:.1}");
    }
}
