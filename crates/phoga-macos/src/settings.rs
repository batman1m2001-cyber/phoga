//! The settings file: `~/.config/phoga/config.toml`, the same place and the same keys as
//! the Linux daemon, so one person's habits carry over between machines.
//!
//! Only flat `key = value` lines are understood, which is all the file ever holds. That
//! is not worth a TOML parser in a program whose whole point is to stay small.

use phoga_engine::{Config, Method, ToneStyle};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub method: Method,
    pub tone_style: ToneStyle,
    pub spell_check: bool,
    pub auto_restore: bool,
    pub enabled_at_start: bool,
}

impl Default for Settings {
    fn default() -> Self {
        let engine = Config::default();
        Settings {
            method: engine.method,
            tone_style: engine.tone_style,
            spell_check: engine.spell_check,
            auto_restore: engine.auto_restore,
            enabled_at_start: true,
        }
    }
}

impl Settings {
    pub fn engine(&self) -> Config {
        Config {
            method: self.method,
            tone_style: self.tone_style,
            spell_check: self.spell_check,
            auto_restore: self.auto_restore,
        }
    }

    pub fn path() -> PathBuf {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        home.join(".config").join("phoga").join("config.toml")
    }

    /// Read the file, falling back to the defaults for anything missing or unreadable.
    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .map(|text| Self::parse(&text))
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, self.render())
    }

    pub fn parse(text: &str) -> Self {
        let mut s = Settings::default();
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("");
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim().trim_matches('"');
            let flag = |v: &str| match v {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            };
            match key.trim() {
                "method" => match value {
                    "telex" => s.method = Method::Telex,
                    "vni" => s.method = Method::Vni,
                    "both" => s.method = Method::Both,
                    _ => {}
                },
                "tone_style" => match value {
                    "traditional" => s.tone_style = ToneStyle::Traditional,
                    "modern" => s.tone_style = ToneStyle::Modern,
                    _ => {}
                },
                "spell_check" => s.spell_check = flag(value).unwrap_or(s.spell_check),
                "auto_restore" => s.auto_restore = flag(value).unwrap_or(s.auto_restore),
                "enabled_at_start" => {
                    s.enabled_at_start = flag(value).unwrap_or(s.enabled_at_start)
                }
                _ => {}
            }
        }
        s
    }

    pub fn render(&self) -> String {
        let method = match self.method {
            Method::Telex => "telex",
            Method::Vni => "vni",
            Method::Both => "both",
        };
        let tone_style = match self.tone_style {
            ToneStyle::Traditional => "traditional",
            ToneStyle::Modern => "modern",
        };
        format!(
            "method = \"{method}\"            # telex | vni | both\n\
             tone_style = \"{tone_style}\"  # traditional: hòa, thủy | modern: hoà, thuỷ\n\
             spell_check = {}\n\
             auto_restore = {}        # true: put English words back at the space\n\
             enabled_at_start = {}\n",
            self.spell_check, self.auto_restore, self.enabled_at_start
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_reads_back_the_same() {
        let s = Settings {
            method: Method::Vni,
            tone_style: ToneStyle::Modern,
            spell_check: true,
            auto_restore: true,
            enabled_at_start: false,
        };
        assert_eq!(Settings::parse(&s.render()), s);
        assert_eq!(
            Settings::parse(&Settings::default().render()),
            Settings::default()
        );
    }

    #[test]
    fn reads_the_linux_daemons_file() {
        let text = "method = \"vni\"\ntone_style = \"modern\"\nspell_check = false\n\
                    auto_restore = true\nesc_restores = true\ntoggle = \"ctrl+shift\"\n\
                    ignore_devices = []\n";
        let s = Settings::parse(text);
        assert_eq!(s.method, Method::Vni);
        assert_eq!(s.tone_style, ToneStyle::Modern);
        assert!(s.auto_restore);
    }

    #[test]
    fn nonsense_falls_back_to_the_defaults() {
        assert_eq!(
            Settings::parse("method = dvorak\n=\nspell_check = maybe"),
            Settings::default()
        );
    }
}
