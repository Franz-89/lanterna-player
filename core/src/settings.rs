//! User settings stored as TOML.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::cast::Quality;
use crate::common::util::write_atomic;
use crate::convert;
use crate::error::{CoreError, Result};
use crate::media::sleep::SleepAction;
use crate::speech::{CpuCheck, ModelChoice, TranslationChoice};

/// File name of the settings file inside the config directory.
pub const SETTINGS_FILE: &str = "settings.toml";

/// Most TVs remembered in the settings.
pub const MAX_KNOWN_TVS: usize = 8;

/// Bounds and default for [`Settings::slideshow_interval_secs`].
pub const SLIDESHOW_INTERVAL_MIN: u32 = 1;
pub const SLIDESHOW_INTERVAL_MAX: u32 = 3600;
pub const SLIDESHOW_INTERVAL_DEFAULT: u32 = 5;

fn deserialize_slideshow_interval<'de, D>(deserializer: D) -> std::result::Result<u32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let secs = u32::deserialize(deserializer)?;
    Ok(secs.clamp(SLIDESHOW_INTERVAL_MIN, SLIDESHOW_INTERVAL_MAX))
}

/// A path that is not text cannot be written in TOML, and one must not stop the whole save.
fn not_text(path: &Option<PathBuf>) -> bool {
    path.as_deref().and_then(Path::to_str).is_none()
}

/// A choice as the settings keep it, `format:quality`.
fn choice_text(choice: convert::Choice) -> String {
    format!("{}:{}", choice.format.id(), choice.quality.id())
}

/// The choice saved as `text` for files of `kind`, `default` when it cannot be read, at the size
/// saved as `size`, the original one when that cannot be read.
fn choice_of(
    text: &str,
    size: &str,
    kind: convert::Kind,
    default: convert::Choice,
) -> convert::Choice {
    let size = convert::Size::from_id(size).unwrap_or_default();
    text.split_once(':')
        .and_then(|(format, quality)| {
            Some(convert::Choice {
                format: convert::Format::from_id(format)
                    .filter(|format| convert::Format::all_for(kind).contains(format))?,
                quality: convert::Quality::from_id(quality)?,
                size,
            })
        })
        .unwrap_or(convert::Choice { size, ..default })
}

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

/// What happens in an intro, recap or credits chapter ("Skip intro and credits").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkipMode {
    /// A button offers to skip the chapter.
    #[default]
    Ask,
    /// The chapter is skipped after a few seconds, with a message and a way to undo.
    Auto,
    /// Nothing is offered.
    Never,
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

/// What this version could not understand in the settings file, kept so that a save writes it back.
/// Opening the file in an older version and going back to a newer one then loses nothing. Not part
/// of the file format itself, and two settings are equal whatever they carry.
#[derive(Debug, Clone, Default)]
pub struct Preserved {
    /// Keys this version does not know, as they were in the file.
    unknown: toml::Table,
    /// Keys whose value did not fit: the raw value, and the default that replaced it (`None` when
    /// the key is absent by default). The raw value is written back unless the user changed that
    /// setting since.
    dropped: Vec<(String, toml::Value, Option<toml::Value>)>,
}

