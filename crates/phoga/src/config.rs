//! On-disk configuration.

use anyhow::{Context, Result};
use phoga_engine::{Config as EngineConfig, Method, ToneStyle};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// `telex`, `vni` or `both`.
    pub method: Method,
    /// `traditional` for `hòa` and `thủy`, `modern` for `hoà` and `thuỷ`.
    pub tone_style: ToneStyle,
    /// Refuse a diacritic that would make the word impossible in Vietnamese.
    pub spell_check: bool,
    /// When a word ends up as something that is not a Vietnamese syllable, put back what
    /// was typed: `windows` stays `windows`.
    pub auto_restore: bool,
    /// `Esc` undoes the composition of the word just typed, giving back the raw keys:
    /// `tét` becomes `test`. It also works straight after the space that ended the word.
    /// The key is only swallowed when there is something to undo.
    pub esc_restores: bool,
    /// Key combination that turns Vietnamese on and off, e.g. `ctrl+shift`,
    /// `super+space`. A combination of modifiers alone fires on release, and only if no
    /// other key was pressed while they were held.
    pub toggle: String,
    /// Start with Vietnamese on.
    pub enabled_at_start: bool,
    /// Milliseconds to wait after rebinding an X11 keycode before typing on it.
    ///
    /// Applications cache the keyboard mapping, so a character typed in the same instant
    /// as the rebind can be read against the stale cache. Raise this if rarely used
    /// characters sometimes come out as the wrong character; lower it to shave latency off
    /// the misses. Only misses pay it.
    pub remap_settle_ms: u64,
    /// Keyboards to leave alone, matched against the evdev device name. Useful for
    /// barcode scanners, macro pads and anything else that types on its own.
    pub ignore_devices: Vec<String>,
    /// Name for phoga's own virtual keyboard. Changed only by the test harness, so that
    /// a test daemon's output can be told apart from a running service's.
    pub virtual_name: String,
    /// Show the panel indicator. Off is useful for headless runs and for the test
    /// harness, which would otherwise put a second icon in the panel.
    pub tray: bool,
    /// If non-empty, grab *only* keyboards whose evdev name contains one of these.
    ///
    /// The inverse of `ignore_devices`, and the safer one to reach for when testing: a
    /// daemon restricted to a single device cannot take over the keyboard someone is
    /// actually using.
    pub only_devices: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            method: Method::Telex,
            tone_style: ToneStyle::Traditional,
            spell_check: false,
            auto_restore: false,
            esc_restores: true,
            toggle: "ctrl+shift".to_string(),
            enabled_at_start: true,
            remap_settle_ms: 10,
            ignore_devices: Vec::new(),
            only_devices: Vec::new(),
            virtual_name: phoga_input::devices::VIRTUAL_NAME.to_string(),
            tray: true,
        }
    }
}

impl Config {
    pub fn path() -> PathBuf {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("phoga").join("config.toml")
    }

    /// Load the config, falling back to defaults when the file is absent.
    ///
    /// A malformed file is an error rather than a silent fallback: a typo in the method
    /// name should be visible, not quietly ignored while phoga types the wrong thing.
    pub fn load() -> Result<Self> {
        let path = Self::path();
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    /// Write the current values out, creating the directory if needed.
    pub fn save(&self) -> Result<PathBuf> {
        let path = Self::path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let text = toml::to_string_pretty(self).context("serialising the config")?;
        std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))?;
        Ok(path)
    }

    pub fn engine(&self) -> EngineConfig {
        EngineConfig {
            method: self.method,
            tone_style: self.tone_style,
            spell_check: self.spell_check,
            auto_restore: self.auto_restore,
        }
    }
}
