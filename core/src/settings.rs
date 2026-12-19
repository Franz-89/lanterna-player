//! User settings stored as TOML.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::cast::Quality;
use crate::common::util::write_atomic;
use crate::error::{CoreError, Result};
use crate::speech::{CpuCheck, ModelChoice, TranslationChoice};

/// File name of the settings file inside the config directory.
pub const SETTINGS_FILE: &str = "settings.toml";

/// Most TVs remembered in the settings.
pub const MAX_KNOWN_TVS: usize = 8;

/// A TV that was found on the network once.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct KnownTv {
    /// URL of the device description.
    pub location: String,
    pub udn: String,
    pub name: String,
}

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

/// Text subtitle size relative to mpv's default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SubtitleSize {
    Small,
    #[default]
    Normal,
    Large,
    ExtraLarge,
}

impl SubtitleSize {
    /// The corresponding mpv `sub-scale` value.
    pub fn scale(self) -> f64 {
        match self {
            Self::Small => 0.75,
            Self::Normal => 1.0,
            Self::Large => 1.25,
            Self::ExtraLarge => 1.5,
        }
    }
}

/// How the window is sized when opening a video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowSize {
    Half,
    #[default]
    Original,
    Double,
    Custom,
}

/// Last position and size of the main window, in physical pixels of the virtual screen.
/// Stored by the shell on exit and restored on the next launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowGeometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub maximized: bool,
}

/// Application settings. Missing keys take their defaults, unknown keys are ignored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub audio_languages: Vec<String>,
    pub subtitle_languages: Vec<String>,
    pub subtitle_mode: SubtitleMode,
    pub subtitle_scale: SubtitleSize,
    pub subtitle_background: bool,
    pub volume: u32,
    pub remember_position: bool,
    pub remember_recent: bool,
    pub clearer_dialogue: bool,
    /// mpv device name. `None` lets mpv follow the system default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_device: Option<String>,
    pub hardware_decoding: bool,
    pub seek_step_secs: u32,
    pub volume_step: u32,
    /// Automatic updates: `None` follows the installer's choice (or defaults to enabled).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_update: Option<bool>,
    /// Interface language code (`it`, `pt-BR`, `zh-Hans`...); `None` until chosen in the app, so the
    /// shell falls back to the installer's value, then to the OS language.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ui_language: Option<String>,
    #[serde(default)]
    pub window_size: WindowSize,
    /// Quality of the video sent to a TV when it has to be converted.
    #[serde(default)]
    pub cast_quality: Quality,
    /// Level the horizon of Insta360 360 videos with the camera's motion data.
    pub level_horizon: bool,
    /// Which whisper model generates subtitles.
    #[serde(default)]
    pub speech_model: ModelChoice,
    /// ISO 639-1 code of the language the speech is in; `None` lets whisper detect it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speech_language: Option<String>,
    /// Speed of the turbo model measured on this PC, in times real time (decides `Auto`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speech_turbo_rtf: Option<f64>,
    /// Translate subtitles automatically when the selected track needs it.
    pub translate_auto: bool,
    /// The user chose not to be asked about automatic subtitle translation again.
    pub translate_never_ask: bool,
    /// Which local translation model to use (`auto`, `light`, `accurate`).
    #[serde(default)]
    pub translation_choice: TranslationChoice,
    /// Legacy online translation keys in Windows Credential Manager have been removed.
    #[serde(default)]
    pub credentials_cleaned: bool,
    /// TVs found before, most recent first (at most [`MAX_KNOWN_TVS`]): probed directly when the
    /// TV does not answer the network search.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cast_known_tvs: Vec<KnownTv>,
    /// Last processor calibration result for local translation; `None` until measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation_cpu_check: Option<CpuCheck>,
    /// Restored window placement; `None` until the shell has saved one. Keep this the last
    /// field: TOML tables must follow plain values.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowGeometry>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings::for_language(None)
    }
}

impl Settings {
    /// Defaults whose track languages are `[<language>, "en"]`. `language` is the shell's OS
    /// language (`it`, `it-IT`, `it_IT.UTF-8`, `ita`); `None` or unparseable input falls back to the
    /// `LC_ALL`/`LANG` variables, then to `en` alone.
    pub fn for_language(language: Option<&str>) -> Settings {
        let langs = default_languages(language);
        Settings {
            audio_languages: langs.clone(),
            subtitle_languages: langs,
            subtitle_mode: SubtitleMode::Auto,
            subtitle_scale: SubtitleSize::default(),
            subtitle_background: false,
            volume: 100,
            remember_position: true,
            remember_recent: true,
            clearer_dialogue: false,
            audio_device: None,
            hardware_decoding: true,
            seek_step_secs: 5,
            volume_step: 5,
            auto_update: None,
            ui_language: None,
            window_size: WindowSize::default(),
            cast_quality: Quality::default(),
            level_horizon: true,
            speech_model: ModelChoice::default(),
            speech_language: None,
            speech_turbo_rtf: None,
            translate_auto: false,
            translate_never_ask: false,
            translation_choice: TranslationChoice::default(),
            credentials_cleaned: false,
            cast_known_tvs: Vec::new(),
            translation_cpu_check: None,
            window: None,
        }
    }
}

