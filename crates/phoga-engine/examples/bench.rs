//! Usability benchmark: how much fixing does a person do with each kind of input method?
//!
//! ```text
//! cargo run --release -p phoga-engine --example bench -- [style] < lines.txt
//! ```
//!
//! Every line is typed as a person would (Telex for Vietnamese words, ASCII words exactly
//! as written) under four input methods:
//!
//! - `plain`: Telex with no English handling at all (Unikey, ibus-bamboo defaults).
//! - `shape`: gives the keystrokes back only when the result cannot be a Vietnamese
//!   syllable (OpenKey's spell-check restore, phoga's old `auto_restore`).
//! - `phoga-`: phoga's detection, and the person fixes mistakes the old way.
//! - `phoga`: phoga's detection; a wrong word is fixed with one Esc right after it, which
//!   phoga remembers.
//!
//! The old way to fix a word: delete what is shown, switch the input method off, retype
//! it, switch back on: `shown + keys + 2` keys.
#[allow(dead_code)]
#[path = "eval.rs"]
mod eval;

use eval::{apply, decompose, is_vn, same, telex};
use phoga_engine::{syllable, Config, Key, Outcome, Session, Transform};
use std::io::BufRead;

struct Line {
    keys: Vec<Key>,
    /// After which key index each word (alphabetic run) is complete.
    words: Vec<String>,
    typed: Vec<String>,
}

fn prepare(line: &str, style: &str, nword: &mut usize) -> Option<Line> {
    let mut keys = Vec::new();
    let (mut words, mut typed) = (Vec::new(), Vec::new());
    let mut word = String::new();
    let mut flush = |word: &mut String, keys: &mut Vec<Key>| -> Option<()> {
        if word.is_empty() {
            return Some(());
        }
        let after = match style {
            "after" => true,
            "mix" => *nword % 2 == 1,
            _ => false,
        };
        *nword += 1;
        let t = if is_vn(word) {
            telex(word, after)?
        } else {
            word.clone()
        };
        keys.extend(t.chars().map(Key::Char));
        words.push(std::mem::take(word));
        typed.push(t);
        Some(())
    };
    for c in line.chars() {
        if c.is_alphabetic() {
            decompose(c)?;
            word.push(c);
        } else {
            flush(&mut word, &mut keys)?;
            keys.push(Key::Char(c));
        }
    }
    flush(&mut word, &mut keys)?;
    keys.push(Key::Finish);
    Some(Line { keys, words, typed })
}

fn runs(s: &str) -> Vec<String> {
    let mut v = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        if c.is_alphabetic() {
            cur.push(c);
        } else if !cur.is_empty() {
            v.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        v.push(cur);
    }
    v
}

fn feed(s: &mut Session, key: Key, out: &mut String) {
    let pass = |out: &mut String| {
        if let Key::Char(c) = key {
            out.push(c)
        }
    };
    match s.on_key(key) {
        Outcome::Pass => pass(out),
        Outcome::Replace(t) => apply(&t, out),
        Outcome::Before(t) => {
            apply(&t, out);
            pass(out);
        }
    }
}

fn type_plain(l: &Line) -> String {
    let mut s = Session::new(Config::default());
    let mut out = String::new();
    for &k in &l.keys {
        feed(&mut s, k, &mut out);
    }
    out
}

fn old_cost(shown: &str, keys: &str) -> usize {
    shown.chars().count() + keys.chars().count() + 2
}

#[derive(Default)]
struct Tally {
    words: usize,
    keys: usize,
    fixes: usize,
    esc: usize,
    extra: usize,
    vn_fix: usize,
    en_fix: usize,
    half: [(usize, usize); 2],
    bad: std::collections::HashMap<String, usize>,
}

