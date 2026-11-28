//! `phoga install`: write the system bits phoga needs to start on login.

use anyhow::{Context, Result};
use std::path::PathBuf;

const UDEV_RULE: &str = r#"# phoga needs to write to /dev/uinput to type, and to read /dev/input/event* to see
# what was typed. Both are granted to the `input` group here rather than to a user, so
# the daemon never needs root.
KERNEL=="uinput", GROUP="input", MODE="0660", OPTIONS+="static_node=uinput"
SUBSYSTEM=="input", GROUP="input", MODE="0640"
"#;

const SERVICE: &str = r#"[Unit]
Description=phoga Vietnamese input method
Documentation=https://github.com/batman1m2001-cyber/phoga
# The keycode pool lives in the X server, so there is nothing to do before it exists.
After=graphical-session.target
PartOf=graphical-session.target

[Service]
Type=simple
ExecStart=%h/.cargo/bin/phoga run
Restart=on-failure
RestartSec=2
# A stuck daemon holds an exclusive grab on every keyboard, so fail fast and let systemd
# restart it rather than sitting there eating keystrokes.
TimeoutStopSec=5

[Install]
WantedBy=graphical-session.target
"#;

pub fn run() -> Result<()> {
    let staging = PathBuf::from("/tmp/phoga-install");
    std::fs::create_dir_all(&staging).with_context(|| format!("creating {}", staging.display()))?;

    let rule = staging.join("99-phoga.rules");
    std::fs::write(&rule, UDEV_RULE).with_context(|| format!("writing {}", rule.display()))?;

    let unit_dir = dirs_config().join("systemd/user");
    std::fs::create_dir_all(&unit_dir)
        .with_context(|| format!("creating {}", unit_dir.display()))?;
    let unit = unit_dir.join("phoga.service");
    std::fs::write(&unit, SERVICE).with_context(|| format!("writing {}", unit.display()))?;

    let user = std::env::var("USER").unwrap_or_else(|_| "$USER".into());
    println!("Wrote the user service to {}", unit.display());
    println!("Staged the udev rule at  {}\n", rule.display());
    println!("Two steps need root, so run them yourself and read them first:\n");
    println!(
        "  sudo install -m 0644 {} /etc/udev/rules.d/99-phoga.rules",
        rule.display()
    );
    println!("  sudo modprobe uinput && echo uinput | sudo tee /etc/modules-load.d/uinput.conf");
    println!("  sudo udevadm control --reload-rules && sudo udevadm trigger");
    println!("  sudo usermod -aG input {user}        # only if `phoga doctor` says you need it");
    println!("\nThen log out and back in (group changes need a new session) and:\n");
    println!("  phoga doctor");
    println!("  systemctl --user enable --now phoga.service");
    Ok(())
}

fn dirs_config() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
}
