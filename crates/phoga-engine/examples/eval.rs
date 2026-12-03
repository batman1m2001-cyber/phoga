//! Typing-accuracy harness: types real text through a [`Session`] the way a person would
//! and reports which words come out different from what was meant.
//!
//! ```text
//! cargo run --release -p phoga-engine --example eval -- <mode> <style> [top] < lines.txt
//! ```
//!
//! Every line is ground truth. Words with Vietnamese letters are typed in Telex; plain
//! ASCII words are typed exactly as written (the person meant them literally). The output
//! must equal the input, word for word.
//!
//! - `mode`: `off` (no English detection) or `restore` (auto_restore).
//! - `style`: where the tone key goes — `end` (after the whole word, `tieengs`), `after`
//!   (right after its vowel, `tieesng`), or `mix` (alternating by word).
use phoga_engine::{chars, Config, Engine, Key, Outcome, Session, Tone, Transform, Tuning, VMod};
use std::collections::HashMap;
use std::io::BufRead;

#[derive(Clone, Copy)]
pub struct Dec {
    pub base: char,
    pub vmod: VMod,
    pub tone: Tone,
    pub dstroke: bool,
}

pub fn decompose(c: char) -> Option<Dec> {
    if c == 'đ' || c == 'Đ' {
        let base = if c == 'Đ' { 'D' } else { 'd' };
        return Some(Dec {
            base,
            vmod: VMod::None,
            tone: Tone::None,
            dstroke: true,
        });
    }
    if c.is_ascii_alphabetic() {
        return Some(Dec {
            base: c,
            vmod: VMod::None,
            tone: Tone::None,
            dstroke: false,
        });
    }
    const TONES: [Tone; 6] = [
        Tone::None,
        Tone::Acute,
        Tone::Grave,
        Tone::Hook,
        Tone::Tilde,
        Tone::Dot,
    ];
    for base in ['a', 'e', 'i', 'o', 'u', 'y', 'A', 'E', 'I', 'O', 'U', 'Y'] {
        for vmod in [VMod::None, VMod::Breve, VMod::Circumflex, VMod::Horn] {
            for tone in TONES {
                if chars::vowel(base, vmod, tone) == Some(c) {
                    return Some(Dec {
                        base,
                        vmod,
                        tone,
                        dstroke: false,
                    });
                }
            }
        }
    }
    None
}

fn tone_key(t: Tone) -> Option<char> {
    match t {
        Tone::None => None,
        Tone::Acute => Some('s'),
        Tone::Grave => Some('f'),
        Tone::Hook => Some('r'),
        Tone::Tilde => Some('x'),
        Tone::Dot => Some('j'),
    }
}

/// Telex keystrokes for one word. `None` if the word has a letter Telex cannot type.
pub fn telex(word: &str, tone_after_vowel: bool) -> Option<String> {
    let decs: Vec<Dec> = word.chars().map(decompose).collect::<Option<_>>()?;
    let caps = word.chars().filter(|c| c.is_alphabetic()).count() > 1
        && word.chars().all(|c| !c.is_lowercase());
    let k = |c: char| {
        if caps {
            c.to_ascii_uppercase()
        } else {
            c.to_ascii_lowercase()
        }
    };
    let tone = decs
        .iter()
        .map(|d| d.tone)
        .find(|&t| t != Tone::None)
        .unwrap_or(Tone::None);
    let mut out = String::new();
    for (i, d) in decs.iter().enumerate() {
        out.push(d.base);
        if d.dstroke {
            out.push(k('d'));
        }
        match d.vmod {
            VMod::None => {}
            VMod::Circumflex => out.push(k(d.base)),
            VMod::Breve => out.push(k('w')),
            VMod::Horn => {
                // `ươ` is typed `uow`: one `w` after the pair marks both.
                let pair_next = d.base.eq_ignore_ascii_case(&'u')
                    && decs
                        .get(i + 1)
                        .is_some_and(|n| n.base.eq_ignore_ascii_case(&'o') && n.vmod == VMod::Horn);
                if !pair_next {
                    out.push(k('w'));
                }
            }
        }
        if tone_after_vowel && d.tone != Tone::None {
            out.push(k(tone_key(d.tone)?));
        }
    }
    if !tone_after_vowel {
        if let Some(t) = tone_key(tone) {
            out.push(k(t));
        }
    }
    Some(out)
}

/// Tuning from the environment: `BIAS`, `CTX`, `FLOOR`, `AMB`, `ENMIN`.
fn tuning() -> Tuning {
    let d = Tuning::default();
    let f = |k: &str, v: f32| {
        std::env::var(k)
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(v)
    };
    Tuning {
        bias: f("BIAS", d.bias),
        context: f("CTX", d.context),
        vi_floor: f("FLOOR", d.vi_floor),
        ambiguous: f("AMB", d.ambiguous),
        en_min: f("ENMIN", d.en_min),
        common: f("COMMON", d.common),
        rare: f("RARE", d.rare),
    }
}

pub fn is_vn(word: &str) -> bool {
    word.chars()
        .any(|c| !c.is_ascii() && decompose(c).is_some())
}

pub fn apply(t: &Transform, out: &mut String) {
    for _ in 0..t.backspaces {
        out.pop();
    }
    out.push_str(&t.insert);
}

