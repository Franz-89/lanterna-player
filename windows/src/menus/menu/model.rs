//! The data the context menu is built from, and the actions it can return.

use crate::panels::settings::preferences::AbLoop;
use crate::strings::{self, Key};
use lanterna_core::media::sleep::{SleepAction, SleepSetting};
use lanterna_core::{
    FilePrefs, ImageViewState, MediaProfile, ProjectionOverride, Repeat, SubtitleSize,
};
use std::path::PathBuf;
use std::time::Instant;

/// Display aspect ratios the menu offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Aspect {
    #[default]
    Auto,
    Wide16x9,
    Standard4x3,
    Cinema21x9,
    Square,
}

impl Aspect {
    pub const ALL: [Aspect; 5] = [
        Aspect::Auto,
        Aspect::Wide16x9,
        Aspect::Standard4x3,
        Aspect::Cinema21x9,
        Aspect::Square,
    ];

    /// Width / height to force, `None` for the file's own.
    pub fn ratio(self) -> Option<f64> {
        match self {
            Aspect::Auto => None,
            Aspect::Wide16x9 => Some(16.0 / 9.0),
            Aspect::Standard4x3 => Some(4.0 / 3.0),
            Aspect::Cinema21x9 => Some(21.0 / 9.0),
            Aspect::Square => Some(1.0),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Aspect::Auto => strings::aspect_auto(),
            Aspect::Wide16x9 => strings::text(strings::Key::AspectWide16x9),
            Aspect::Standard4x3 => strings::text(strings::Key::AspectStandard4x3),
            Aspect::Cinema21x9 => strings::text(strings::Key::AspectCinema21x9),
            Aspect::Square => strings::text(strings::Key::AspectSquare),
        }
    }
}

/// Speeds and rotations offered by the menu (the core owns the lists).
pub use lanterna_core::media::commands::{ROTATIONS, SPEEDS};

/// What choosing an entry does.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Audio(i64),
    /// `None` turns subtitles off.
    Subtitle(Option<i64>),
    SecondarySubtitle(Option<i64>),
    SecondaryDelay(Option<i64>),
    SecondaryPosition(u8),
    ShowOriginalSubtitle(i64),
    SubtitleSync,
    UndoSubtitleSync,
    LoadSubtitles,
    DelayValue,
    SubtitleDelay(i64),
    ResetSubtitleDelay,
    ResetAudioDelay,
    SubtitleSize(SubtitleSize),
    ToggleSubtitleBackground,
    /// Start generating subtitles, or stop the download or the generation that is running.
    SpeechToggle,
    /// The language of the speech to recognize; `None` detects it.
    SpokenLanguage(Option<String>),
    /// Translate the selected subtitles, or stop the translation (or its download) that runs.
    TranslateToggle,
    Repeat(Repeat),
    RepeatAb,
    PreviousFile,
    NextFile,
    ToggleSlideshow,
    ToggleMotion,
    /// 3D model: back to the first view.
    ModelReset,
    /// 3D model: the slow turntable.
    ToggleTurntable,
    /// 3D model: the edges instead of the faces.
    ToggleWireframe,
    SlideshowInterval(u32),
    ImageFit,
    ImageActualSize,
    ImageZoomIn,
    ImageZoomOut,
    ToggleShuffle,
    OpenPlaylist,
    OutputDevice(Option<String>),
    ToggleClearerDialogue,
    Speed(f64),
    Aspect(Aspect),
    ToggleFillScreen,
    Rotate(u32),
    /// Convert a log recording to Rec.709 (or stop).
    LogColors(lanterna_core::media::log_video::LogColors),
    /// Pick a `.cube` file for the log conversion.
    LoadLut,
    /// The 360 mode of the current file: `None` follows the file's metadata.
    Projection(Option<ProjectionOverride>),
    ResetView,
    /// Level the horizon of Insta360 videos with the camera's motion data.
    ToggleLevelHorizon,
    ToggleTopmost,
    TogglePip,
    OpenFile,
    OpenAddress,
    ShowStatistics,
    ShowImageInfo,
    PhoneRemote,
    VolumePassthrough,
    OpenRecent(PathBuf),
    ClearRecent,
    OpenSettings,
    Screenshot,
    OpenAbout,
    /// Start casting to the TV with this id.
    CastTo(u64),
    CastStop,
    CastSearch,
    /// Keep the look of ASS subtitles while casting (they are printed into the video).
    ToggleKeepSubStyle,
    /// Set the sleep timer.
    SleepSetting(SleepSetting),
    /// What the sleep timer does when it ends.
    SleepAction(SleepAction),
    /// Mark the start of the series intro at the position.
    MarkIntroStart,
    /// Mark its end at the position and look for it in the other episodes.
    MarkIntroEnd,
    /// Forget the intro of the series.
    ClearIntro,
    /// Jump to chapter at `index` of the file loaded at `load`.
    Chapter {
        load: Instant,
        index: usize,
    },
}

/// The intro marking, for its submenu.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct IntroMenu {
    /// The open file can be marked (a local video with an audio track).
    pub can_mark: bool,
    /// Where the intro start was marked in this file, seconds.
    pub start_at: Option<f64>,
    /// The series has a mark, or one is being made.
    pub has_mark: bool,
}

/// The sleep timer, for its submenu.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SleepMenu {
    pub setting: SleepSetting,
    /// Whole minutes left of a timer set in minutes.
    pub minutes_left: Option<u32>,
    pub action: SleepAction,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrackItem {
    pub id: i64,
    pub label: String,
}

/// A TV in the cast list.
#[derive(Debug, Clone, PartialEq)]
pub struct CastDeviceItem {
    pub id: u64,
    pub name: String,
    /// Shown after the name; empty when the model adds nothing.
    pub model: String,
}