fn default_languages(language: Option<&str>) -> Vec<String> {
    let os = language
        .and_then(parse_locale)
        .map(|l| crate::media::tracks::canonical_language(&l))
        .unwrap_or_else(os_language);
    if os == "en" {
        vec![os]
    } else {
        vec![os, "en".to_string()]
    }
}

impl Settings {
    /// Loads `<dir>/settings.toml`, creating it with defaults when missing.
    /// An unreadable (invalid TOML) file is moved to `settings.toml.bad` and defaults are used.
    pub fn load(dir: &Path) -> Result<Settings> {
        Settings::load_with_language(dir, None)
    }

    /// Like [`Settings::load`]; when the file is missing or invalid, the created defaults use
    /// `language` (see [`Settings::for_language`]). An existing valid file is never changed.
    pub fn load_with_language(dir: &Path, language: Option<&str>) -> Result<Settings> {
        let path = dir.join(SETTINGS_FILE);
        match std::fs::read_to_string(&path) {
            Ok(text) => match Settings::parse_lenient(&text, language) {
                Ok((s, dropped)) => {
                    if !dropped.is_empty() {
                        // Keep the original (it may come from a newer version) and write the
                        // settings that could be understood.
                        log::warn!(
                            "settings file {}: ignored {}",
                            path.display(),
                            dropped.join(", ")
                        );
                        let _ = std::fs::copy(&path, dir.join(format!("{SETTINGS_FILE}.bad")));
                        s.save(dir)?;
                    }
                    Ok(s)
                }
                Err(e) => {
                    log::warn!("invalid settings file {}: {e}", path.display());
                    let _ = std::fs::rename(&path, dir.join(format!("{SETTINGS_FILE}.bad")));
                    let s = Settings::for_language(language);
                    s.save(dir)?;
                    Ok(s)
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let s = Settings::for_language(language);
                s.save(dir)?;
                Ok(s)
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Reads settings text without letting one bad value reset the rest. A file that is not TOML
    /// at all is an error. Otherwise each key is applied on top of the defaults for `language`, and
    /// a key whose value does not fit (a wrong type, or a choice written by a newer version) is
    /// left at its default; the names of those keys are returned.
    pub fn parse_lenient(
        text: &str,
        language: Option<&str>,
    ) -> std::result::Result<(Settings, Vec<String>), toml::de::Error> {
        if let Ok(settings) = toml::from_str::<Settings>(text) {
            return Ok((settings, Vec::new()));
        }
        let file: toml::Table = toml::from_str(text)?;
        let defaults = Settings::for_language(language);
        let Ok(toml::Value::Table(mut merged)) = toml::Value::try_from(&defaults) else {
            return Ok((defaults, file.keys().cloned().collect()));
        };
        let mut dropped = Vec::new();
        for (key, value) in file {
            let mut trial = merged.clone();
            trial.insert(key.clone(), value);
            if toml::Value::Table(trial.clone())
                .try_into::<Settings>()
                .is_ok()
            {
                merged = trial;
            } else {
                dropped.push(key);
            }
        }
        let settings = toml::Value::Table(merged)
            .try_into::<Settings>()
            .unwrap_or(defaults);
        Ok((settings, dropped))
    }

    /// Writes `<dir>/settings.toml` atomically (temporary file, then rename).
    pub fn save(&self, dir: &Path) -> Result<()> {
        let text = toml::to_string_pretty(self).map_err(|e| CoreError::Settings(e.to_string()))?;
        let path = dir.join(SETTINGS_FILE);
        // A file that exists but cannot be read may hold settings that failed to load: do not
        // replace it with this session's defaults.
        if let Err(e) = std::fs::File::open(&path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(e.into());
        }
        write_atomic(&path, text.as_bytes())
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
        if lang == "c" || lang == "posix" {
            None
        } else {
            Some(lang)
        }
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
    Dirs {
        config_dir,
        data_dir,
    }
}

pub mod ui_language;

#[cfg(test)]
mod tests;
