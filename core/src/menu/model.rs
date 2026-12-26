//! The data a menu is built from, its entries and what choosing one does.

use std::path::PathBuf;

use super::MenuFacts;
use crate::input::Chord;
use crate::media::log_video::LogColors;
use crate::media::sleep::{SleepAction, SleepSetting};
use crate::model3d::ModelLayer;
use crate::subtitles::source::TranslateAvail;
use crate::{AbLoop, ImageViewState, ProjectionOverride, Repeat, StereoLayout, SubtitleSize};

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

    /// The name of its label in the translation files.
    pub const fn label_id(self) -> &'static str {
        match self {
            Aspect::Auto => "aspect_auto",
            Aspect::Wide16x9 => "aspect_wide_16x9",
            Aspect::Standard4x3 => "aspect_standard_4x3",
            Aspect::Cinema21x9 => "aspect_cinema_21x9",
            Aspect::Square => "aspect_square",
        }
    }
}

/// The sizes of the subtitle text the menu and the settings offer, with the names of their labels.
pub const SUBTITLE_SIZES: [(SubtitleSize, &str); 4] = [
    (SubtitleSize::Small, "subtitle_small"),
    (SubtitleSize::Normal, "subtitle_normal"),
    (SubtitleSize::Large, "subtitle_large"),
    (SubtitleSize::ExtraLarge, "subtitle_extra_large"),
];

/// The repeat modes, in display order, with the names of their labels.
pub const REPEAT_MODES: [(Repeat, &str); 3] = [
    (Repeat::Off, "repeat_off"),
    (Repeat::File, "repeat_file"),
    (Repeat::Folder, "repeat_folder"),
];

/// The 360 modes, in display order, with the names of their labels. `None` follows the file.
pub const PROJECTIONS: [(Option<ProjectionOverride>, &str); 4] = {
    let stereo = StereoLayout::Mono;
    [
        (None, "projection_auto"),
        (
            Some(ProjectionOverride::Equirectangular { stereo }),
            "projection_on",
        ),
        (
            Some(ProjectionOverride::Equirectangular180 { stereo }),
            "projection_on_180",
        ),
        (Some(ProjectionOverride::Flat), "projection_off"),
    ]
};

/// What choosing an entry does.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Audio(i64),
    /// `None` turns subtitles off.
    Subtitle(Option<i64>),
    LoadSubtitles,
    /// The second subtitle; `None` turns it off.
    SecondarySubtitle(Option<i64>),
    /// Shows or hides the original of a translation as the second subtitle.
    ShowOriginalSubtitle(i64),
    /// Moves the delay of the second subtitle by this many milliseconds; `None` sets it back to 0.
    SecondaryDelay(Option<i64>),
    /// The position of the second subtitle, in percent of the height of the picture.
    SecondaryPosition(u8),
    /// Aligns the subtitles with the sound, or cancels the run that does.
    SubtitleSync,
    UndoSubtitleSync,
    /// A line that only shows a value: never run.
    DelayValue,
    SubtitleDelay(i64),
    ResetSubtitleDelay,
    ResetAudioDelay,
    SubtitleSize(SubtitleSize),
    ToggleSubtitleBackground,
    /// Keeps the look of ASS subtitles while casting (they are printed into the video).
    ToggleKeepSubStyle,
    /// Starts generating subtitles, or stops the download or the generation that is running.
    SpeechToggle,
    /// The language of the speech to recognize; `None` detects it.
    SpokenLanguage(Option<String>),
    /// The language to translate the transcript into (`transcript::controller::Input::Translate`).
    TranscriptLanguage(String),
    /// Translates the selected subtitles, or stops the translation (or its download) that runs.
    TranslateToggle,
    /// Opens or closes the transcript panel.
    ToggleTranscript,
    /// `None` follows the default output of the system.
    OutputDevice(Option<String>),
    ToggleClearerDialogue,
    /// The line that says the receiver has the volume: never run.
    VolumePassthrough,
    Speed(f64),
    Repeat(Repeat),
    RepeatAb,
    ToggleShuffle,
    OpenPlaylist,
    /// Jumps to the chapter with this index.
    Chapter(usize),
    MarkIntroStart,
    MarkIntroEnd,
    /// Forgets the intro of the series.
    ClearIntro,
    SleepSetting(SleepSetting),
    SleepAction(SleepAction),
    PhoneRemote,
    PreviousFile,
    NextFile,
    ToggleSlideshow,
    ToggleMotion,
    /// Seconds each picture stays in a slideshow.
    SlideshowInterval(u32),
    ImageFit,
    ImageActualSize,
    ImageZoomIn,
    ImageZoomOut,
    ShowStatistics,
    ShowImageInfo,
    EditPicture,
    /// 3D models: back to the first view.
    ModelResetView,
    /// 3D models: the model turns by itself.
    ToggleTurntable,
    /// 3D models: the edges instead of the faces.
    ToggleWireframe,
    /// 3D models: a layer of the look (colour, relief, metal, glow, shadows) on or off.
    ToggleModelLayer(ModelLayer),
    Aspect(Aspect),
    ToggleFillScreen,
    Rotate(u32),
    /// Converts a log recording to Rec.709 (or stops).
    LogColors(LogColors),
    /// Picks a `.cube` file for the log conversion.
    LoadLut,
    /// The 360 mode of the file: `None` follows its metadata.
    Projection(Option<ProjectionOverride>),
    ResetView,
    /// Levels the horizon of Insta360 videos with the motion data of the camera.
    ToggleLevelHorizon,
    Screenshot,
    ToggleTopmost,
    TogglePip,
    /// Starts casting to the TV with this id.
    CastTo(u64),
    CastStop,
    CastSearch,
    OpenFile,
    OpenAddress,
    OpenRecent(PathBuf),
    ClearRecent,
    /// Opens the panel that converts files.
    Convert,
    OpenSettings,
    OpenAbout,
}

