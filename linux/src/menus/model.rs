//! The plain data of the menus: actions, the items of each submenu and the state a menu is built from.

use super::*;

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
            Aspect::Auto => i18n::aspect_auto(),
            // The ratios read the same as their keys.
            _ => self.key(),
        }
    }

    /// Stable name used as the target of the aspect action.
    pub fn key(self) -> &'static str {
        match self {
            Aspect::Auto => "auto",
            Aspect::Wide16x9 => "16:9",
            Aspect::Standard4x3 => "4:3",
            Aspect::Cinema21x9 => "21:9",
            Aspect::Square => "1:1",
        }
    }

    pub fn from_key(key: &str) -> Option<Aspect> {
        Aspect::ALL.into_iter().find(|a| a.key() == key)
    }
}

/// Speeds and rotations offered by the menu (the core owns the lists).
pub use lanterna_core::media::commands::{ROTATIONS, SPEEDS};

/// The sizes of the subtitle text the menu and the settings offer.
pub const SUBTITLE_SIZES: [(SubtitleSize, Key); 4] = [
    (SubtitleSize::Small, Key::SubtitleSmall),
    (SubtitleSize::Normal, Key::SubtitleNormal),
    (SubtitleSize::Large, Key::SubtitleLarge),
    (SubtitleSize::ExtraLarge, Key::SubtitleExtraLarge),
];

/// The repeat modes of the Playback submenu, in display order.
pub const REPEAT_MODES: [(Repeat, Key); 3] = [
    (Repeat::Off, Key::RepeatOff),
    (Repeat::File, Key::RepeatFile),
    (Repeat::Folder, Key::RepeatFolder),
];

pub fn repeat_label(repeat: Repeat) -> &'static str {
    i18n::text(match repeat {
        Repeat::Off => Key::RepeatOff,
        Repeat::File => Key::RepeatFile,
        Repeat::Folder => Key::RepeatFolder,
    })
}

/// Stable name of a repeat mode, the target of the repeat action.
pub fn repeat_key(repeat: Repeat) -> &'static str {
    match repeat {
        Repeat::Off => "off",
        Repeat::File => "file",
        Repeat::Folder => "folder",
    }
}

pub fn repeat_from_key(key: &str) -> Option<Repeat> {
    REPEAT_MODES
        .iter()
        .map(|(mode, _)| *mode)
        .find(|mode| repeat_key(*mode) == key)
}

/// Stable name of a sleep-timer setting, the target of the sleep-setting action.
pub fn sleep_setting_key(setting: SleepSetting) -> String {
    match setting {
        SleepSetting::Off => "off".into(),
        SleepSetting::Minutes(m) => m.to_string(),
        SleepSetting::EndOfFile => "file".into(),
        SleepSetting::EndOfPlaylist => "playlist".into(),
    }
}

pub fn sleep_setting_from_key(key: &str) -> Option<SleepSetting> {
    lanterna_core::media::sleep::LADDER
        .into_iter()
        .find(|setting| sleep_setting_key(*setting) == key)
}

/// Stable name of what the sleep timer does at its end, the target of the sleep-action action.
pub fn sleep_action_key(action: SleepAction) -> &'static str {
    match action {
        SleepAction::Pause => "pause",
        SleepAction::Close => "close",
        SleepAction::Suspend => "suspend",
        SleepAction::Shutdown => "shutdown",
    }
}

pub fn sleep_action_from_key(key: &str) -> Option<SleepAction> {
    SleepAction::ALL
        .into_iter()
        .find(|action| sleep_action_key(*action) == key)
}

/// Stable name of a subtitle size, the target of the size action.
pub fn subtitle_size_key(size: SubtitleSize) -> &'static str {
    match size {
        SubtitleSize::Small => "small",
        SubtitleSize::Normal => "normal",
        SubtitleSize::Large => "large",
        SubtitleSize::ExtraLarge => "extra-large",
    }
}

pub fn subtitle_size_from_key(key: &str) -> Option<SubtitleSize> {
    SUBTITLE_SIZES
        .iter()
        .map(|(size, _)| *size)
        .find(|size| subtitle_size_key(*size) == key)
}

