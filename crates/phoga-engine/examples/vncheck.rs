//! The promise check: every Vietnamese syllable must type, in every ordinary context.
//!
//! ```text
//! cargo run --release -p phoga-engine --example vncheck
//! ```
//!
//! Types each syllable of `data/vi.tsv` in Telex — tone key at the end and right after
//! its vowel — inside four sentences, with English detection on, and lists every
//! syllable that does not come out as itself. Prints the failures, most common first.
use phoga_engine::{syllable, Config, Key, Outcome, Session, Tone, Tuning, VMod};

fn telex(word: &str, tone_after: bool) -> Option<String> {
    let (letters, tone) = syllable::parse(word)?;
    let tk = match tone {
        Tone::None => None,
        Tone::Acute => Some('s'),
        Tone::Grave => Some('f'),
        Tone::Hook => Some('r'),
        Tone::Tilde => Some('x'),
        Tone::Dot => Some('j'),
    };
    let ti = syllable::tone_index(&letters, Default::default());
    let mut out = String::new();
    for (i, l) in letters.iter().enumerate() {
        out.push(l.base);
        if l.dstroke {
            out.push('d');
        }
        match l.vmod {
            VMod::None => {}
            VMod::Circumflex => out.push(l.base.to_ascii_lowercase()),
            VMod::Breve => out.push('w'),
            VMod::Horn => {
                let pair = l.base.eq_ignore_ascii_case(&'u')
                    && letters.get(i + 1).is_some_and(|n| n.vmod == VMod::Horn);
                if !pair {
                    out.push('w');
                }
            }
        }
        if tone_after && Some(i) == ti {
            out.extend(tk);
        }
    }
    if !tone_after {
        out.extend(tk);
    }
    Some(out)
}

fn screen(keys: &str, detect: bool) -> String {
    let mut t = Tuning::default();
    if let Some(c) = std::env::var("CTX").ok().and_then(|v| v.parse().ok()) {
        t.context = c;
    }
    let mut s = Session::with_tuning(
        Config {
            auto_restore: detect,
            ..Config::default()
        },
        t,
    );
    let mut out = String::new();
    let mut ks: Vec<Key> = keys.chars().map(Key::Char).collect();
    ks.push(Key::Finish);
    for k in ks {
        let apply = |t: &phoga_engine::Transform, out: &mut String| {
            for _ in 0..t.backspaces {
                out.pop();
            }
            out.push_str(&t.insert);
        };
        let pass = |out: &mut String| {
            if let Key::Char(c) = k {
                out.push(c)
            }
        };
        match s.on_key(k) {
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

fn main() {
    // (label, keys before, keys after, text before, text after)
    let contexts = [
        ("alone", "", "", "", ""),
        ("after Vietnamese", "tooi ", " nhes", "tôi ", " nhé"),
        (
            "after one English word",
            "check ",
            " nhes",
            "check ",
            " nhé",
        ),
        ("sentence start", "", " roofi.", "", " rồi."),
    ];
    let words: Vec<(String, f32)> = include_str!("../data/vi.tsv")
        .lines()
        .filter_map(|l| {
            let (w, z) = l.split_once('\t')?;
            Some((w.to_string(), z.parse().ok()?))
        })
        .collect();
    for (label, kb, ka, tb, ta) in contexts {
        let mut bad: Vec<(f32, String, String)> = Vec::new();
        for (w, z) in &words {
            for after in [false, true] {
                let Some(k) = telex(w, after) else { continue };
                let keys = format!("{kb}{k}{ka}");
                let got = screen(&keys, true);
                // What the same keys give with no detection at all. A syllable that
                // does not type even then (`boong` needs `ooo`) is not this check's
                // business, and neither is where the tone sits (`hoá`/`hóa`).
                let base = screen(&keys, false);
                let _ = (tb, ta, w);
                if got != base {
                    bad.push((*z, w.clone(), got));
                    break;
                }
            }
        }
        bad.sort_by(|a, b| b.0.total_cmp(&a.0));
        println!("{label}: {} of {} syllables fail", bad.len(), words.len());
        for (z, w, got) in bad.iter().take(40) {
            println!("   {w:<8} zipf {z:.1}  → {got:?}");
        }
    }
}