/// How an entry shows its state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    /// It has none.
    Plain,
    /// On or off by itself.
    Check,
    /// One of several choices.
    Radio,
}

/// A line of a menu.
#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    Item {
        action: Action,
        label: String,
        /// Said after the label: when a chapter starts, the model of a TV.
        detail: Option<String>,
        /// The keys that do the same.
        keys: Vec<Chord>,
        kind: ItemKind,
        checked: bool,
        enabled: bool,
    },
    Submenu {
        label: String,
        keys: Vec<Chord>,
        enabled: bool,
        items: Vec<Entry>,
    },
    Separator,
}

impl Entry {
    /// A radio entry that can be chosen.
    pub(super) fn radio(action: Action, label: String, checked: bool) -> Entry {
        Entry::Item {
            action,
            label,
            detail: None,
            keys: Vec::new(),
            kind: ItemKind::Radio,
            checked,
            enabled: true,
        }
    }

    pub(super) fn plain(action: Action, label: String, enabled: bool) -> Entry {
        Entry::Item {
            action,
            label,
            detail: None,
            keys: Vec::new(),
            kind: ItemKind::Plain,
            checked: false,
            enabled,
        }
    }

    pub(super) fn check(action: Action, label: String, checked: bool, enabled: bool) -> Entry {
        Entry::Item {
            action,
            label,
            detail: None,
            keys: Vec::new(),
            kind: ItemKind::Check,
            checked,
            enabled,
        }
    }

    pub(super) fn submenu(label: String, enabled: bool, items: Vec<Entry>) -> Entry {
        Entry::Submenu {
            label,
            keys: Vec::new(),
            enabled,
            items,
        }
    }

    pub(super) fn with_keys(mut self, chords: Vec<Chord>) -> Entry {
        match &mut self {
            Entry::Item { keys, .. } | Entry::Submenu { keys, .. } => *keys = chords,
            Entry::Separator => {}
        }
        self
    }

    pub(super) fn with_detail(mut self, text: String) -> Entry {
        if let Entry::Item { detail, .. } = &mut self {
            *detail = Some(text);
        }
        self
    }

    /// The same entry, on or off.
    pub(super) fn when(mut self, on: bool) -> Entry {
        if let Entry::Item { enabled, .. } | Entry::Submenu { enabled, .. } = &mut self {
            *enabled = on;
        }
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrackItem {
    pub id: i64,
    pub label: String,
}

/// A chapter of the open file.
#[derive(Debug, Clone, PartialEq)]
pub struct ChapterItem {
    pub title: String,
    /// Seconds.
    pub start: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AudioDevice {
    pub name: String,
    pub description: String,
}

/// A file or an address of the recent list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentItem {
    pub path: PathBuf,
    pub title: String,
}

/// The second subtitle.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SecondaryMenu {
    pub current: Option<i64>,
    /// The original of the translation on screen.
    pub original: Option<i64>,
    /// Seconds.
    pub delay: f64,
    /// Percent of the height; `None` is the default.
    pub position: Option<u8>,
}

/// The alignment of the subtitles with the sound.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyncMenu {
    pub enabled: bool,
    /// The percent of the run that is going.
    pub progress: Option<u8>,
    /// An aligned copy is in use: the original can come back.
    pub undo: bool,
}