/// Type a line; returns what the text field shows, or None if it has untypeable letters.
fn type_line(cfg: Config, line: &str, style: &str) -> Option<String> {
    let mut s = Session::with_tuning(cfg, tuning());
    let mut keys: Vec<Key> = Vec::new();
    let mut word = String::new();
    let mut nword = 0usize;
    let flush = |word: &mut String, keys: &mut Vec<Key>, nword: &mut usize| -> Option<()> {
        if word.is_empty() {
            return Some(());
        }
        let after = match style {
            "after" => true,
            "mix" => *nword % 2 == 1,
            _ => false,
        };
        *nword += 1;
        let typed = if is_vn(word) {
            telex(word, after)?
        } else {
            word.clone()
        };
        keys.extend(typed.chars().map(Key::Char));
        word.clear();
        Some(())
    };
    for c in line.chars() {
        if c.is_alphabetic() {
            decompose(c)?;
            word.push(c);
        } else {
            flush(&mut word, &mut keys, &mut nword)?;
            keys.push(Key::Char(c));
        }
    }
    flush(&mut word, &mut keys, &mut nword)?;
    keys.push(Key::Finish);

    let mut out = String::new();
    for key in keys {
        let pass = |out: &mut String| {
            if let Key::Char(c) = key {
                out.push(c)
            }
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
    Some(out)
}

/// Would the engine with no detection change this ASCII word?
fn at_risk(word: &str) -> bool {
    let mut e = Engine::new(Config::default());
    for c in word.chars() {
        e.key(c);
    }
    e.text() != word
}

pub fn letters(w: &str) -> String {
    w.chars().filter(|c| c.is_alphabetic()).collect()
}

/// Same word up to where the tone sits (`hoá` = `hóa`): letters without tones, plus the tones.
pub fn same(a: &str, b: &str) -> bool {
    let key = |w: &str| {
        let d: Vec<Dec> = w.chars().filter_map(decompose).collect();
        let bare: String = d
            .iter()
            .map(|d| chars::vowel(d.base, d.vmod, Tone::None).map_or(d.base, |c| c))
            .collect();
        let mut tones: Vec<u8> = d.iter().map(|d| d.tone as u8).filter(|&t| t != 0).collect();
        tones.sort();
        let strokes = d.iter().filter(|d| d.dstroke).count();
        (bare, tones, strokes)
    };
    a == b || (a.chars().count() == b.chars().count() && key(a) == key(b))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map(String::as_str).unwrap_or("restore");
    let style = args.get(1).map(String::as_str).unwrap_or("end");
    let top: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(25);
    let off = Config::default();
    let cfg = match mode {
        "off" => Config::default(),
        _ => Config {
            auto_restore: true,
            ..Config::default()
        },
    };

    let (mut lines, mut exact, mut skipped) = (0usize, 0usize, 0usize);
    let (mut vn_n, mut vn_err, mut en_n, mut en_err, mut risk_n, mut risk_err) = (0, 0, 0, 0, 0, 0);
    let mut vn_bad: HashMap<(String, String), usize> = HashMap::new();
    let mut en_bad: HashMap<(String, String), usize> = HashMap::new();
    let mut risk_cache: HashMap<String, bool> = HashMap::new();

    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let Some(base) = type_line(off, &line, style) else {
            skipped += 1;
            continue;
        };
        let Some(out) = type_line(cfg, &line, style) else {
            skipped += 1;
            continue;
        };
        lines += 1;
        if out == line {
            exact += 1;
        }
        let a: Vec<&str> = line.split_whitespace().collect();
        let b: Vec<&str> = out.split_whitespace().collect();
        let c: Vec<&str> = base.split_whitespace().collect();
        if a.len() != b.len() || a.len() != c.len() {
            continue;
        }
        for ((t, o), z) in a.iter().zip(&b).zip(&c) {
            let (t, o, z) = (letters(t), letters(o), letters(z));
            if t.is_empty() {
                continue;
            }
            let ok = same(&t, &o);
            if is_vn(&t) {
                // Only words the engine can type at all count: a VN word is broken by
                // detection when it comes out right without it and wrong with it.
                if !same(&t, &z) {
                    continue;
                }
                vn_n += 1;
                if !ok {
                    vn_err += 1;
                    if std::env::var("SHOW").is_ok_and(|w| w == t.to_lowercase()) {
                        eprintln!("  IN : {line}\n  OUT: {out}");
                    }
                    *vn_bad
                        .entry((t.to_lowercase(), o.to_lowercase()))
                        .or_default() += 1;
                }
            } else {
                en_n += 1;
                let r = *risk_cache.entry(t.clone()).or_insert_with(|| at_risk(&t));
                if r {
                    risk_n += 1;
                }
                if !ok {
                    en_err += 1;
                    if r {
                        risk_err += 1;
                    }
                    if std::env::var("SHOWEN").is_ok_and(|w| w == t.to_lowercase()) {
                        eprintln!("  IN : {line}\n  OUT: {out}");
                    }
                    *en_bad
                        .entry((t.to_lowercase(), o.to_lowercase()))
                        .or_default() += 1;
                }
            }
        }
    }
    let pct = |a: usize, b: usize| 100.0 * a as f64 / b.max(1) as f64;
    println!(
        "mode={mode} style={style} lines={lines} skipped={skipped} exact={:.2}%",
        pct(exact, lines)
    );
    println!(
        "VN regress {vn_n:>8}  wrong {vn_err:>6} ({:.3}%)",
        pct(vn_err, vn_n)
    );
    println!(
        "ASCII words{en_n:>8}  wrong {en_err:>6} ({:.3}%)",
        pct(en_err, en_n)
    );
    println!(
        "  at-risk  {risk_n:>8}  wrong {risk_err:>6} ({:.2}%)",
        pct(risk_err, risk_n)
    );
    for (name, m) in [("VN broken", &vn_bad), ("ASCII broken", &en_bad)] {
        let mut v: Vec<_> = m.iter().collect();
        v.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        let s: Vec<String> = v
            .iter()
            .take(top)
            .map(|((t, o), n)| format!("{t}→{o}×{n}"))
            .collect();
        println!("{name}: {}", s.join("  "));
    }
}
