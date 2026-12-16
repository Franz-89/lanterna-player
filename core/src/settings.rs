//! User settings stored as TOML.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};
use crate::util::write_atomic;

/// File name of the settings file inside the config directory.
pub const SETTINGS_FILE: &str = "settings.toml";

/// When to show subtitles automatically.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SubtitleMode {
    /// Only when the audio is not in the preferred subtitle language, or for forced tracks.
    #[default]
    Auto,
    /// Always show the best matching subtitle.
    Always,
    /// Never show subtitles automatically.
    Off,
}

/// Application settings. Missing keys take their defaults, unknown keys are ignored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub audio_languages: Vec<String>,
    pub subtitle_languages: Vec<String>,
    pub subtitle_mode: SubtitleMode,
    pub volume: u32,
    pub remember_position: bool,
    pub hardware_decoding: bool,
    pub seek_step_secs: u32,
    pub volume_step: u32,
}

impl Default for Settings {
    fn default() -> Self {
        let langs = default_languages();
        Settings {
            audio_languages: langs.clone(),
            subtitle_languages: langs,
            subtitle_mode: SubtitleMode::Auto,
            volume: 100,
            remember_position: true,
            hardware_decoding: true,
            seek_step_secs: 5,
            volume_step: 5,
        }
    }
}

fn default_languages() -> Vec<String> {
    let os = os_language();
    if os == "en" { vec![os] } else { vec![os, "en".to_string()] }
}

impl Settings {
    /// Loads `<dir>/settings.toml`, creating it with defaults when missing.
    /// An unreadable (invalid TOML) file is moved to `settings.toml.bad` and defaults are used.
    pub fn load(dir: &Path) -> Result<Settings> {
        let path = dir.join(SETTINGS_FILE);
        match std::fs::read_to_string(&path) {
            Ok(text) => match toml::from_str::<Settings>(&text) {
                Ok(s) => Ok(s),
                Err(e) => {
                    log::warn!("invalid settings file {}: {e}", path.display());
                    let _ = std::fs::rename(&path, dir.join(format!("{SETTINGS_FILE}.bad")));
                    let s = Settings::default();
                    s.save(dir)?;
                    Ok(s)
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let s = Settings::default();
                s.save(dir)?;
                Ok(s)
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Writes `<dir>/settings.toml` atomically (temporary file, then rename).
    pub fn save(&self, dir: &Path) -> Result<()> {
        let text = toml::to_string_pretty(self).map_err(|e| CoreError::Settings(e.to_string()))?;
        write_atomic(&dir.join(SETTINGS_FILE), text.as_bytes())
    }
}

/// Two-letter OS language from `LC_ALL` / `LANG`, `en` when unknown.
pub fn os_language() -> String {
    ["LC_ALL", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find_map(|v| parse_locale(&v))
        .unwrap_or_else(|| "en".to_string())
}

fn parse_locale(v: &str) -> Option<String> {
    let lang: String = v
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect::<String>()
        .to_ascii_lowercase();
    if lang.len() == 2 || lang.len() == 3 {
        if lang == "c" || lang == "posix" { None } else { Some(lang) }
    } else {
        None
    }
}

/// Config and data directories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dirs {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
}

/// `%APPDATA%\Lanterna`, `~/Library/Application Support/Lanterna` or the XDG directories.
pub fn default_dirs() -> Dirs {
    let fallback = PathBuf::from(".lanterna");
    let config_dir = dirs::config_dir().map_or_else(|| fallback.clone(), |d| d.join("Lanterna"));
    let data_dir = dirs::data_dir().map_or(fallback, |d| d.join("Lanterna"));
    Dirs { config_dir, data_dir }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_file_with_defaults_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        let s = Settings::load(dir.path()).unwrap();
        assert_eq!(s.volume, 100);
        assert_eq!(s.subtitle_mode, SubtitleMode::Auto);
        assert!(s.audio_languages.contains(&"en".to_string()));
        assert!(dir.path().join(SETTINGS_FILE).exists());
        assert_eq!(Settings::load(dir.path()).unwrap(), s);
    }

    #[test]
    fn fills_missing_and_ignores_unknown_keys() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(SETTINGS_FILE),
            "volume = 80\nsubtitle_mode = \"always\"\nfuture_key = true\n",
        )
        .unwrap();
        let s = Settings::load(dir.path()).unwrap();
        assert_eq!(s.volume, 80);
        assert_eq!(s.subtitle_mode, SubtitleMode::Always);
        assert_eq!(s.seek_step_secs, 5);
        assert!(s.remember_position);
    }

    #[test]
    fn save_roundtrip_leaves_no_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let s = Settings { volume: 42, audio_languages: vec!["fr".into()], ..Settings::default() };
        s.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()).unwrap(), s);
        let names: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names.len(), 1);
    }

    #[test]
    fn corrupt_file_falls_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(SETTINGS_FILE), "volume = [[[").unwrap();
        let s = Settings::load(dir.path()).unwrap();
        assert_eq!(s.volume, 100);
        assert!(dir.path().join("settings.toml.bad").exists());
    }

    #[test]
    fn locale_parsing() {
        assert_eq!(parse_locale("it_IT.UTF-8").as_deref(), Some("it"));
        assert_eq!(parse_locale("en_US").as_deref(), Some("en"));
        assert_eq!(parse_locale("C"), None);
        assert_eq!(parse_locale("POSIX"), None);
        assert_eq!(parse_locale(""), None);
    }

    #[test]
    fn default_dirs_end_with_lanterna() {
        let d = default_dirs();
        assert!(d.config_dir.ends_with("Lanterna") || d.config_dir.ends_with(".lanterna"));
    }
}