fn main() {
    let style = std::env::args().nth(1).unwrap_or_else(|| "mix".into());
    let lines: Vec<String> = std::io::stdin()
        .lock()
        .lines()
        .map_while(Result::ok)
        .collect();
    let n = lines.len();
    let names = ["plain", "shape", "phoga-", "phoga"];
    let mut t: Vec<Tally> = (0..4).map(|_| Tally::default()).collect();
    let mut ph = Session::new(Config {
        auto_restore: true,
        ..Config::default()
    });
    let mut ph0 = Session::new(Config {
        auto_restore: true,
        ..Config::default()
    });
    let mut nword = 0;
    let mut skipped = 0;

    for (li, line) in lines.iter().enumerate() {
        let Some(l) = prepare(line, &style, &mut nword) else {
            skipped += 1;
            continue;
        };
        let half = (li * 2 >= n) as usize;
        let plain = runs(&type_plain(&l));
        if plain.len() != l.words.len() {
            skipped += 1;
            continue;
        }
        // A Vietnamese word counts only where Telex can type it at all.
        let counts: Vec<bool> = l
            .words
            .iter()
            .zip(&plain)
            .map(|(w, p)| !is_vn(w) || same(w, p))
            .collect();
        let nkeys = l.keys.len();
        let wc = counts.iter().filter(|&&c| c).count();

        let charge = |t: &mut Tally, i: usize, shown: &str, esc: bool| {
            let w = &l.words[i];
            t.fixes += 1;
            t.half[half].1 += 1;
            if esc {
                t.esc += 1;
                t.extra += 1;
            } else {
                t.extra += old_cost(shown, &l.typed[i]);
            }
            if is_vn(w) {
                t.vn_fix += 1
            } else {
                t.en_fix += 1
            }
            *t.bad
                .entry(format!("{}→{}", w.to_lowercase(), shown.to_lowercase()))
                .or_default() += 1;
        };

        // plain and shape: what comes out is what the person has to fix.
        for (m, shape) in [(0, false), (1, true)] {
            let tl = &mut t[m];
            tl.words += wc;
            tl.keys += nkeys;
            tl.half[half].0 += wc;
            for i in 0..l.words.len() {
                if !counts[i] {
                    continue;
                }
                let mut shown = plain[i].clone();
                if shape
                    && shown != l.typed[i]
                    && shown.chars().any(|c| {
                        "aeiouyAEIOUY".contains(c)
                            || decompose(c).is_some_and(|d| "aeiouyAEIOUY".contains(d.base))
                    })
                    && !syllable::parse(&shown).is_some_and(|(l, t)| syllable::is_word(&l, t))
                {
                    shown = l.typed[i].clone();
                }
                if !same(&l.words[i], &shown) {
                    charge(tl, i, &shown, false);
                }
            }
        }

        // phoga: type key by key; after each word break, look at every finished word.
        for (m, esc) in [(2, false), (3, true)] {
            let s = if esc { &mut ph } else { &mut ph0 };
            let tl = &mut t[m];
            tl.words += wc;
            tl.keys += nkeys;
            tl.half[half].0 += wc;
            let mut out = String::new();
            let mut charged = vec![false; l.words.len()];
            for (ki, &k) in l.keys.iter().enumerate() {
                feed(s, k, &mut out);
                let breaks = match k {
                    Key::Char(c) => !s.config().method.composes(c),
                    _ => true,
                };
                if !breaks {
                    continue;
                }
                // Is there a word right before this break that was just finished?
                let just = l.keys[..ki]
                    .last()
                    .is_some_and(|k| matches!(k, Key::Char(c) if c.is_alphabetic()));
                let mut r = runs(&out);
                if r.len() != l.words.len().min(r.len()) {
                    break;
                }
                let last = r.len().wrapping_sub(1);
                for i in 0..r.len() {
                    if charged[i] || !counts[i] || same(&l.words[i], &r[i]) {
                        continue;
                    }
                    if esc && i == last && just && !matches!(k, Key::Finish) {
                        let before = r[i].clone();
                        feed(s, Key::Undo, &mut out);
                        r = runs(&out);
                        if same(&l.words[i], &r[i]) {
                            charge(tl, i, &before, true);
                            charged[i] = true;
                            continue;
                        }
                        feed(s, Key::Undo, &mut out);
                        r = runs(&out);
                    }
                    charge(tl, i, &r[i].clone(), false);
                    charged[i] = true;
                }
            }
            feed(s, Key::Away, &mut out);
        }
    }

    println!("style={style} lines={} skipped={skipped}", n - skipped);
    println!(
        "{:<7} {:>7} {:>8} {:>8} {:>7} {:>7} {:>9} {:>8} {:>9} {:>9}",
        "ime", "words", "fixes", "/100w", "vn", "en", "extra", "%keys", "1st/100w", "2nd/100w"
    );
    for (name, tl) in names.iter().zip(&t) {
        let p = |a: usize, b: usize| 100.0 * a as f64 / b.max(1) as f64;
        println!(
            "{:<7} {:>7} {:>8} {:>8.2} {:>7} {:>7} {:>9} {:>7.2}% {:>9.2} {:>9.2}  (esc {})",
            name,
            tl.words,
            tl.fixes,
            p(tl.fixes, tl.words),
            tl.vn_fix,
            tl.en_fix,
            tl.extra,
            p(tl.extra, tl.keys),
            p(tl.half[0].1, tl.half[0].0),
            p(tl.half[1].1, tl.half[1].0),
            tl.esc
        );
    }
    let top: usize = std::env::var("TOP")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(15);
    for (name, tl) in names.iter().zip(&t) {
        let mut v: Vec<_> = tl.bad.iter().collect();
        v.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        let s: Vec<String> = v
            .iter()
            .take(top)
            .map(|(k, n)| format!("{k}×{n}"))
            .collect();
        println!("{name}: {}", s.join("  "));
    }
    let _ = Transform::literal;
}
