//! User settings stored as TOML.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::cast::Quality;
use crate::error::{CoreError, Result};
use crate::speech::{CpuCheck, ModelChoice, TranslationChoice, TranslationEngine};
use crate::util::write_atomic;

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
    /// Which whisper model generates subtitles.
    #[serde(default)]
    pub speech_model: ModelChoice,
    /// ISO 639-1 code of the language the speech is in; `None` lets whisper detect it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speech_language: Option<String>,
    /// Speed of the turbo model measured on this PC, in times real time (decides `Auto`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speech_turbo_rtf: Option<f64>,
    /// Where subtitles are translated.
    #[serde(default)]
    pub translation_engine: TranslationEngine,
    /// Id of the online service (`openai`, `gemini`, `anthropic`, `ollama`, `lmstudio`, `other`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation_service: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation_address: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation_model: Option<String>,
    /// Online services whose "only the text is sent" notice the user accepted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub translation_notice: Vec<String>,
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
            speech_model: ModelChoice::default(),
            speech_language: None,
            speech_turbo_rtf: None,
            translation_engine: TranslationEngine::default(),
            translation_service: None,
            translation_address: None,
            translation_model: None,
            translation_notice: Vec::new(),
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
    let os = language.and_then(parse_locale).map(|l| crate::tracks::canonical_language(&l)).unwrap_or_else(os_language);
    if os == "en" { vec![os] } else { vec![os, "en".to_string()] }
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
            Ok(text) => match toml::from_str::<Settings>(&text) {
                Ok(s) => Ok(s),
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
        assert_eq!(s.window_size, WindowSize::Original);
        assert_eq!(s.seek_step_secs, 5);
        assert!(s.remember_position);
        assert_eq!(s.subtitle_scale, SubtitleSize::Normal);
        assert!(!s.subtitle_background);
        assert!(s.remember_recent);
        assert!(!s.clearer_dialogue);
        assert_eq!(s.audio_device, None);
    }

    #[test]
    fn playback_preferences_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        for (subtitle_scale, name, scale) in [
            (SubtitleSize::Small, "small", 0.75),
            (SubtitleSize::Normal, "normal", 1.0),
            (SubtitleSize::Large, "large", 1.25),
            (SubtitleSize::ExtraLarge, "extralarge", 1.5),
        ] {
            let s = Settings {
                subtitle_scale,
                subtitle_background: true,
                remember_recent: false,
                clearer_dialogue: true,
                audio_device: Some("wasapi/Device name".into()),
                ..Settings::default()
            };
            assert_eq!(subtitle_scale.scale(), scale);
            s.save(dir.path()).unwrap();
            let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
            assert!(text.contains(&format!("subtitle_scale = \"{name}\"")));
            assert_eq!(Settings::load(dir.path()).unwrap(), s);
        }
        Settings::default().save(dir.path()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
        assert!(!text.contains("audio_device"));
    }

    #[test]
    fn known_tvs_round_trip_and_old_files_load() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Settings::load(dir.path()).unwrap().cast_known_tvs.is_empty());
        let tv = |n: &str| KnownTv { location: format!("http://192.168.50.9:1819/{n}"), udn: format!("uuid:{n}"), name: n.into() };
        let s = Settings { cast_known_tvs: vec![tv("a"), tv("b")], ..Settings::default() };
        s.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()).unwrap().cast_known_tvs, vec![tv("a"), tv("b")]);
        std::fs::write(dir.path().join(SETTINGS_FILE), "volume = 70\n").unwrap();
        assert!(Settings::load(dir.path()).unwrap().cast_known_tvs.is_empty());
    }

    #[test]
    fn cast_quality_round_trips_and_defaults_to_auto() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Settings::load(dir.path()).unwrap().cast_quality, Quality::Auto);
        for quality in [Quality::Auto, Quality::P1080, Quality::P720, Quality::P2160] {
            let s = Settings { cast_quality: quality, ..Settings::default() };
            s.save(dir.path()).unwrap();
            assert_eq!(Settings::load(dir.path()).unwrap().cast_quality, quality);
        }
        std::fs::write(dir.path().join(SETTINGS_FILE), "cast_quality = \"p720\"\n").unwrap();
        assert_eq!(Settings::load(dir.path()).unwrap().cast_quality, Quality::P720);
        std::fs::write(dir.path().join(SETTINGS_FILE), "volume = 70\n").unwrap();
        assert_eq!(Settings::load(dir.path()).unwrap().cast_quality, Quality::Auto, "old files without the key");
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
    fn window_geometry_roundtrips_and_old_files_still_load() {
        let dir = tempfile::tempdir().unwrap();
        let g = WindowGeometry { x: -20, y: 40, width: 1280, height: 720, maximized: true };
        let s = Settings { window: Some(g), volume: 70, ..Settings::default() };
        s.save(dir.path()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
        assert!(text.contains("[window]"));
        assert_eq!(Settings::load(dir.path()).unwrap(), s);
        // A file written before the field existed has no window.
        std::fs::write(dir.path().join(SETTINGS_FILE), "volume = 80\n").unwrap();
        assert_eq!(Settings::load(dir.path()).unwrap().window, None);
        // Default settings do not write an empty table.
        Settings::default().save(dir.path()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
        assert!(!text.contains("[window]"));
    }

    #[test]
    fn window_size_roundtrips_as_lowercase() {
        let dir = tempfile::tempdir().unwrap();
        for (window_size, name) in [
            (WindowSize::Half, "half"),
            (WindowSize::Original, "original"),
            (WindowSize::Double, "double"),
            (WindowSize::Custom, "custom"),
        ] {
            let s = Settings { window_size, ..Settings::default() };
            s.save(dir.path()).unwrap();
            let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
            assert!(text.contains(&format!("window_size = \"{name}\"")));
            assert_eq!(Settings::load(dir.path()).unwrap(), s);
        }
    }

    #[test]
    fn unknown_setting_enum_uses_default_recovery() {
        for key in ["window_size", "subtitle_mode", "subtitle_scale"] {
            let dir = tempfile::tempdir().unwrap();
            let text = format!("volume = 80\n{key} = \"unknown\"\n");
            std::fs::write(dir.path().join(SETTINGS_FILE), &text).unwrap();
            let s = Settings::load(dir.path()).unwrap();
            assert_eq!(s.window_size, WindowSize::Original);
            assert_eq!(s.volume, 100);
            assert_eq!(std::fs::read_to_string(dir.path().join("settings.toml.bad")).unwrap(), text);
        }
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
    fn defaults_follow_the_shell_language() {
        assert_eq!(Settings::for_language(Some("it")).audio_languages, ["it", "en"]);
        assert_eq!(Settings::for_language(Some("it-IT")).subtitle_languages, ["it", "en"]);
        assert_eq!(Settings::for_language(Some("ita")).audio_languages, ["it", "en"]);
        assert_eq!(Settings::for_language(Some("en-GB")).audio_languages, ["en"]);
        assert_eq!(Settings::for_language(Some("en")).subtitle_languages, ["en"]);
        // Garbage: same as no language given (environment, else English).
        assert_eq!(Settings::for_language(Some("!!")), Settings::for_language(None));
        assert_eq!(Settings::for_language(Some("")), Settings::for_language(None));
    }

    #[test]
    fn load_with_language_only_affects_new_files() {
        let dir = tempfile::tempdir().unwrap();
        let s = Settings::load_with_language(dir.path(), Some("it-IT")).unwrap();
        assert_eq!(s.audio_languages, ["it", "en"]);
        let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
        assert!(text.contains("\"it\""));
        // An existing file keeps its own values.
        std::fs::write(dir.path().join(SETTINGS_FILE), "audio_languages = [\"fr\"]\n").unwrap();
        let s = Settings::load_with_language(dir.path(), Some("it")).unwrap();
        assert_eq!(s.audio_languages, ["fr"]);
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

    #[test]
    fn auto_update_defaults_to_none_and_roundtrips() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(SETTINGS_FILE), "volume = 80\n").unwrap();
        let s = Settings::load(dir.path()).unwrap();
        assert_eq!(s.auto_update, None);

        let s_off = Settings { auto_update: Some(false), ..Settings::default() };
        s_off.save(dir.path()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
        assert!(text.contains("auto_update = false"));
        assert_eq!(Settings::load(dir.path()).unwrap().auto_update, Some(false));

        Settings::default().save(dir.path()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
        assert!(!text.contains("auto_update"));
    }

    #[test]
    fn ui_language_defaults_to_none_and_roundtrips() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(SETTINGS_FILE), "volume = 80\n").unwrap();
        assert_eq!(Settings::load(dir.path()).unwrap().ui_language, None);

        let s = Settings { ui_language: Some("de".into()), ..Settings::default() };
        s.save(dir.path()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
        assert!(text.contains("ui_language = \"de\""));
        assert_eq!(Settings::load(dir.path()).unwrap().ui_language.as_deref(), Some("de"));

        Settings::default().save(dir.path()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
        assert!(!text.contains("ui_language"));
    }

    #[test]
    fn translation_settings_default_and_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(SETTINGS_FILE), "volume = 80\n").unwrap();
        let s = Settings::load(dir.path()).unwrap();
        assert_eq!((s.translation_engine, s.translation_service.as_deref(), s.translation_notice.len()), (TranslationEngine::Local, None, 0));
        let s = Settings {
            translation_engine: TranslationEngine::Online,
            translation_service: Some("openai".into()),
            translation_address: Some("https://api.openai.com/v1".into()),
            translation_model: Some("gpt-6-luna".into()),
            translation_notice: vec!["openai".into()],
            ..Settings::default()
        };
        s.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()).unwrap(), s);
        let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
        assert!(text.contains("translation_engine = \"online\"") && !text.to_lowercase().contains("key"));
        Settings::default().save(dir.path()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
        assert!(!text.contains("translation_service") && !text.contains("translation_notice"));
    }

    #[test]
    fn automatic_translation_settings_default_and_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(SETTINGS_FILE), "volume = 80\n").unwrap();
        let mut s = Settings::load(dir.path()).unwrap();
        assert!(!s.translate_auto);
        assert!(!s.translate_never_ask);

        s.translate_auto = true;
        s.translate_never_ask = true;
        s.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()).unwrap(), s);
    }

    #[test]
    fn speech_settings_default_and_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(SETTINGS_FILE), "volume = 80\n").unwrap();
        let s = Settings::load(dir.path()).unwrap();
        assert_eq!((s.speech_model, s.speech_language, s.speech_turbo_rtf), (ModelChoice::Auto, None, None));

        for model in [ModelChoice::Auto, ModelChoice::Accurate, ModelChoice::Fast] {
            let s = Settings { speech_model: model, speech_language: Some("it".into()), speech_turbo_rtf: Some(11.5), ..Settings::default() };
            s.save(dir.path()).unwrap();
            assert_eq!(Settings::load(dir.path()).unwrap(), s);
        }
        let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
        assert!(text.contains("speech_model = \"fast\"") && text.contains("speech_language = \"it\""));

        Settings::default().save(dir.path()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
        assert!(!text.contains("speech_language") && !text.contains("speech_turbo_rtf"));
        std::fs::write(dir.path().join(SETTINGS_FILE), "speech_model = \"nonsense\"\n").unwrap();
        assert_eq!(Settings::load(dir.path()).unwrap().speech_model, ModelChoice::Auto, "an unknown value falls back");
    }

    #[test]
    fn new_fields_default_and_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(SETTINGS_FILE), "volume = 80\n").unwrap();
        let loaded = Settings::load(dir.path()).unwrap();
        assert_eq!(loaded.translation_choice, TranslationChoice::Auto);
        assert_eq!(loaded.translation_cpu_check, None);
        assert!(!loaded.credentials_cleaned);

        let for_it = Settings::for_language(Some("it"));
        assert_eq!(for_it.translation_choice, TranslationChoice::Auto);
        assert_eq!(for_it.translation_cpu_check, None);
        assert!(!for_it.credentials_cleaned);

        Settings::default().save(dir.path()).unwrap();
        let default_text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
        assert!(default_text.contains("translation_choice = \"auto\""));
        assert!(default_text.contains("credentials_cleaned = false"));
        assert!(!default_text.contains("translation_cpu_check"));

        let check = CpuCheck {
            cpu: "AMD Ryzen 5 3600 6-Core Processor".into(),
            model: "hy-mt3-1.8b-q4_k_m".into(),
            secs: 11.3,
            limit: 20.0,
        };
        let window = WindowGeometry { x: 10, y: 20, width: 1280, height: 720, maximized: false };
        for (choice, name) in [
            (TranslationChoice::Auto, "auto"),
            (TranslationChoice::Light, "light"),
            (TranslationChoice::Accurate, "accurate"),
        ] {
            let s = Settings {
                translation_choice: choice,
                translation_cpu_check: Some(check.clone()),
                credentials_cleaned: true,
                window: Some(window),
                ..Settings::default()
            };
            s.save(dir.path()).unwrap();
            let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
            assert!(text.contains(&format!("translation_choice = \"{name}\"")));
            assert!(text.contains("credentials_cleaned = true"));
            assert!(text.contains("[translation_cpu_check]"));
            assert!(text.contains("[window]"));
            assert_eq!(Settings::load(dir.path()).unwrap(), s);
        }
    }

    #[test]
    fn an_old_file_with_the_removed_fields_still_loads() {
        let dir = tempfile::tempdir().unwrap();
        let old_toml = "\
volume = 65
audio_languages = [\"it\", \"en\"]
subtitle_languages = [\"it\", \"en\"]
speech_model = \"fast\"
translation_engine = \"online\"
translation_service = \"openai\"
translation_address = \"https://api.openai.com/v1\"
translation_model = \"gpt-5-mini\"
translation_notice = [\"openai\", \"gemini\"]
translate_auto = true
translate_never_ask = true

[window]
x = 120
y = 80
width = 1600
height = 900
maximized = true
";
        std::fs::write(dir.path().join(SETTINGS_FILE), old_toml).unwrap();
        let s = Settings::load(dir.path()).unwrap();
        assert!(!dir.path().join("settings.toml.bad").exists());
        assert_eq!(s.volume, 65);
        assert_eq!(s.audio_languages, ["it", "en"]);
        assert_eq!(s.subtitle_languages, ["it", "en"]);
        assert_eq!(s.speech_model, ModelChoice::Fast);
        assert!(s.translate_auto);
        assert!(s.translate_never_ask);
        assert_eq!(
            s.window,
            Some(WindowGeometry { x: 120, y: 80, width: 1600, height: 900, maximized: true })
        );
        assert_eq!(s.translation_choice, TranslationChoice::Auto);
        assert_eq!(s.translation_cpu_check, None);
        assert!(!s.credentials_cleaned);
    }
}
