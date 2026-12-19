use std::path::Path;

use lanterna_core as lc;

use crate::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SubtitleMode {
    Auto,
    Always,
    Off,
}

impl From<lc::SubtitleMode> for SubtitleMode {
    fn from(m: lc::SubtitleMode) -> Self {
        match m {
            lc::SubtitleMode::Auto => SubtitleMode::Auto,
            lc::SubtitleMode::Always => SubtitleMode::Always,
            lc::SubtitleMode::Off => SubtitleMode::Off,
        }
    }
}

impl From<SubtitleMode> for lc::SubtitleMode {
    fn from(m: SubtitleMode) -> Self {
        match m {
            SubtitleMode::Auto => lc::SubtitleMode::Auto,
            SubtitleMode::Always => lc::SubtitleMode::Always,
            SubtitleMode::Off => lc::SubtitleMode::Off,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct WindowGeometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

impl From<lc::WindowGeometry> for WindowGeometry {
    fn from(g: lc::WindowGeometry) -> Self {
        WindowGeometry { x: g.x, y: g.y, width: g.width, height: g.height, maximized: g.maximized }
    }
}

impl From<WindowGeometry> for lc::WindowGeometry {
    fn from(g: WindowGeometry) -> Self {
        lc::WindowGeometry { x: g.x, y: g.y, width: g.width, height: g.height, maximized: g.maximized }
    }
}

/// How the window is sized when opening a video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum WindowSize {
    Half,
    Original,
    Double,
    Custom,
}

impl From<lc::settings::WindowSize> for WindowSize {
    fn from(w: lc::settings::WindowSize) -> Self {
        use lc::settings::WindowSize as W;
        match w {
            W::Half => WindowSize::Half,
            W::Original => WindowSize::Original,
            W::Double => WindowSize::Double,
            W::Custom => WindowSize::Custom,
        }
    }
}

impl From<WindowSize> for lc::settings::WindowSize {
    fn from(w: WindowSize) -> Self {
        use lc::settings::WindowSize as W;
        match w {
            WindowSize::Half => W::Half,
            WindowSize::Original => W::Original,
            WindowSize::Double => W::Double,
            WindowSize::Custom => W::Custom,
        }
    }
}

/// Text subtitle size (mpv `sub-scale` 0.75, 1, 1.25, 1.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SubtitleSize {
    Small,
    Normal,
    Large,
    ExtraLarge,
}

impl From<lc::SubtitleSize> for SubtitleSize {
    fn from(s: lc::SubtitleSize) -> Self {
        match s {
            lc::SubtitleSize::Small => SubtitleSize::Small,
            lc::SubtitleSize::Normal => SubtitleSize::Normal,
            lc::SubtitleSize::Large => SubtitleSize::Large,
            lc::SubtitleSize::ExtraLarge => SubtitleSize::ExtraLarge,
        }
    }
}

impl From<SubtitleSize> for lc::SubtitleSize {
    fn from(s: SubtitleSize) -> Self {
        match s {
            SubtitleSize::Small => lc::SubtitleSize::Small,
            SubtitleSize::Normal => lc::SubtitleSize::Normal,
            SubtitleSize::Large => lc::SubtitleSize::Large,
            SubtitleSize::ExtraLarge => lc::SubtitleSize::ExtraLarge,
        }
    }
}

/// How playback repeats: not at all, the current file, or the whole folder playlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Repeat {
    Off,
    File,
    Folder,
}

