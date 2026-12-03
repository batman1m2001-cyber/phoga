//! On-disk configuration.

use anyhow::{Context, Result};
use phoga_engine::{Config as EngineConfig, Lang, Method, ToneStyle};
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

    /// The user's own word list for one language: words, typed as keystrokes, that are
    /// always that language. One per line; `#` starts a comment. phoga appends to them
    /// when Esc corrects a word, and they can be edited by hand.
    pub fn words_path(lang: Lang) -> PathBuf {
        let name = match lang {
            Lang::En => "english.txt",
            Lang::Vi => "vietnamese.txt",
        };
        Self::path().with_file_name(name)
    }

    /// Read both word lists. Missing files are empty lists.
    pub fn user_words() -> Vec<(String, Lang)> {
        let mut out = Vec::new();
        for lang in [Lang::En, Lang::Vi] {
            let Ok(text) = std::fs::read_to_string(Self::words_path(lang)) else {
                continue;
            };
            for line in text.lines() {
                let w = line.split('#').next().unwrap_or("").trim();
                if !w.is_empty() {
                    out.push((w.to_lowercase(), lang));
                }
            }
        }
        out
    }

    /// Record that `word` is `lang`: add it to that list and take it off the other.
    pub fn save_user_word(word: &str, lang: Lang) -> Result<()> {
        let other = match lang {
            Lang::En => Lang::Vi,
            Lang::Vi => Lang::En,
        };
        let other_path = Self::words_path(other);
        if let Ok(text) = std::fs::read_to_string(&other_path) {
            let kept: Vec<&str> = text
                .lines()
                .filter(|l| l.split('#').next().unwrap_or("").trim().to_lowercase() != word)
                .collect();
            if kept.len() != text.lines().count() {
                std::fs::write(&other_path, kept.join("\n") + "\n")
                    .with_context(|| format!("writing {}", other_path.display()))?;
            }
        }
        let path = Self::words_path(lang);
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        if text.lines().any(|l| l.trim().to_lowercase() == word) {
            return Ok(());
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .with_context(|| format!("opening {}", path.display()))?;
        use std::io::Write;
        writeln!(f, "{word}")?;
        Ok(())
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
