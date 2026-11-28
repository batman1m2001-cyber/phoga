//! phở gà — a Vietnamese input method for Linux.
//!
//! See the crate-level docs of `phoga-input` for why this grabs the keyboard, and of
//! `phoga-x11` for how it types characters no key produces.

mod config;
mod daemon;
mod doctor;
mod hotkey;
mod install;
mod poolcheck;
mod selftest;
mod tray;

use anyhow::Result;
use clap::{Parser, Subcommand};
use config::Config;
use phoga_engine::{Method, ToneStyle};

#[derive(Parser)]
#[command(
    name = "phoga",
    version,
    about = "phở gà — type Vietnamese anywhere on Linux, with no preedit",
    long_about = None
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,

    /// Override the input method for this run.
    #[arg(long, global = true, value_parser = parse_method)]
    method: Option<Method>,

    /// Override the tone placement style for this run.
    #[arg(long, global = true, value_parser = parse_style)]
    tone_style: Option<ToneStyle>,

    /// Grab only keyboards whose evdev name contains this. Repeatable.
    #[arg(long = "only-device", global = true, value_name = "NAME")]
    only_device: Vec<String>,

    /// Do not show the panel indicator.
    #[arg(long, global = true)]
    no_tray: bool,

    /// Name for phoga's own virtual keyboard. For the test harness.
    #[arg(long, global = true, value_name = "NAME", hide = true)]
    virtual_name: Option<String>,
}

#[derive(Subcommand)]
enum Command {
    /// Grab the keyboards and start typing Vietnamese (the default).
    Run,
    /// Check that everything phoga needs is in place.
    Doctor,
    /// Write the udev rule and the systemd user service.
    Install,
    /// Type into a fake keyboard and check what arrives in a real window.
    Selftest,
    /// Count the keymap changes the keycode pool causes. Touches no input device.
    PoolCheck,
    /// Print how many keymap changes the desktop sees each second. Passive.
    KeymapWatch {
        #[arg(default_value_t = 30)]
        seconds: u64,
    },
    /// Print the effective configuration, or write it to disk.
    Config {
        /// Write the current values to the config file.
        #[arg(long)]
        write: bool,
    },
}

fn parse_method(s: &str) -> Result<Method, String> {
    match s.to_ascii_lowercase().as_str() {
        "telex" => Ok(Method::Telex),
        "vni" => Ok(Method::Vni),
        "both" => Ok(Method::Both),
        other => Err(format!(
            "unknown method {other:?}, expected telex, vni or both"
        )),
    }
}

fn parse_style(s: &str) -> Result<ToneStyle, String> {
    match s.to_ascii_lowercase().as_str() {
        "traditional" | "old" => Ok(ToneStyle::Traditional),
        "modern" | "new" => Ok(ToneStyle::Modern),
        other => Err(format!(
            "unknown tone style {other:?}, expected traditional or modern"
        )),
    }
}

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let cli = Cli::parse();
    let mut cfg = Config::load()?;
    if let Some(m) = cli.method {
        cfg.method = m;
    }
    if let Some(s) = cli.tone_style {
        cfg.tone_style = s;
    }
    if !cli.only_device.is_empty() {
        cfg.only_devices = cli.only_device.clone();
    }
    if cli.no_tray {
        cfg.tray = false;
    }
    if let Some(n) = cli.virtual_name.clone() {
        cfg.virtual_name = n;
    }

    match cli.command.unwrap_or(Command::Run) {
        Command::Run => daemon::Daemon::new(&cfg)?.run(),
        Command::Doctor => doctor::run(&cfg),
        Command::Install => install::run(),
        Command::Selftest => selftest::run(&cfg),
        Command::PoolCheck => poolcheck::run(),
        Command::KeymapWatch { seconds } => poolcheck::watch(seconds),
        Command::Config { write } => {
            if write {
                let path = cfg.save()?;
                println!("wrote {}", path.display());
            } else {
                print!("{}", toml::to_string_pretty(&cfg)?);
            }
            Ok(())
        }
    }
}