impl From<Repeat> for lc::Repeat {
    fn from(r: Repeat) -> Self {
        match r {
            Repeat::Off => lc::Repeat::Off,
            Repeat::File => lc::Repeat::File,
            Repeat::Folder => lc::Repeat::Folder,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Settings {
    pub audio_languages: Vec<String>,
    pub subtitle_languages: Vec<String>,
    pub subtitle_mode: SubtitleMode,
    pub subtitle_scale: SubtitleSize,
    /// Dark box behind text subtitles.
    pub subtitle_background: bool,
    pub volume: u32,
    pub remember_position: bool,
    /// Keep the list of recent files (empty start screen, File menu).
    pub remember_recent: bool,
    /// Compress the dynamics and lift the centre channel so speech is easier to follow.
    pub clearer_dialogue: bool,
    /// mpv name of the audio output device; `None` follows the system default.
    pub audio_device: Option<String>,
    pub hardware_decoding: bool,
    pub seek_step_secs: u32,
    pub volume_step: u32,
    /// Automatic updates: `None` follows the installer's choice (or defaults to enabled).
    pub auto_update: Option<bool>,
    /// Interface language code; `None` until chosen in the app.
    pub ui_language: Option<String>,
    pub window_size: WindowSize,
    pub window: Option<WindowGeometry>,
    /// Level the horizon of Insta360 360 videos with the camera's motion data.
    pub level_horizon: bool,
    /// Quality of the video sent to a TV when it has to be converted.
    pub cast_quality: CastQuality,
    /// TVs found before, most recent first (probed directly when the TV does not answer the search).
    pub cast_known_tvs: Vec<KnownTv>,
    /// Which speech model generates subtitles.
    pub speech_model: SpeechModel,
    /// ISO 639-1 code of the language the speech is in; `None` lets whisper detect it.
    pub speech_language: Option<String>,
    /// Speed of the accurate model on this Mac, in times real time (measured once).
    pub speech_turbo_rtf: Option<f64>,
    /// Which local model translates subtitles: automatic (from this Mac's memory), light or accurate.
    pub translation_choice: TranslationChoice,
    /// Translate subtitles by themselves when they are in another language than the one wanted.
    pub translate_auto: bool,
    /// The user asked not to be offered the automatic translation again.
    pub translate_never_ask: bool,
}

/// The model that recognizes the speech: automatic, accurate (large) or fast (small).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SpeechModel {
    Auto,
    Accurate,
    Fast,
}

impl From<lc::speech::ModelChoice> for SpeechModel {
    fn from(m: lc::speech::ModelChoice) -> Self {
        match m {
            lc::speech::ModelChoice::Auto => SpeechModel::Auto,
            lc::speech::ModelChoice::Accurate => SpeechModel::Accurate,
            lc::speech::ModelChoice::Fast => SpeechModel::Fast,
        }
    }
}

impl From<SpeechModel> for lc::speech::ModelChoice {
    fn from(m: SpeechModel) -> Self {
        match m {
            SpeechModel::Auto => lc::speech::ModelChoice::Auto,
            SpeechModel::Accurate => lc::speech::ModelChoice::Accurate,
            SpeechModel::Fast => lc::speech::ModelChoice::Fast,
        }
    }
}

/// The local translation model: automatic (from this Mac's memory), Hy-MT3 1.8B (light) or Hy-MT3 7B (accurate).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TranslationChoice {
    Auto,
    Light,
    Accurate,
}

impl From<lc::speech::TranslationChoice> for TranslationChoice {
    fn from(c: lc::speech::TranslationChoice) -> Self {
        match c {
            lc::speech::TranslationChoice::Auto => TranslationChoice::Auto,
            lc::speech::TranslationChoice::Light => TranslationChoice::Light,
            lc::speech::TranslationChoice::Accurate => TranslationChoice::Accurate,
        }
    }
}

impl From<TranslationChoice> for lc::speech::TranslationChoice {
    fn from(c: TranslationChoice) -> Self {
        match c {
            TranslationChoice::Auto => lc::speech::TranslationChoice::Auto,
            TranslationChoice::Light => lc::speech::TranslationChoice::Light,
            TranslationChoice::Accurate => lc::speech::TranslationChoice::Accurate,
        }
    }
}

impl From<lc::Settings> for Settings {
    fn from(s: lc::Settings) -> Self {
        Settings {
            audio_languages: s.audio_languages,
            subtitle_languages: s.subtitle_languages,
            subtitle_mode: s.subtitle_mode.into(),
            subtitle_scale: s.subtitle_scale.into(),
            subtitle_background: s.subtitle_background,
            volume: s.volume,
            remember_position: s.remember_position,
            remember_recent: s.remember_recent,
            clearer_dialogue: s.clearer_dialogue,
            audio_device: s.audio_device,
            hardware_decoding: s.hardware_decoding,
            seek_step_secs: s.seek_step_secs,
            volume_step: s.volume_step,
            auto_update: s.auto_update,
            ui_language: s.ui_language,
            window_size: s.window_size.into(),
            window: s.window.map(Into::into),
            level_horizon: s.level_horizon,
            cast_quality: s.cast_quality.into(),
            cast_known_tvs: s.cast_known_tvs.into_iter().map(Into::into).collect(),
            speech_model: s.speech_model.into(),
            speech_language: s.speech_language,
            speech_turbo_rtf: s.speech_turbo_rtf,
            translation_choice: s.translation_choice.into(),
            translate_auto: s.translate_auto,
            translate_never_ask: s.translate_never_ask,
        }
    }
}

impl Settings {
    /// The core settings with the fields this mirror carries replaced and every other field taken from
    /// `base`, so a setting the Mac app does not show (cast quality, speech, translation...) is never reset.
    // Every core field is mirrored now; `base` keeps a field the core adds later from being reset.
    #[allow(clippy::needless_update, unused_variables)]
    pub(crate) fn overlay(self, base: lc::Settings) -> lc::Settings {
        lc::Settings {
            audio_languages: self.audio_languages,
            subtitle_languages: self.subtitle_languages,
            subtitle_mode: self.subtitle_mode.into(),
            subtitle_scale: self.subtitle_scale.into(),
            subtitle_background: self.subtitle_background,
            volume: self.volume,
            remember_position: self.remember_position,
            remember_recent: self.remember_recent,
            clearer_dialogue: self.clearer_dialogue,
            audio_device: self.audio_device,
            hardware_decoding: self.hardware_decoding,
            seek_step_secs: self.seek_step_secs,
            volume_step: self.volume_step,
            auto_update: self.auto_update,
            ui_language: self.ui_language,
            window_size: self.window_size.into(),
            window: self.window.map(Into::into),
            level_horizon: self.level_horizon,
            cast_quality: self.cast_quality.into(),
            cast_known_tvs: self.cast_known_tvs.into_iter().map(Into::into).collect(),
            speech_model: self.speech_model.into(),
            speech_language: self.speech_language,
            speech_turbo_rtf: self.speech_turbo_rtf,
            translation_choice: self.translation_choice.into(),
            translate_auto: self.translate_auto,
            translate_never_ask: self.translate_never_ask,
            ..base
        }
    }