/// What choosing an entry does.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Audio(i64),
    /// `None` turns subtitles off.
    Subtitle(Option<i64>),
    LoadSubtitles,
    /// The second subtitle: `None` turns it off.
    SecondarySubtitle(Option<i64>),
    /// Moves the second subtitle's delay by this many milliseconds; `None` resets it.
    SecondaryDelay(Option<i64>),
    /// The vertical position of the second subtitle, in percent of the picture height.
    SecondaryPosition(u8),
    /// Shows (or hides) the original of the selected translation as the second subtitle; the
    /// number is the original's track.
    ShowOriginalSubtitle(i64),
    /// Starts aligning the subtitles with the audio, or cancels the run.
    SubtitleSync,
    /// Goes back to the subtitles as they were before the alignment.
    UndoSubtitleSync,
    /// The line that shows a delay: it only informs.
    DelayValue,
    /// Moves the primary subtitle delay by this many milliseconds.
    SubtitleDelay(i64),
    ResetSubtitleDelay,
    ResetAudioDelay,
    SubtitleSize(SubtitleSize),
    ToggleSubtitleBackground,
    /// Burn ASS/SSA subtitles into the picture sent to a TV.
    ToggleKeepSubStyle,
    Repeat(Repeat),
    /// Sets the next A-B point, or clears the loop.
    RepeatAb,
    ToggleShuffle,
    OpenPlaylist,
    ToggleFillScreen,
    /// Turns the picture to this many degrees clockwise on top of the file's own rotation.
    Rotate(u32),
    /// Converts a log recording to Rec.709 (or stops).
    LogColors(lanterna_core::media::log_video::LogColors),
    /// Asks for a `.cube` file for the log conversion.
    LoadLut,
    /// Jumps to the start of the chapter at this index.
    Chapter(usize),
    /// `None` follows the system default output.
    OutputDevice(Option<String>),
    ToggleClearerDialogue,
    OpenRecent(PathBuf),
    ClearRecent,
    Speed(f64),
    Aspect(Aspect),
    /// The 360 mode of the current file: `None` follows the file's metadata.
    Projection(Option<ProjectionOverride>),
    ResetView,
    /// Level the horizon of Insta360 videos with the camera's motion data.
    ToggleLevelHorizon,
    OpenFile,
    /// Asks for a network address to open (Open submenu).
    OpenAddress,
    /// The greyed line that says the receiver sets the volume.
    VolumePassthrough,
    /// The statistics panel (Video submenu).
    ShowStatistics,
    /// The phone remote control panel, starting the session when it is off (Playback submenu).
    PhoneRemote,
    OpenSettings,
    OpenAbout,
    TogglePip,
    /// Saves the current frame (Video submenu).
    Screenshot,
    /// Start casting to the TV with this id.
    CastTo(u64),
    CastStop,
    CastSearch,
    /// Starts generating subtitles from the speech, or stops what runs.
    SpeechToggle,
    /// The language of the speech to recognize; `None` detects it.
    SpokenLanguage(Option<String>),
    /// Translates the selected subtitles into the target language, or stops the translation (or
    /// its download) that runs.
    TranslateToggle,
    /// Marks where the intro of the series starts at the position.
    MarkIntroStart,
    /// Marks where it ends and starts looking for it in the other episodes.
    MarkIntroEnd,
    PreviousFile,
    NextFile,
    /// Starts the slideshow, or stops the one that runs.
    ToggleSlideshow,
    /// The camera of the open 3D model goes back to the fitted view.
    ModelResetView,
    /// The turntable of the open 3D model on or off.
    ToggleModelAutoRotate,
    /// The wireframe of the open 3D model on or off.
    ToggleModelWireframe,
    /// Plays the clip of the motion photo, or brings the picture back.
    ToggleMotion,
    /// Opens the information panel of the picture, or closes it.
    ShowImageInfo,
    /// How long a picture stays on screen during the slideshow, in seconds.
    SlideshowInterval(u32),
    /// The picture fills the window again.
    ImageFit,
    /// The picture at its actual size (one picture pixel per screen pixel).
    ImageActualSize,
    ImageZoomIn,
    ImageZoomOut,
    /// Forgets the intro of the series.
    ClearIntro,
    /// Sets the sleep timer.
    SleepSetting(SleepSetting),
    /// What the sleep timer does when it ends.
    SleepAction(SleepAction),
}

