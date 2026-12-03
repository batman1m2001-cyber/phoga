//! Print the edits the engine emits for a word: `cargo run -p phoga-engine --example trace -- windows`
use phoga_engine::{Config, Engine};

fn main() {
    for word in std::env::args().skip(1) {
        let mut e = Engine::new(Config {
            auto_restore: std::env::var("AR").is_ok(),
            ..Config::default()
        });
        let mut screen = String::new();
        let show = |label: String, bs: usize, ins: &str, screen: &mut String| {
            for _ in 0..bs {
                screen.pop();
            }
            screen.push_str(ins);
            println!("{label:>6}  -{bs} +{ins:<10} => {screen:?}");
        };
        for c in word.chars() {
            let t = e.key(c);
            show(format!("{c:?}"), t.backspaces, &t.insert, &mut screen);
        }
        match e.end_word().fix {
            Some(t) => show("end".into(), t.backspaces, &t.insert, &mut screen),
            None => println!("   end  (kept)"),
        }
    }
}