impl PartialEq for Preserved {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Preserved {
    fn is_empty(&self) -> bool {
        self.unknown.is_empty() && self.dropped.is_empty()
    }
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
    pub audio_passthrough: bool,
    /// mpv device name. `None` lets mpv follow the system default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_device: Option<String>,
    pub hardware_decoding: bool,
    pub seek_step_secs: u32,
    pub volume_step: u32,
    /// Seconds each picture stays on screen during a slideshow, clamped to `1..=3600`.
    #[serde(deserialize_with = "deserialize_slideshow_interval")]
    pub slideshow_interval_secs: u32,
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
    /// Look for TVs without being asked: after the launch, every few minutes and when a menu that lists them
    /// opens. Off, only what the user does for casting searches.
    pub cast_auto_search: bool,
    /// Level the horizon of Insta360 360 videos with the camera's motion data.
    pub level_horizon: bool,
    /// What to do in an intro, recap or credits chapter.
    pub skip_intro: SkipMode,
    /// Play the next episode of a series by itself when one ends.
    pub auto_next_episode: bool,
    /// What the sleep timer does when it runs out; remembered between runs.
    pub sleep_action: SleepAction,
    /// Which whisper model generates subtitles.
    #[serde(default)]
    pub speech_model: ModelChoice,
    /// ISO 639-1 code of the language the speech is in; `None` lets whisper detect it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speech_language: Option<String>,
    /// The language the transcript of an audio file is translated into, one of
    /// [`crate::speech::lang::TRANSCRIPT_TARGETS`]; `None` until the user chooses one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript_language: Option<String>,
    /// Speed of the turbo model measured on this PC, in times real time (decides `Auto`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speech_turbo_rtf: Option<f64>,
    /// Translate subtitles automatically when the selected track needs it.
    pub translate_auto: bool,
    /// The user chose not to be asked about automatic subtitle translation again.
    pub translate_never_ask: bool,
    /// Save complete generated and translated subtitles next to the video as `<name>.<language>.srt`.
    pub save_subtitles_next_to_video: bool,
    /// Which local translation model to use (`auto`, `light`, `accurate`).
    #[serde(default)]
    pub translation_choice: TranslationChoice,
    /// Legacy online translation keys in Windows Credential Manager have been removed.
    #[serde(default)]
    pub credentials_cleaned: bool,
    /// What converting turns each audio file into, as `format:quality` (`mp3:high`).
    pub convert_audio: String,
    /// The same for pictures.
    pub convert_picture: String,
    /// The same for videos.
    pub convert_video: String,
    /// The size converted pictures get (`original`, `1080p`, `custom:1600`). Apart from
    /// `convert_picture`, which a version that knows no sizes still reads.
    pub convert_picture_size: String,
    /// The same for videos.
    pub convert_video_size: String,
    /// Where converted files go; `None` is beside their originals.
    #[serde(skip_serializing_if = "not_text")]
    pub convert_folder: Option<PathBuf>,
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
    /// Parts of the file this version did not understand, written back by [`Settings::save`].
    #[serde(skip)]
    pub preserved: Preserved,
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
        let convert = convert::Choices::default();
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
            audio_passthrough: false,
            audio_device: None,
            hardware_decoding: true,
            seek_step_secs: 5,
            volume_step: 5,
            slideshow_interval_secs: SLIDESHOW_INTERVAL_DEFAULT,
            auto_update: None,
            ui_language: None,
            window_size: WindowSize::default(),
            cast_quality: Quality::default(),
            cast_auto_search: true,
            level_horizon: true,
            skip_intro: SkipMode::default(),
            auto_next_episode: true,
            sleep_action: SleepAction::default(),
            speech_model: ModelChoice::default(),
            speech_language: None,
            transcript_language: None,
            speech_turbo_rtf: None,
            translate_auto: false,
            translate_never_ask: false,
            save_subtitles_next_to_video: true,
            translation_choice: TranslationChoice::default(),
            credentials_cleaned: false,
            convert_audio: choice_text(convert.audio),
            convert_picture: choice_text(convert.picture),
            convert_video: choice_text(convert.video),
            convert_picture_size: convert.picture.size.id(),
            convert_video_size: convert.video.size.id(),
            convert_folder: None,
            cast_known_tvs: Vec::new(),
            translation_cpu_check: None,
            window: None,
            preserved: Preserved::default(),
        }
    }

    /// What the conversion panel starts from.
    pub fn convert_saved(&self) -> convert::Saved {
        let default = convert::Choices::default();
        convert::Saved {
            choices: convert::Choices {
                // Sound has no size, so none is saved for it.
                audio: choice_of(&self.convert_audio, "", convert::Kind::Audio, default.audio),
                picture: choice_of(
                    &self.convert_picture,
                    &self.convert_picture_size,
                    convert::Kind::Picture,
                    default.picture,
                ),
                video: choice_of(
                    &self.convert_video,
                    &self.convert_video_size,
                    convert::Kind::Video,
                    default.video,
                ),
            },
            folder: self.convert_folder.clone(),
        }
    }

    /// Takes in what the conversion panel leaves. A choice that was not changed keeps its text,
    /// which a newer version may have written.
    pub fn keep_convert(&mut self, saved: &convert::Saved) {
        let before = self.convert_saved().choices;
        let now = saved.choices;
        for (text, before, now) in [
            (&mut self.convert_audio, before.audio, now.audio),
            (&mut self.convert_picture, before.picture, now.picture),
            (&mut self.convert_video, before.video, now.video),
        ] {
            if (before.format, before.quality) != (now.format, now.quality) {
                *text = choice_text(now);
            }
        }
        for (text, before, now) in [
            (&mut self.convert_picture_size, before.picture, now.picture),
            (&mut self.convert_video_size, before.video, now.video),
        ] {
            if before.size != now.size {
                *text = now.size.id();
            }
        }
        self.convert_folder.clone_from(&saved.folder);
    }

    /// Clamped slideshow interval duration (`1..=3600` seconds).
    pub fn slideshow_interval(&self) -> std::time::Duration {
        std::time::Duration::from_secs(u64::from(
            self.slideshow_interval_secs
                .clamp(SLIDESHOW_INTERVAL_MIN, SLIDESHOW_INTERVAL_MAX),
        ))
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

/// A temporary file of an interrupted save older than this is removed at start-up.
const STALE_TMP_AGE: std::time::Duration = std::time::Duration::from_secs(3600);

impl Settings {
    /// Loads `<dir>/settings.toml`, creating it with defaults when missing.
    /// An unreadable (invalid TOML) file is moved to `settings.toml.bad` and defaults are used.
    pub fn load(dir: &Path) -> Result<Settings> {
        Settings::load_with_language(dir, None)
    }

    /// Like [`Settings::load`]; when the file is missing or invalid, the created defaults use
    /// `language` (see [`Settings::for_language`]). An existing valid file is never changed.
    pub fn load_with_language(dir: &Path, language: Option<&str>) -> Result<Settings> {
        Settings::sweep_stale_tmp(dir);
        match std::fs::read_to_string(dir.join(SETTINGS_FILE)) {
            Ok(text) => {
                let (settings, invalid) = Settings::from_text(dir, &text, language);
                if invalid {
                    Settings::set_aside_invalid(dir);
                    settings.save(dir)?;
                }
                Ok(settings)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let s = Settings::for_language(language);
                s.save(dir)?;
                Ok(s)
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Reads `<dir>/settings.toml` without touching the disk, for runs that must not create or
    /// rewrite it (`--measure`, a launch that only forwards its file). A missing or unreadable
    /// file gives the defaults for `language`; the flag says the file is there but is not valid
    /// TOML, so the first real save can set it aside with [`Settings::set_aside_invalid`].
    pub fn load_without_writing(dir: &Path, language: Option<&str>) -> (Settings, bool) {
        match std::fs::read_to_string(dir.join(SETTINGS_FILE)) {
            Ok(text) => Settings::from_text(dir, &text, language),
            Err(e) => {
                if e.kind() != std::io::ErrorKind::NotFound {
                    log::warn!("cannot read the settings file in {}: {e}", dir.display());
                }
                (Settings::for_language(language), false)
            }
        }
    }

    /// Removes the temporary files of a save that was cut short by a crash or a power loss.
    pub fn sweep_stale_tmp(dir: &Path) {
        crate::common::util::sweep_stale_tmp(dir, STALE_TMP_AGE);
    }

    /// Moves an invalid settings file to `settings.toml.bad`, so the next save does not overwrite
    /// what the person may want to repair.
    pub fn set_aside_invalid(dir: &Path) {
        let _ = std::fs::rename(
            dir.join(SETTINGS_FILE),
            dir.join(format!("{SETTINGS_FILE}.bad")),
        );
    }

    /// The settings in the text of the file, and whether it was not valid TOML (defaults then).
    fn from_text(dir: &Path, text: &str, language: Option<&str>) -> (Settings, bool) {
        let path = dir.join(SETTINGS_FILE);
        match Settings::parse_lenient(text, language) {
            Ok((s, dropped)) => {
                if !dropped.is_empty() {
                    // The file is left as it is: a save writes those values back (see
                    // `Preserved`), so another version still finds them.
                    log::warn!(
                        "settings file {}: using defaults for {}",
                        path.display(),
                        dropped.join(", ")
                    );
                }
                (s, false)
            }
            Err(e) => {
                log::warn!("invalid settings file {}: {e}", path.display());
                (Settings::for_language(language), true)
            }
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
        let file: toml::Table = toml::from_str(text)?;
        if let Ok(mut settings) = toml::from_str::<Settings>(text) {
            // Everything parsed, but a key this version does not know (a newer version wrote it)
            // is still kept for the next save.
            if let Ok(toml::Value::Table(known)) = toml::Value::try_from(&settings) {
                for (key, value) in file {
                    if !known.contains_key(&key) {
                        settings.preserved.unknown.insert(key, value);
                    }
                }
            }
            return Ok((settings, Vec::new()));
        }
        let defaults = Settings::for_language(language);
        let Ok(toml::Value::Table(mut merged)) = toml::Value::try_from(&defaults) else {
            return Ok((defaults, file.keys().cloned().collect()));
        };
        let mut dropped = Vec::new();
        let mut preserved = Preserved::default();
        for (key, value) in file {
            let mut trial = merged.clone();
            trial.insert(key.clone(), value.clone());
            let Ok(parsed) = toml::Value::Table(trial.clone()).try_into::<Settings>() else {
                preserved
                    .dropped
                    .push((key.clone(), value, merged.get(&key).cloned()));
                dropped.push(key);
                continue;
            };
            // A key that does not come back when the settings are written is not one of ours.
            let known = matches!(
                toml::Value::try_from(&parsed),
                Ok(toml::Value::Table(t)) if t.contains_key(&key)
            );
            if known {
                merged = trial;
            } else {
                preserved.unknown.insert(key, value);
            }
        }
        let mut settings = toml::Value::Table(merged)
            .try_into::<Settings>()
            .unwrap_or(defaults);
        settings.preserved = preserved;
        Ok((settings, dropped))
    }

    /// The file text: the settings, plus what [`Preserved`] holds. Unknown keys go back as they
    /// were; a key whose value did not fit goes back raw unless the user changed it since.
    fn to_toml(&self) -> Result<String> {
        let err = |e: toml::ser::Error| CoreError::Settings(e.to_string());
        if self.preserved.is_empty() {
            return toml::to_string_pretty(self).map_err(err);
        }
        let toml::Value::Table(mut table) = toml::Value::try_from(self).map_err(err)? else {
            return toml::to_string_pretty(self).map_err(err);
        };
        for (key, raw) in &self.preserved.unknown {
            table.entry(key.clone()).or_insert_with(|| raw.clone());
        }
        for (key, raw, substituted) in &self.preserved.dropped {
            if table.get(key) == substituted.as_ref() {
                table.insert(key.clone(), raw.clone());
            }
        }
        toml::to_string_pretty(&table).map_err(err)
    }

    /// Writes `<dir>/settings.toml` atomically (temporary file, then rename).
    pub fn save(&self, dir: &Path) -> Result<()> {
        let text = self.to_toml()?;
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
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find_map(|v| parse_locale(&v))
        .unwrap_or_else(|| "en".to_string())
}

/// The primary language (two or three letters, lower case) of a locale value or language tag.
fn parse_locale(v: &str) -> Option<String> {
    let tag = ui_language::locale_tag(v)?;
    let lang = tag
        .split('-')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    ((lang.len() == 2 || lang.len() == 3) && lang.chars().all(|c| c.is_ascii_alphabetic()))
        .then_some(lang)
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
    Dirs {
        config_dir: dirs::config_dir().map_or(fallback, |d| d.join("Lanterna")),
        data_dir: crate::common::util::data_dir(),
    }
}

pub mod choices;
pub mod ui_language;

#[cfg(test)]
mod tests;