/// An audio output device mpv lists.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioDevice {
    pub name: String,
    pub description: String,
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
    /// Nothing runs; `can_generate` says whether the file allows starting.
    #[default]
    Idle,
    /// The files are downloading; the percent of the whole download.
    Downloading(u8),
    /// Generating; the percent of the file covered.
    Generating(u8),
}

/// Where the translation of the subtitles is, for the Subtitles submenu.
#[derive(Debug, Clone, PartialEq)]
pub struct TranslateMenu {
    pub run: TranslateRun,
    /// The target language in the user's language, for the label.
    pub language: String,
    /// What the selected subtitle allows.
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

/// The second subtitle, for the Subtitles submenu.
#[derive(Debug, Clone, Copy, Default)]
pub struct SecondaryMenu {
    pub current: Option<i64>,
    /// The track the selected translation was made from, when the player lists it.
    pub original: Option<i64>,
    /// Seconds.
    pub delay: f64,
    pub position: Option<u8>,
}

/// The audio alignment of the subtitles, for the Subtitles submenu.
#[derive(Debug, Clone, Copy, Default)]
pub struct SyncMenu {
    pub enabled: bool,
    /// The percent done while a run is going.
    pub progress: Option<u8>,
    pub undo: bool,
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

/// The sleep timer, for its submenu and the gear panel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SleepMenu {
    pub setting: SleepSetting,
    /// Whole minutes left of a timer set in minutes.
    pub minutes_left: Option<u32>,
    pub action: SleepAction,
    /// The system lets this session suspend: otherwise that choice is not offered.
    pub can_suspend: bool,
    /// The system lets this session shut down: otherwise that choice is not offered.
    pub can_shutdown: bool,
}

/// Everything the menu needs to know about the player.
#[derive(Debug, Clone, Default)]
pub struct MenuState {
    pub has_media: bool,
    /// The sound goes undecoded to a receiver: the volume is out of reach.
    pub audio_passthrough: bool,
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
    /// The current picture carries what levels it: the motion data of a dual-fisheye video or the
    /// pose of an equirectangular picture (`Projection::can_level`).
    pub can_level: bool,
    /// The compact Picture-in-Picture window is on: no panels there.
    pub pip: bool,
    /// The phone remote session is on.
    pub remote_on: bool,
    /// What the kind of the open file allows.
    pub profile: MediaProfile,
    /// Delays of the open file, in seconds.
    pub sub_delay: f64,
    pub audio_delay: f64,
    pub subtitle_size: SubtitleSize,
    pub subtitle_background: bool,
    pub repeat: Repeat,
    pub ab_loop: AbLoop,
    pub can_repeat_ab: bool,
    /// Another file is being opened: what depends on the open file waits for it.
    pub loading: bool,
    /// Files in the playlist of the open file.
    pub playlist_count: usize,
    pub shuffled: bool,
    pub fill_screen: bool,
    /// The user's rotation of the open file, in degrees (0 when none).
    pub rotation: u32,
    /// There is a file before and after the open one in its folder.
    pub has_previous: bool,
    pub has_next: bool,
    /// The slideshow runs.
    pub slideshow: bool,
    /// The switches of the open 3D model, `None` for any other file.
    pub model: Option<ModelViewState>,
    /// The picture has a clip to play (and is not shown as a sphere).
    pub can_motion: bool,
    /// The clip plays.
    pub motion: bool,
    /// How long a picture stays during the slideshow, in seconds.
    pub slideshow_interval_secs: u32,
    /// The zoom of the open flat picture (`None` for anything else).
    pub image_view: Option<lanterna_core::ImageViewState>,
    /// The log conversion of the open file.
    pub log_colors: lanterna_core::media::log_video::LogColors,
    /// Index, title and start (seconds) of each chapter of the file.
    pub chapters: Vec<(usize, String, f64)>,
    /// The chapter the position is in.
    pub chapter_current: Option<usize>,
    pub audio_devices: Vec<AudioDevice>,
    /// The remembered output device (`None`: the system default).
    pub audio_device: Option<String>,
    pub clearer_dialogue: bool,
    pub recent: Vec<PathBuf>,
    pub remember_recent: bool,
    pub cast: CastMenu,
    pub sub_style: SubStyleMenu,
    pub speech: SpeechMenu,
    pub translate: TranslateMenu,
    /// Subtitles can be generated for the open file (a local file with sound of its own).
    pub can_generate: bool,
    pub sleep: SleepMenu,
    pub intro: IntroMenu,
}
