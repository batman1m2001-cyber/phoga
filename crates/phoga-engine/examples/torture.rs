//! The demanding users: every nasty case we could think of, with English detection on.
//!
//! ```text
//! cargo run --release -p phoga-engine --example torture
//! ```
//!
//! Three parts. **Cases**: keystrokes and what a fussy person expects on screen, grouped
//! by who would type them. **Fuzz**: random keystrokes, Esc, Backspace, clicks, with
//! invariants that must hold whatever is typed — the session never deletes text it did
//! not write, never panics, emits only single code points. **Latency**: the slowest key.
use phoga_engine::{chars, Config, Key, Method, Outcome, Session, Transform};
use std::time::{Duration, Instant};

/// A key script. Plain characters are typed; `⌫` is Backspace, `⎋` is Esc, `⏎` is
/// Enter, `↯` is a click elsewhere.
fn keys(script: &str) -> Vec<Key> {
    script
        .chars()
        .map(|c| match c {
            '⌫' => Key::Backspace,
            '⎋' => Key::Undo,
            '⏎' => Key::Finish,
            '↯' => Key::Away,
            c => Key::Char(c),
        })
        .collect()
}

fn apply(t: &Transform, out: &mut String) -> Result<(), String> {
    for _ in 0..t.backspaces {
        if out.pop().is_none() {
            return Err(format!("deleted past the start: {t:?}"));
        }
    }
    out.push_str(&t.insert);
    Ok(())
}

/// Type into a field that already holds `pre`. Fails if the session ever deletes into
/// `pre`, which is text it never wrote.
fn run(s: &mut Session, pre: &str, script: &[Key]) -> Result<String, String> {
    let mut out = pre.to_string();
    // How much of the text phoga did not write is still there. The user's own Backspace
    // may eat into it; phoga's edits never may.
    let mut floor = pre.chars().count();
    for &k in script {
        let pass = |out: &mut String, floor: &mut usize| match k {
            Key::Char(c) => out.push(c),
            Key::Backspace => {
                out.pop();
                *floor = (*floor).min(out.chars().count());
            }
            Key::Finish => out.push('\n'),
            _ => {}
        };
        match s.on_key(k) {
            Outcome::Pass => pass(&mut out, &mut floor),
            Outcome::Replace(t) => apply(&t, &mut out)?,
            Outcome::Before(t) => {
                apply(&t, &mut out)?;
                pass(&mut out, &mut floor);
            }
        }
        if out.chars().count() < floor
            || !out.starts_with(&pre.chars().take(floor).collect::<String>())
        {
            return Err(format!("ate text it did not write: {out:?}"));
        }
        let pre = &pre.chars().take(floor).collect::<String>();
        if let Some(bad) = out[pre.len()..].chars().find(|c| {
            !c.is_ascii() && !chars::all_non_ascii().contains(c) && !"⌫⎋⏎↯“”–—…".contains(*c)
        }) {
            return Err(format!(
                "emitted {bad:?}, not a precomposed Vietnamese letter"
            ));
        }
    }
    let keep: String = pre.chars().take(floor).collect();
    Ok(out[keep.len()..].to_string())
}

fn session(method: Method) -> Session {
    Session::new(Config {
        method,
        auto_restore: true,
        ..Config::default()
    })
}

fn main() {
    // `torture -- 'script' ...` types each script with detection on and prints the result.
    let scripts: Vec<String> = std::env::args().skip(1).collect();
    if !scripts.is_empty() {
        for sc in scripts {
            let mut s = session(Method::Telex);
            println!("{sc:<24} => {:?}", run(&mut s, "", &keys(&sc)));
        }
        return;
    }
    let failures = run_all(200_000);
    std::process::exit(if failures == 0 { 0 } else { 1 });
}

