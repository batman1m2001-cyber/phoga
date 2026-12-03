//! Measure: which words get mangled and survive auto-restore. Reads one word per line.
//! Prints `raw<TAB>composed<TAB>verdict` where verdict is kept|restored|same.
use phoga_engine::{Config, Engine};
use std::io::BufRead;

fn main() {
    let cfg = Config {
        auto_restore: true,
        ..Config::default()
    };
    for line in std::io::stdin().lock().lines() {
        let w = line.unwrap();
        let w = w.trim();
        if w.is_empty() || !w.chars().all(|c| c.is_ascii_alphabetic()) {
            continue;
        }
        let mut e = Engine::new(cfg);
        for c in w.chars() {
            e.key(c);
        }
        let shown = e.text().to_string();
        let end = e.end_word();
        let v = if shown == w {
            "same"
        } else if end.fix.is_some() {
            "restored"
        } else {
            "kept"
        };
        println!("{w}\t{shown}\t{v}");
    }
}
