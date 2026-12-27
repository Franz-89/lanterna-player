use std::path::Path;

use lanterna_core as lc;

use crate::mirror::mirror_enum;
use crate::sync::lock_unpoisoned;
use crate::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SubtitleMode {
    Auto,
    Always,
    Off,
}

mirror_enum!(lc::SubtitleMode, SubtitleMode; Auto, Always, Off);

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
        WindowGeometry {
            x: g.x,
            y: g.y,
            width: g.width,
            height: g.height,
            maximized: g.maximized,
        }
    }
}

impl From<WindowGeometry> for lc::WindowGeometry {
    fn from(g: WindowGeometry) -> Self {
        lc::WindowGeometry {
            x: g.x,
            y: g.y,
            width: g.width,
            height: g.height,
            maximized: g.maximized,
        }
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

mirror_enum!(lc::settings::WindowSize, WindowSize; Half, Original, Double, Custom);

/// Text subtitle size (mpv `sub-scale` 0.75, 1, 1.25, 1.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SubtitleSize {
    Small,
    Normal,
    Large,
    ExtraLarge,
}

mirror_enum!(lc::SubtitleSize, SubtitleSize; Small, Normal, Large, ExtraLarge);

/// How playback repeats: not at all, the current file, or the whole folder playlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Repeat {
    Off,
    File,
    Folder,
}

mirror_enum!(lc::Repeat, Repeat; Off, File, Folder);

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
    /// Send the audio as an encoded bitstream to a receiver (HDMI or S/PDIF), so the receiver decodes it and sets the volume.
    pub audio_passthrough: bool,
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
    /// Look for TVs without being asked. Off, only what the user does for casting searches.
    pub cast_auto_search: bool,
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
    /// Save complete generated and translated subtitles next to the video.
    pub save_subtitles_next_to_video: bool,
    /// What happens in an intro, recap, credits or preview chapter.
    pub skip_intro: SkipMode,
    /// The next episode starts by itself, after a countdown the user can cancel.
    pub auto_next_episode: bool,
    /// What the sleep timer does when it ends.
    pub sleep_action: SleepAction,
    /// Seconds each picture stays on screen during a slideshow (1..=3600).
    #[uniffi(default = 5)]
    pub slideshow_interval_secs: u32,
    /// What converting turns each kind of file into, as `format:quality`.
    #[uniffi(default = "mp3:high")]
    pub convert_audio: String,
    #[uniffi(default = "jpg:high")]
    pub convert_picture: String,
    #[uniffi(default = "mp4:high")]
    pub convert_video: String,
    /// The size converted pictures and videos get.
    #[uniffi(default = "original")]
    pub convert_picture_size: String,
    #[uniffi(default = "original")]
    pub convert_video_size: String,
    /// Where converted files go; `None` is beside their originals.
    #[uniffi(default = None)]
    pub convert_folder: Option<String>,
    /// The language the transcript of an audio file was last translated into; `None` before the first time.
    #[uniffi(default = None)]
    pub transcript_language: Option<String>,
}

/// The model that recognizes the speech: automatic, accurate (large) or fast (small).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SpeechModel {
    Auto,
    Accurate,
    Fast,
}

mirror_enum!(lc::speech::ModelChoice, SpeechModel; Auto, Accurate, Fast);

/// The local translation model: automatic (from this Mac's memory), Hy-MT3 1.8B (light) or Hy-MT3 7B (accurate).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TranslationChoice {
    Auto,
    Light,
    Accurate,
}

mirror_enum!(lc::speech::TranslationChoice, TranslationChoice; Auto, Light, Accurate);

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
            audio_passthrough: s.audio_passthrough,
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
            cast_auto_search: s.cast_auto_search,
            cast_known_tvs: s.cast_known_tvs.into_iter().map(Into::into).collect(),
            speech_model: s.speech_model.into(),
            speech_language: s.speech_language,
            speech_turbo_rtf: s.speech_turbo_rtf,
            translation_choice: s.translation_choice.into(),
            translate_auto: s.translate_auto,
            translate_never_ask: s.translate_never_ask,
            save_subtitles_next_to_video: s.save_subtitles_next_to_video,
            skip_intro: s.skip_intro.into(),
            auto_next_episode: s.auto_next_episode,
            sleep_action: s.sleep_action.into(),
            slideshow_interval_secs: s.slideshow_interval_secs,
            convert_audio: s.convert_audio,
            convert_picture: s.convert_picture,
            convert_video: s.convert_video,
            convert_picture_size: s.convert_picture_size,
            convert_video_size: s.convert_video_size,
            convert_folder: s.convert_folder.as_deref().map(path_string),
            transcript_language: s.transcript_language,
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
            audio_passthrough: self.audio_passthrough,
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
            cast_auto_search: self.cast_auto_search,
            cast_known_tvs: self.cast_known_tvs.into_iter().map(Into::into).collect(),
            speech_model: self.speech_model.into(),
            speech_language: self.speech_language,
            speech_turbo_rtf: self.speech_turbo_rtf,
            translation_choice: self.translation_choice.into(),
            translate_auto: self.translate_auto,
            translate_never_ask: self.translate_never_ask,
            save_subtitles_next_to_video: self.save_subtitles_next_to_video,
            skip_intro: self.skip_intro.into(),
            auto_next_episode: self.auto_next_episode,
            sleep_action: self.sleep_action.into(),
            slideshow_interval_secs: self.slideshow_interval_secs,
            convert_audio: self.convert_audio,
            convert_picture: self.convert_picture,
            convert_video: self.convert_video,
            convert_picture_size: self.convert_picture_size,
            convert_video_size: self.convert_video_size,
            convert_folder: self.convert_folder.map(std::path::PathBuf::from),
            transcript_language: self.transcript_language,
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
    lock_unpoisoned(&LAST_CORE).clone().unwrap_or_default()
}

pub(crate) fn remember_core_settings(settings: &lc::Settings) {
    *lock_unpoisoned(&LAST_CORE) = Some(settings.clone());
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
        Dirs {
            config_dir: path_string(&d.config_dir),
            data_dir: path_string(&d.data_dir),
        }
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