/// What the cast list needs to know.
#[derive(Debug, Clone, Default)]
pub struct CastMenu {
    pub devices: Vec<CastDeviceItem>,
    /// The window is a remote control for a TV.
    pub casting: bool,
    pub searching: bool,
}

/// The "keep the subtitle style" entry of the Subtitles submenu.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SubStyleMenu {
    /// The selected subtitles are ASS/SSA and a TV is (or can be) cast to: the entry is shown.
    pub shown: bool,
    /// The choice, kept for the session.
    pub on: bool,
    /// No video encoder exists on this PC: the entry is greyed and says so.
    pub no_encoder: bool,
}

/// Where the generated subtitles are, for the Subtitles submenu.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SpeechMenu {
    pub run: SpeechRun,
    /// ISO 639-1 code the user fixed; `None` detects it.
    pub language: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SpeechRun {
    /// Nothing runs; `can_start` says whether the file allows it.
    #[default]
    Idle,
    /// The files are downloading; the percent of the whole download.
    Downloading(u8),
    /// Generating; the percent of the file covered.
    Generating(u8),
}

/// The translation of the subtitles, for the Subtitles submenu.
#[derive(Debug, Clone, PartialEq)]
pub struct TranslateMenu {
    pub run: TranslateRun,
    /// The target language, in the user's language.
    pub language: String,
    pub avail: crate::speech::logic::TranslateAvail,
}

impl Default for TranslateMenu {
    fn default() -> Self {
        TranslateMenu {
            run: TranslateRun::Idle,
            language: String::new(),
            avail: crate::speech::logic::TranslateAvail::NoSubtitle,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TranslateRun {
    #[default]
    Idle,
    /// The translation model is downloading; the percent of the whole download.
    Downloading(u8),
    /// Translating; the percent of the file covered.
    Translating(u8),
}

/// Everything the menu needs to know about the player.
#[derive(Debug, Clone, Default)]
pub struct MenuState {
    pub has_media: bool,
    pub loading: bool,
    pub profile: MediaProfile,
    pub audio: Vec<TrackItem>,
    pub audio_current: Option<i64>,
    pub subtitles: Vec<TrackItem>,
    pub subtitle_current: Option<i64>,
    pub secondary: SecondaryMenu,
    pub subtitle_sync: SyncMenu,
    pub speed: f64,
    pub aspect: Aspect,
    /// The manual 360 choice for the current file (`None`: automatic).
    pub projection: Option<ProjectionOverride>,
    /// The video is being shown as a sphere.
    pub is_360: bool,
    /// The setting that levels the horizon of Insta360 videos.
    pub level_horizon: bool,
    /// The current video carries the motion data that levels it.
    pub can_level: bool,
    pub topmost: bool,
    pub pip: bool,
    pub remote_on: bool,
    pub cast: CastMenu,
    pub sub_style: SubStyleMenu,
    pub prefs: FilePrefs,
    /// The log conversion of the current file.
    pub log_colors: lanterna_core::media::log_video::LogColors,
    pub subtitle_size: SubtitleSize,
    pub subtitle_background: bool,
    pub repeat: Repeat,
    pub ab_loop: AbLoop,
    pub can_repeat_ab: bool,
    pub playlist_count: usize,
    pub shuffled: bool,
    pub fill_screen: bool,
    pub audio_passthrough: bool,
    pub audio_devices: Vec<AudioDevice>,
    pub audio_device: Option<String>,
    pub clearer_dialogue: bool,
    pub recent: Vec<PathBuf>,
    pub remember_recent: bool,
    pub speech: SpeechMenu,
    pub translate: TranslateMenu,
    pub sleep: SleepMenu,
    pub intro: IntroMenu,
    pub has_previous: bool,
    pub has_next: bool,
    pub slideshow: bool,
    pub slideshow_interval_secs: u32,
    /// The picture has a clip to play.
    pub can_motion: bool,
    /// The clip is playing.
    pub motion: bool,
    /// A 3D model is drawn as edges.
    pub model_wireframe: bool,
    /// A 3D model turns by itself.
    pub model_turntable: bool,
    pub image_view: Option<ImageViewState>,
    pub loaded_at: Option<Instant>,
    pub chapters: Vec<(usize, String, f64)>,
    pub chapter_current: Option<usize>,
    /// A local file with an audio stream, not being cast: subtitles can be generated for it.
    pub can_generate: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SecondaryMenu {
    pub current: Option<i64>,
    pub original: Option<i64>,
    pub delay: f64,
    pub position: Option<u8>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SyncMenu {
    pub enabled: bool,
    pub progress: Option<u8>,
    pub undo: bool,
}

#[derive(Debug, Clone)]
pub struct AudioDevice {
    pub name: String,
    pub description: String,
}

pub const SUBTITLE_SIZES: [(SubtitleSize, Key); 4] = [
    (SubtitleSize::Small, Key::SubtitleSmall),
    (SubtitleSize::Normal, Key::SubtitleNormal),
    (SubtitleSize::Large, Key::SubtitleLarge),
    (SubtitleSize::ExtraLarge, Key::SubtitleExtraLarge),
];

pub const REPEAT_MODES: [(Repeat, Key); 3] = [
    (Repeat::Off, Key::RepeatOff),
    (Repeat::File, Key::RepeatFile),
    (Repeat::Folder, Key::RepeatFolder),
];

pub fn repeat_label(repeat: Repeat) -> &'static str {
    strings::text(match repeat {
        Repeat::Off => Key::RepeatOff,
        Repeat::File => Key::RepeatFile,
        Repeat::Folder => Key::RepeatFolder,
    })
}