    /// Converts for the player: the fields the app does not mirror keep the value last loaded or saved.
    pub(crate) fn into_core(self) -> lc::Settings {
        self.overlay(last_core_settings())
    }
}

/// The core settings as last loaded or saved by this process: the base the mirrored fields are laid over.
pub(crate) static LAST_CORE: std::sync::Mutex<Option<lc::Settings>> = std::sync::Mutex::new(None);

pub(crate) fn last_core_settings() -> lc::Settings {
    LAST_CORE.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

pub(crate) fn remember_core_settings(settings: &lc::Settings) {
    *LAST_CORE.lock().unwrap_or_else(|e| e.into_inner()) = Some(settings.clone());
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Dirs {
    pub config_dir: String,
    pub data_dir: String,
}

pub(crate) fn path_string(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

impl From<lc::Dirs> for Dirs {
    fn from(d: lc::Dirs) -> Self {
        Dirs { config_dir: path_string(&d.config_dir), data_dir: path_string(&d.data_dir) }
    }
}

/// The per-file playback preferences the Mac menus show: the delays remembered for the current file.
#[derive(Debug, Clone, Copy, Default, PartialEq, uniffi::Record)]
pub struct FilePrefs {
    /// Subtitle delay in seconds; `None` when none is set for the file.
    pub sub_delay: Option<f64>,
    /// Audio delay in seconds; `None` when none is set for the file.
    pub audio_delay: Option<f64>,
    /// Rotation added to the file's own, in clockwise degrees (0, 90, 180 or 270); `None` when none is set.
    pub rotation: Option<u32>,
}