/// The intro marking.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct IntroMenu {
    /// The open file can be marked (a local video with an audio track).
    pub can_mark: bool,
    /// Where the intro start was marked in this file, seconds.
    pub start_at: Option<f64>,
    /// The series has a mark, or one is being made.
    pub has_mark: bool,
}

/// The sleep timer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SleepMenu {
    pub setting: SleepSetting,
    /// Whole minutes left of a timer set in minutes.
    pub minutes_left: Option<u32>,
    pub action: SleepAction,
    /// The system lets the app suspend the computer, or shut it down.
    pub can_suspend: bool,
    pub can_shutdown: bool,
}

impl Default for SleepMenu {
    fn default() -> Self {
        SleepMenu {
            setting: SleepSetting::default(),
            minutes_left: None,
            action: SleepAction::default(),
            can_suspend: true,
            can_shutdown: true,
        }
    }
}

/// A TV in the cast list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastDeviceItem {
    pub id: u64,
    pub name: String,
    /// Shown after the name; empty when the model adds nothing.
    pub model: String,
}

/// The list of TVs. Whether one plays the file is [`MenuFacts::casting`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CastMenu {
    pub devices: Vec<CastDeviceItem>,
    pub casting: bool,
    pub searching: bool,
    /// No search ran since the launch, so an empty list does not mean that there is no TV.
    pub never_searched: bool,
}

/// The entry that keeps the style of the subtitles while casting.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SubStyleMenu {
    /// The selected subtitles are ASS/SSA and a TV is (or can be) cast to: the entry is shown.
    pub shown: bool,
    pub on: bool,
    /// No video encoder exists here: the entry is greyed and says so.
    pub no_encoder: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SpeechRun {
    #[default]
    Idle,
    /// The files are downloading; the percent of the whole download.
    Downloading(u8),
    /// Generating; the percent of the file covered.
    Generating(u8),
}

/// The generated subtitles.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpeechMenu {
    pub run: SpeechRun,
    /// ISO 639-1 code the user fixed; `None` detects it.
    pub language: Option<String>,
    /// Subtitles can be generated for the open file.
    pub can_generate: bool,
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

/// The translation of the subtitles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslateMenu {
    pub run: TranslateRun,
    /// The target language, in the language of the interface.
    pub language: String,
    pub avail: TranslateAvail,
}

impl Default for TranslateMenu {
    fn default() -> Self {
        TranslateMenu {
            run: TranslateRun::Idle,
            language: String::new(),
            avail: TranslateAvail::NoSubtitle,
        }
    }
}

/// Everything the menus show.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MenuState {
    pub facts: MenuFacts,
    pub audio: Vec<TrackItem>,
    pub audio_current: Option<i64>,
    /// Seconds.
    pub audio_delay: f64,
    pub audio_devices: Vec<AudioDevice>,
    /// The saved output device; `None` is the default of the system.
    pub audio_device: Option<String>,
    pub clearer_dialogue: bool,
    pub subtitles: Vec<TrackItem>,
    pub subtitle_current: Option<i64>,
    /// Seconds.
    pub subtitle_delay: f64,
    pub subtitle_size: SubtitleSize,
    pub subtitle_background: bool,
    pub secondary: SecondaryMenu,
    pub subtitle_sync: SyncMenu,
    pub sub_style: SubStyleMenu,
    pub speech: SpeechMenu,
    pub translate: TranslateMenu,
    pub speed: f64,
    pub repeat: Repeat,
    pub ab_loop: AbLoop,
    pub shuffled: bool,
    /// Empty until the file is loaded.
    pub chapters: Vec<ChapterItem>,
    pub chapter_current: Option<usize>,
    pub intro: IntroMenu,
    pub sleep: SleepMenu,
    pub remote_on: bool,
    pub motion: bool,
    pub slideshow_interval_secs: u32,
    pub image_view: Option<ImageViewState>,
    pub aspect: Aspect,
    pub fill_screen: bool,
    /// Degrees clockwise the user added.
    pub rotation: u32,
    pub log_colors: LogColors,
    /// The 360 mode chosen for the file (`None`: automatic).
    pub projection: Option<ProjectionOverride>,
    /// The setting that levels the horizon of Insta360 videos.
    pub level_horizon: bool,
    pub topmost: bool,
    pub cast: CastMenu,
    pub recent: Vec<RecentItem>,
    pub remember_recent: bool,
}