/// Run everything; returns the number of failures. `tests/torture.rs` runs it too.
pub fn run_all(runs: usize) -> usize {
    // (persona, keystrokes, expected). Enter at the end is added by the runner.
    #[rustfmt::skip]
    let cases: &[(&str, &str, &str)] = &[
        // --- typing styles ---
        ("styles", "tieengs", "tiếng"),
        ("styles", "tieesng", "tiếng"),
        ("styles", "tiengse", "tiếng"),
        ("styles", "Tieengs Vieejt", "Tiếng Việt"),
        ("styles", "TIEENGS VIEEJT", "TIẾNG VIỆT"),
        ("styles", "nguwowif", "người"),
        ("styles", "nguowif", "người"),
        ("styles", "dangd", "đang"),
        ("styles", "ddang", "đang"),
        ("styles", "tieengsz", "tiêng"),
        ("styles", "tieengsf", "tiềng"),
        ("styles", "hoaf thuyr quaf gif giaf", "hòa thủy quà gì già"),
        ("styles", "w uw ww", "ư ư w"),
        ("styles", "DDawsk Lawsk", "Đắk Lắk"),
        ("styles", "thuowr", "thuở"),
        ("styles", "ruowuj", "rượu"),
        ("styles", "khuyur tay", "khuỷu tay"),
        ("styles", "nghieengx", "nghiễng"),
        ("styles", "gioosng", "giống"),
        ("styles", "quoocs", "quốc"),
        // --- punctuation glued to words ---
        ("punct", "tieengs,", "tiếng,"),
        ("punct", "(tieengs)", "(tiếng)"),
        ("punct", "\"nuwowcs\"", "\"nước\""),
        ("punct", "ddi!", "đi!"),
        ("punct", "sao?", "sao?"),
        ("punct", "2tr 100k 5h30", "2tr 100k 5h30"),
        ("punct", "ngayf 12/3", "ngày 12/3"),
        ("punct", "tieengs...", "tiếng..."),
        // --- the developer ---
        ("dev", "https://github.com/foo/bar", "https://github.com/foo/bar"),
        ("dev", "www.google.com", "www.google.com"),
        ("dev", "thanglq@gmail.com", "thanglq@gmail.com"),
        ("dev", "/usr/bin/phoga", "/usr/bin/phoga"),
        ("dev", "cd ~/Work && ls -la", "cd ~/Work && ls -la"),
        ("dev", "cargo test --release", "cargo test --release"),
        ("dev", "git commit -m \"fix bug\"", "git commit -m \"fix bug\""),
        ("dev", "npm install express", "npm install express"),
        ("dev", "docker ps -a", "docker ps -a"),
        ("dev", "foo_bar = self.session", "foo_bar = self.session"),
        ("dev", "fn main() { let mut x = 1; }", "fn main() { let mut x = 1; }"),
        ("dev", "import numpy as np", "import numpy as np"),
        ("dev", "for i in range(10):", "for i in range(10):"),
        ("dev", "if x is None: return", "if x is None: return"),
        ("dev", "SELECT * FROM users WHERE id = 1", "SELECT * FROM users WHERE id = 1"),
        ("dev", "API JSON HTTP SQL AWS GPU", "API JSON HTTP SQL AWS GPU"),
        ("dev", "the request was successful", "the request was successful"),
        ("dev", "This is a test", "This is a test"),
        ("dev", "See the docs for more", "See the docs for more"),
        // --- mixed Vietnamese with English terms ---
        ("mixed", "anh check mail chuwa", "anh check mail chưa"),
        ("mixed", "toois nay deploy nhes", "tối nay deploy nhé"),
        ("mixed", "file config owr ddaau", "file config ở đâu"),
        ("mixed", "suwar laij cais bug nayf", "sửa lại cái bug này"),
        ("mixed", "review PR giusp anh", "review PR giúp anh"),
        ("mixed", "merge vaof main rooif", "merge vào main rồi"),
        ("mixed", "update version mowsi", "update version mới"),
        ("mixed", "data bij looxi", "data bị lỗi"),
        ("mixed", "test case fail rooif", "test case fail rồi"),
        ("mixed", "chayj test laij ddi", "chạy test lại đi"),
        ("mixed", "push code leen git", "push code lên git"),
        ("mixed", "model nayf accuracy cao", "model này accuracy cao"),
        ("mixed", "meeting lucs 3h", "meeting lúc 3h"),
        ("mixed", "gui link Google Drive", "gui link Google Drive"),
        ("mixed", "mua tren Shopee", "mua tren Shopee"),
        ("mixed", "chuyeenr qua Momo hoawjc VNPay", "chuyển qua Momo hoặc VNPay"),
        ("mixed", "nhawns Zalo nhes", "nhắn Zalo nhé"),
        ("mixed", "set up server mowsi", "set up server mới"),
        ("mixed", "cais nayf OK as", "cái này OK á"),
        // --- Vietnamese that must never turn English ---
        ("vi", "boos this", "bố thí"),
        ("vi", "this sinh ddi thi", "thí sinh đi thi"),
        ("vi", "this nghieemj", "thí nghiệm"),
        ("vi", "beenf canhj", "bền cạnh"),
        ("vi", "been canhj", "bên cạnh"),
        ("vi", "taats car", "tất cả"),
        ("vi", "thees as", "thế á"),
        ("vi", "ddoong nam as", "đông nam á"),
        ("vi", "its thooi", "ít thôi"),
        ("vi", "last nuwax", "lát nữa"),
        ("vi", "rust tieenf", "rút tiền"),
        ("vi", "ddi veef", "đi về"),
        ("vi", "queen maast", "quên mất"),
        ("vi", "anh owr been nayf", "anh ở bên này"),
        ("vi", "Thees nayf", "Thế này"),
        ("vi", "Been kia", "Bên kia"),
        ("vi", "cos theer", "có thể"),
        ("vi", "oocs seen", "ốc sên"),
        ("vi", "hangj bets", "hạng bét"),
        // --- teencode and abbreviations ---
        ("teen", "ko ddc ddaau", "ko đc đâu"),
        ("teen", "j z", "j z"),
        ("teen", "zaayj", "zậy"),
        ("teen", "dzoo", "dzô"),
        ("teen", "ntn trc vs", "ntn trc vs"),
        ("teen", "oke ok", "oke ok"),
        // --- names ---
        ("names", "Nguyeenx Vawn A", "Nguyễn Văn A"),
        ("names", "Haf Nooij, DDaf Nawngx", "Hà Nội, Đà Nẵng"),
        ("names", "TP.HCM", "TP.HCM"),
        // --- interjections and chat ---
        ("chat", "uwf owf uwfm", "ừ ờ ừm"),
        ("chat", "har huwr aj af", "hả hử ạ à"),
        ("chat", "owi ee ura ows oos", "ơi ê ủa ớ ố"),
        ("chat", "hihi haha hehe kkk =)) :D", "hihi haha hehe kkk =)) :D"),
        ("chat", "as af, vaayj as", "á à, vậy á"),
        // --- loanwords and everyday English the Vietnamese way ---
        ("loan", "xe buyts, caf phee, oo too", "xe buýt, cà phê, ô tô"),
        ("loan", "online video selfie app internet", "online video selfie app internet"),
        ("loan", "sorry, thanks, bye, hello, please", "sorry, thanks, bye, hello, please"),
        ("loan", "add friend, boss, free ship, COD", "add friend, boss, free ship, COD"),
        ("loan", "order inbox like share comment follow", "order inbox like share comment follow"),
        ("loan", "feedback team leader deadline sale", "feedback team leader deadline sale"),
        ("loan", "seeps bawst deadline gaaps", "sếp bắt deadline gấp"),
        ("loan", "check-in story tag post", "check-in story tag post"),
        ("loan", "lol wtf omg btw fyi", "lol wtf omg btw fyi"),
        // --- whole English sentences ---
        ("english", "I will send you the report tomorrow morning", "I will send you the report tomorrow morning"),
        ("english", "Please review and let me know", "Please review and let me know"),
        ("english", "We need to fix this", "We need to fix this"),
        ("english", "The meeting is at 3pm", "The meeting is at 3pm"),
        ("english", "don't it's I'm we're they're", "don't it's I'm we're they're"),
        ("english", "THIS IS A TEST", "THIS IS A TEST"),
        // --- glued to digits ---
        ("digits", "v2 gpt4 h264 mp3 3D covid19 5G", "v2 gpt4 h264 mp3 3D covid19 5G"),
        // --- officialese ---
        ("admin", "DD/c, k/h, v/v, Q.1, P.5", "Đ/c, k/h, v/v, Q.1, P.5"),
        ("admin", "anh/chij, vaf/hoawjc, cos/khoong", "anh/chị, và/hoặc, có/không"),
        // --- editing ---
        ("edit", "tieengs⌫⌫g", "tiếg"),
        ("edit", "tieengs ⌫anh", "tiếnganh"),
        ("edit", "tieengs⎋", "tieengs"),
        ("edit", "tieengs ⎋", "tieengs "),
        ("edit", "test ⎋", "tét "),
        ("edit", "test ⎋⎋", "test "),
        ("edit", "windows⎋", "wíndow"),
        ("edit", "tieengs, ⎋", "tieengs, "),
        ("edit", "abc↯tieengs", "abctiếng"),
        // --- Esc teaches, and the lesson sticks within the session ---
        ("learn", "test ⎋test test", "tét tét tét"),
        ("learn", "ddocj docs ⎋ddocj docs", "đọc docs đọc docs"),
        ("learn", "tieengs ⎋tieengs", "tieengs tieengs"),
        ("learn", "test ⎋⎋test", "test test"),
        ("learn", "tieengs ⎋⎋⎋⎋⎋", "tieengs "),
        // --- round 4: Esc rescues any word, even one locked as foreign ---
        ("rescue", "cammr ⎋", "cảmm "),
        ("rescue", "zaloo ⎋ok zaloo", "zalô ok zalô"),
        ("rescue", "khoanayr ⎋", "khoảnay "),
        ("rescue", "#vieejcLaam ⎋", "#việcLâm "),
        ("rescue", "#rust ⎋#rust", "#rút #rút"),
        // --- Unikey habits: a key twice for the letter, yet English with double letters ---
        ("unikey", "tesst thiss ass", "test this ass"),
        ("unikey", "Unikey: tesst, thiss.", "Unikey: test, this."),
        ("unikey", "sorry boss, session tomorrow", "sorry boss, session tomorrow"),
        ("unikey", "coffee feel goood www", "coffee feel good www"),
        ("unikey", "wwindows passsword", "windows password"),
        ("unikey", "ww www xooong baooo", "w www xoong baooo"),
        // --- Backspace into the last word to fix its marks ---
        ("reedit", "tieengs ⌫f", "tiềng"),
        ("reedit", "tooi ⌫w", "tơi"),
        ("reedit", "tieengs.⌫f", "tiềng"),
        ("reedit", "tieengs ⌫anh", "tiếnganh"),
        ("reedit", "tieengs  ⌫f", "tiếng f"),
        ("reedit", "windows ⌫ ⌫s", "windowss"),
        ("reedit", "xin chaof ⌫⌫", "xin chà"),
        // --- hard syllables, units, dates, tags, acronyms, chat ---
        ("hard", "khuyru khuyur nguyts gifn giuwx quyeenr khuya", "khuỷu khuỷu nguýt gìn giữ quyển khuya"),
        ("hard", "thuowr huowu khuyeens nguyeenx hoafng thuyr quys", "thuở hươu khuyến nguyễn hoàng thủy quý"),
        ("hard", "dduwowngf ddwowngf nguwowfi ngwowif nguoiwf", "đường đường người người người"),
        ("hard", "VIEETJ NAM, TIEENGS VIEETJ", "VIỆT NAM, TIẾNG VIỆT"),
        ("units", "100.000dd 100.000ddoongf 10kg 20% 2tyr 5tr", "100.000đ 100.000đồng 10kg 20% 2tỷ 5tr"),
        ("units", "15/08/2024 lucs 9h30, 9h sangs", "15/08/2024 lúc 9h30, 9h sáng"),
        ("tags", "#devops #test #hoangf @hoangf test@gmail.com", "#devops #test #hoàng @hoàng test@gmail.com"),
        ("tags", "UBND HDDQT DDHQG THPT TP.HCM", "UBND HĐQT ĐHQG THPT TP.HCM"),
        ("chat", ":)) =)) <3 xD haha hihi huhu kkkk ahihi", ":)) =)) <3 xD haha hihi huhu kkkk ahihi"),
        ("chat", "ok oke okee uk ukm uhm hmm dc ko trc vs ntn", "ok oke okee uk ukm uhm hmm dc ko trc vs ntn"),
        ("chat", "aaf uwf owf owfm uwfm ee em owi oiw", "ầ ừ ờ ờm ừm ê em ơi ơi"),
    ];

    let mut failed = 0;
    let mut last_persona = "";
    for (persona, script, want) in cases {
        if *persona != last_persona {
            println!("— {persona}");
            last_persona = persona;
        }
        let mut s = session(Method::Telex);
        let mut script_keys = keys(script);
        script_keys.push(Key::Finish);
        let want = format!("{want}\n");
        match run(&mut s, "«", &script_keys).map(|g| g.trim_start_matches('«').to_string()) {
            Ok(got) if got == want => {}
            Ok(got) => {
                failed += 1;
                println!("  FAIL {script:?}\n       want {want:?}\n       got  {got:?}");
            }
            Err(e) => {
                failed += 1;
                println!("  BROKEN {script:?}: {e}");
            }
        }
    }
    println!("cases: {failed} of {} failed", cases.len());

    // --- VNI: digits carry the marks, so English is mostly safe; digits after words
    // must not be eaten ---
    #[rustfmt::skip]
    let vni: &[(&str, &str)] = &[
        ("tie6ng1 Vie65t", "tiếng Việt"),
        ("ngu7o72i d9i", "người đi"),
        ("windows server", "windows server"),
        ("file1.txt level2 v2", "file1.txt level2 v2"),
        ("this is a test", "this is a test"),
        ("ca1i na2y 100k", "cái này 100k"),
    ];
    let mut vfailed = 0;
    for (script, want) in vni {
        let mut s = session(Method::Vni);
        let mut k = keys(script);
        k.push(Key::Finish);
        let want = format!("{want}\n");
        match run(&mut s, "", &k) {
            Ok(got) if got == want => {}
            other => {
                vfailed += 1;
                println!("  VNI FAIL {script:?}: want {want:?}, got {other:?}");
            }
        }
    }
    println!("vni: {vfailed} of {} failed", vni.len());

    // --- fuzz: invariants under random abuse, for every method ---
    let alphabet: Vec<Key> =
        keys("aaaeeeiiiooouuuywdsfrxjzqgnhtcmlkbpv AEOUDWS,.?!01236789⌫⌫⌫⎋⎋⏎↯");
    let mut rng: u64 = 0x9e3779b97f4a7c15;
    let mut next = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    let mut fuzz_fail = 0;
    let mut worst = Duration::ZERO;
    for i in 0..runs {
        let method = [Method::Telex, Method::Vni, Method::Both][i % 3];
        let len = 1 + (next() % 40) as usize;
        let script: Vec<Key> = (0..len)
            .map(|_| alphabet[(next() % alphabet.len() as u64) as usize])
            .collect();
        let mut s = session(method);
        let t = Instant::now();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run(&mut s, "«PRE»", &script)
        }));
        worst = worst.max(t.elapsed() / len as u32);
        let bad = match r {
            Ok(Ok(_)) => None,
            Ok(Err(e)) => Some(e),
            Err(_) => Some("panicked".to_string()),
        };
        if let Some(e) = bad {
            fuzz_fail += 1;
            if fuzz_fail <= 8 {
                let shown: String = script
                    .iter()
                    .map(|k| match k {
                        Key::Char(c) => *c,
                        Key::Backspace => '⌫',
                        Key::Undo => '⎋',
                        Key::Finish => '⏎',
                        Key::Away => '↯',
                    })
                    .collect();
                println!("  FUZZ {method:?} {shown:?}: {e}");
            }
        }
    }
    println!("fuzz: {fuzz_fail} of {runs} broke an invariant");

    // --- latency: the slowest single key, on long and hostile input ---
    let mut slowest = Duration::ZERO;
    for script in [
        "a".repeat(500),
        "supercalifragilisticexpialidocious ".repeat(20),
        "kvtransferparamssamplingparamsserveparams".repeat(5),
        "tieengs ".repeat(200),
    ] {
        let mut s = session(Method::Telex);
        for k in keys(&script) {
            let t = Instant::now();
            s.on_key(k);
            slowest = slowest.max(t.elapsed());
        }
    }
    println!("latency: slowest key {slowest:?} (fuzz worst average per key {worst:?})");
    failed + vfailed + fuzz_fail
}
