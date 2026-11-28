//! `phoga doctor`: check everything phoga needs before blaming phoga.

use anyhow::Result;
use phoga_engine::{chars, Config as EngineConfig, Engine};
use phoga_input::devices;
use std::time::Duration;

use crate::config::Config;

const OK: &str = "ok";
const BAD: &str = "FAIL";
const MEH: &str = "warn";

pub fn run(cfg: &Config) -> Result<()> {
    let mut problems = 0;

    println!("phoga {}\n", env!("CARGO_PKG_VERSION"));

    let session = std::env::var("XDG_SESSION_TYPE").unwrap_or_else(|_| "unknown".into());
    match session.as_str() {
        "x11" => row(OK, "session", "x11"),
        "wayland" => {
            row(
                MEH,
                "session",
                "wayland — phoga has no Wayland text backend yet",
            );
            problems += 1;
        }
        other => row(MEH, "session", &format!("{other} — expected x11")),
    }

    // uinput is how every keystroke gets back out. Without it phoga cannot type at all.
    match std::fs::OpenOptions::new().write(true).open("/dev/uinput") {
        Ok(_) => row(OK, "uinput", "/dev/uinput is writable"),
        Err(e) => {
            row(
                BAD,
                "uinput",
                &format!("/dev/uinput: {e} — run `phoga install` and log back in"),
            );
            problems += 1;
        }
    }

    let keyboards = devices::keyboards();
    if keyboards.is_empty() {
        row(
            BAD,
            "keyboards",
            "none found — is your user in the `input` group?",
        );
        problems += 1;
    } else {
        row(OK, "keyboards", &format!("{} found", keyboards.len()));
        for k in &keyboards {
            let ignored = cfg
                .ignore_devices
                .iter()
                .any(|p| k.name.contains(p.as_str()));
            println!(
                "            {} {}  {}",
                if ignored { "skip" } else { "  → " },
                k.path.display(),
                k.name
            );
        }
    }

    let pointers = devices::pointers().len();
    row(
        if pointers > 0 { OK } else { MEH },
        "pointers",
        &format!("{pointers} watched for clicks"),
    );

    // The X11 keycode pool is the one resource that is genuinely scarce.
    let needed = chars::all_non_ascii().len();
    match phoga_x11::Pool::connect(Duration::from_millis(cfg.remap_settle_ms)) {
        Ok(mut pool) => {
            let cap = pool.capacity();
            let pct = 100 * cap / needed;
            let level = if cap >= needed {
                OK
            } else if cap >= 12 {
                MEH
            } else {
                BAD
            };
            row(
                level,
                "keycode pool",
                &format!(
                    "{cap} free X11 keycodes for {needed} Vietnamese characters ({pct}% resident)"
                ),
            );
            if cap < needed {
                println!("            the rest are bound on demand, costing one X round trip");
                println!(
                    "            and {} ms the first time each is used",
                    cfg.remap_settle_ms
                );
            }
            if cap < 12 {
                problems += 1;
            }
            // doctor inspects, it does not configure: hand the keycodes back.
            if let Err(e) = pool.release() {
                row(
                    MEH,
                    "keycode pool",
                    &format!("could not release the pool: {e:#}"),
                );
            }
        }
        Err(e) => {
            row(BAD, "keycode pool", &format!("{e:#}"));
            problems += 1;
        }
    }

    // Catch a broken build or a bad config before it is anyone else's problem.
    match self_test(cfg.engine()) {
        Ok(()) => row(
            OK,
            "engine",
            &format!("{:?} / {:?}", cfg.method, cfg.tone_style),
        ),
        Err(e) => {
            row(BAD, "engine", &e);
            problems += 1;
        }
    }

    let path = Config::path();
    if path.exists() {
        row(OK, "config", &path.display().to_string());
    } else {
        row(
            MEH,
            "config",
            &format!("{} (absent, using defaults)", path.display()),
        );
    }

    // Anything already holding the keyboard will fight phoga for it.
    let rivals = ["ibus-daemon", "fcitx5", "fcitx"];
    let running: Vec<&str> = rivals
        .iter()
        .copied()
        .filter(|p| {
            std::process::Command::new("pgrep")
                .arg("-x")
                .arg(p)
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        })
        .collect();
    if running.is_empty() {
        row(OK, "other IMEs", "none running");
    } else {
        row(
            MEH,
            "other IMEs",
            &format!(
                "{} running — switch its engine to English",
                running.join(", ")
            ),
        );
    }

    println!();
    if problems == 0 {
        println!("No problems found.");
    } else {
        println!("{problems} problem(s) found.");
    }
    Ok(())
}

fn row(level: &str, label: &str, detail: &str) {
    println!("  [{level:^4}] {label:<14} {detail}");
}

/// Type a handful of words through the engine and check what comes out.
fn self_test(engine_cfg: EngineConfig) -> std::result::Result<(), String> {
    use phoga_engine::Method;
    let cases: &[(&str, &str)] = match engine_cfg.method {
        Method::Vni => &[("tie6ng1", "tiếng"), ("d9ai5", "đại")],
        _ => &[("tieengs", "tiếng"), ("quas", "quá"), ("nuowcs", "nước")],
    };
    for (keys, want) in cases {
        let mut e = Engine::new(engine_cfg);
        for c in keys.chars() {
            e.key(c);
        }
        if e.text() != *want {
            return Err(format!(
                "typing {keys:?} gave {:?}, expected {want:?}",
                e.text()
            ));
        }
    }
    Ok(())
}
