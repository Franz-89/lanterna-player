//! The menus and the gear panel of the core for the Mac app: Swift fills a [`MenuState`], draws the entries with
//! AppKit and runs the [`MenuAction`] of the one that is picked. The menu bar keeps its own layout and asks for its
//! lists by [`MenuPart`] and for what can be used by [`menu_availability`].

use lanterna_core as lc;
use lanterna_core::input::Platform::MacOs;
use lanterna_core::menu as core;

use crate::cast::CastDeviceItem;
use crate::input::KeyChord;
use crate::media::{Chapter, ImageViewState, MediaProfile};
use crate::mirror::mirror_enum;
use crate::model::{ModelLayer, ModelViewState};
use crate::playback::AudioDevice;
use crate::series::{SleepAction, SleepSetting};
use crate::settings::{Repeat, SubtitleSize};
use crate::speech_ctl::{SpeechMenuState, SpeechRunMenu, TranslateAvailability, TranslateRunMenu};
use crate::strings::{by_id, word};
use crate::view360::ProjectionOverride;

/// Display aspect ratios the menus offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AspectChoice {
    Auto,
    Wide16x9,
    Standard4x3,
    Cinema21x9,
    Square,
}

mirror_enum!(core::Aspect, AspectChoice; Auto, Wide16x9, Standard4x3, Cinema21x9, Square);

/// Width / height to force, `None` for the file's own.
#[uniffi::export]
pub fn aspect_choice_ratio(choice: AspectChoice) -> Option<f64> {
    core::Aspect::from(choice).ratio()
}

#[uniffi::export]
pub fn aspect_choice_label(choice: AspectChoice) -> String {
    by_id(core::Aspect::from(choice).label_id()).to_owned()
}

/// The A-B repeat of the open file. Seconds.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Enum)]
pub enum AbLoop {
    Off,
    Point(f64),
    Range(f64, f64),
}

impl From<lc::AbLoop> for AbLoop {
    fn from(state: lc::AbLoop) -> Self {
        match state {
            lc::AbLoop::Off => AbLoop::Off,
            lc::AbLoop::Point(a) => AbLoop::Point(a),
            lc::AbLoop::Range(a, b) => AbLoop::Range(a, b),
        }
    }
}

impl From<AbLoop> for lc::AbLoop {
    fn from(state: AbLoop) -> Self {
        match state {
            AbLoop::Off => lc::AbLoop::Off,
            AbLoop::Point(a) => lc::AbLoop::Point(a),
            AbLoop::Range(a, b) => lc::AbLoop::Range(a, b),
        }
    }
}

/// What the A-B key does to `state` at `position`: sets A, then B, then clears.
#[uniffi::export]
pub fn ab_loop_after(state: AbLoop, position: f64) -> AbLoop {
    lc::AbLoop::from(state).advance(position).into()
}

/// What choosing an entry does.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum MenuAction {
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
    /// The language to translate the transcript into.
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
    RepeatMode(Repeat),
    RepeatAb,
    ToggleShuffle,
    OpenPlaylist,
    /// Jumps to the chapter with this index.
    Chapter(u32),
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
    ModelResetView,
    ToggleTurntable,
    ToggleWireframe,
    /// 3D models: a layer of the look (colour, relief, metal, glow, shadows) on or off.
    ToggleModelLayer(ModelLayer),
    Aspect(AspectChoice),
    ToggleFillScreen,
    Rotate(u32),
    /// Converts a log recording to Rec.709 (or stops).
    LogColors(String),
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
    OpenRecent(String),
    ClearRecent,
    /// Opens the panel that converts files.
    Convert,
    OpenSettings,
    OpenAbout,
}

impl From<core::Action> for MenuAction {
    fn from(action: core::Action) -> Self {
        use core::Action as A;
        match action {
            A::Audio(v) => MenuAction::Audio(v),
            A::Subtitle(v) => MenuAction::Subtitle(v),
            A::LoadSubtitles => MenuAction::LoadSubtitles,
            A::SecondarySubtitle(v) => MenuAction::SecondarySubtitle(v),
            A::ShowOriginalSubtitle(v) => MenuAction::ShowOriginalSubtitle(v),
            A::SecondaryDelay(v) => MenuAction::SecondaryDelay(v),
            A::SecondaryPosition(v) => MenuAction::SecondaryPosition(v),
            A::SubtitleSync => MenuAction::SubtitleSync,
            A::UndoSubtitleSync => MenuAction::UndoSubtitleSync,
            A::DelayValue => MenuAction::DelayValue,
            A::SubtitleDelay(v) => MenuAction::SubtitleDelay(v),
            A::ResetSubtitleDelay => MenuAction::ResetSubtitleDelay,
            A::ResetAudioDelay => MenuAction::ResetAudioDelay,
            A::SubtitleSize(v) => MenuAction::SubtitleSize(v.into()),
            A::ToggleSubtitleBackground => MenuAction::ToggleSubtitleBackground,
            A::ToggleKeepSubStyle => MenuAction::ToggleKeepSubStyle,
            A::SpeechToggle => MenuAction::SpeechToggle,
            A::SpokenLanguage(v) => MenuAction::SpokenLanguage(v),
            A::TranscriptLanguage(v) => MenuAction::TranscriptLanguage(v),
            A::TranslateToggle => MenuAction::TranslateToggle,
            A::ToggleTranscript => MenuAction::ToggleTranscript,
            A::OutputDevice(v) => MenuAction::OutputDevice(v),
            A::ToggleClearerDialogue => MenuAction::ToggleClearerDialogue,
            A::VolumePassthrough => MenuAction::VolumePassthrough,
            A::Speed(v) => MenuAction::Speed(v),
            A::Repeat(v) => MenuAction::RepeatMode(v.into()),
            A::RepeatAb => MenuAction::RepeatAb,
            A::ToggleShuffle => MenuAction::ToggleShuffle,
            A::OpenPlaylist => MenuAction::OpenPlaylist,
            A::Chapter(v) => MenuAction::Chapter(v as u32),
            A::MarkIntroStart => MenuAction::MarkIntroStart,
            A::MarkIntroEnd => MenuAction::MarkIntroEnd,
            A::ClearIntro => MenuAction::ClearIntro,
            A::SleepSetting(v) => MenuAction::SleepSetting(v.into()),
            A::SleepAction(v) => MenuAction::SleepAction(v.into()),
            A::PhoneRemote => MenuAction::PhoneRemote,
            A::PreviousFile => MenuAction::PreviousFile,
            A::NextFile => MenuAction::NextFile,
            A::ToggleSlideshow => MenuAction::ToggleSlideshow,
            A::ToggleMotion => MenuAction::ToggleMotion,
            A::SlideshowInterval(v) => MenuAction::SlideshowInterval(v),
            A::ImageFit => MenuAction::ImageFit,
            A::ImageActualSize => MenuAction::ImageActualSize,
            A::ImageZoomIn => MenuAction::ImageZoomIn,
            A::ImageZoomOut => MenuAction::ImageZoomOut,
            A::ShowStatistics => MenuAction::ShowStatistics,
            A::ShowImageInfo => MenuAction::ShowImageInfo,
            A::EditPicture => MenuAction::EditPicture,
            A::ModelResetView => MenuAction::ModelResetView,
            A::ToggleTurntable => MenuAction::ToggleTurntable,
            A::ToggleWireframe => MenuAction::ToggleWireframe,
            A::ToggleModelLayer(v) => MenuAction::ToggleModelLayer(v),
            A::Aspect(v) => MenuAction::Aspect(v.into()),
            A::ToggleFillScreen => MenuAction::ToggleFillScreen,
            A::Rotate(v) => MenuAction::Rotate(v),
            A::LogColors(v) => MenuAction::LogColors(v.id()),
            A::LoadLut => MenuAction::LoadLut,
            A::Projection(v) => MenuAction::Projection(v.map(Into::into)),
            A::ResetView => MenuAction::ResetView,
            A::ToggleLevelHorizon => MenuAction::ToggleLevelHorizon,
            A::Screenshot => MenuAction::Screenshot,
            A::ToggleTopmost => MenuAction::ToggleTopmost,
            A::TogglePip => MenuAction::TogglePip,
            A::CastTo(v) => MenuAction::CastTo(v),
            A::CastStop => MenuAction::CastStop,
            A::CastSearch => MenuAction::CastSearch,
            A::OpenFile => MenuAction::OpenFile,
            A::OpenAddress => MenuAction::OpenAddress,
            A::OpenRecent(v) => MenuAction::OpenRecent(v.to_string_lossy().into_owned()),
            A::ClearRecent => MenuAction::ClearRecent,
            A::Convert => MenuAction::Convert,
            A::OpenSettings => MenuAction::OpenSettings,
            A::OpenAbout => MenuAction::OpenAbout,
        }
    }
}

/// How an entry shows its state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MenuItemKind {
    Plain,
    Check,
    Radio,
}

mirror_enum!(core::ItemKind, MenuItemKind; Plain, Check, Radio);

/// A line of a menu.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum MenuEntry {
    Item {
        action: MenuAction,
        title: String,
        /// Said after the title: when a chapter starts, the model of a TV.
        detail: Option<String>,
        /// The key that does the same.
        key: Option<KeyChord>,
        kind: MenuItemKind,
        checked: bool,
        enabled: bool,
    },
    Submenu {
        title: String,
        enabled: bool,
        items: Vec<MenuEntry>,
    },
    Separator,
}

impl From<core::Entry> for MenuEntry {
    fn from(entry: core::Entry) -> Self {
        match entry {
            core::Entry::Item {
                action,
                label,
                detail,
                keys,
                kind,
                checked,
                enabled,
            } => MenuEntry::Item {
                action: action.into(),
                title: label,
                detail,
                // AppKit shows one key equivalent; on the Mac no entry has two.
                key: keys.first().map(|chord| (*chord).into()),
                kind: kind.into(),
                checked,
                enabled,
            },
            // A menu item with a submenu has no key equivalent.
            core::Entry::Submenu {
                label,
                enabled,
                items,
                ..
            } => MenuEntry::Submenu {
                title: label,
                enabled,
                items: entries(items),
            },
            core::Entry::Separator => MenuEntry::Separator,
        }
    }
}

fn entries(list: Vec<core::Entry>) -> Vec<MenuEntry> {
    list.into_iter().map(Into::into).collect()
}

/// A track, with the label the menus show.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TrackItem {
    pub id: i64,
    pub label: String,
}

/// The second subtitle as the menus show it.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SecondaryMenuState {
    /// The track shown as the second one.
    #[uniffi(default = None)]
    pub current: Option<i64>,
    /// The original of the translation on screen, which can be shown next to it.
    #[uniffi(default = None)]
    pub original: Option<i64>,
    /// Seconds.
    #[uniffi(default = 0.0)]
    pub delay: f64,
    /// `None` is the default.
    #[uniffi(default = None)]
    pub position: Option<u8>,
}

/// The alignment with the sound as the menus show it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SyncMenuState {
    #[uniffi(default = false)]
    pub enabled: bool,
    /// The percentage of the run that is going.
    #[uniffi(default = None)]
    pub progress: Option<u8>,
    /// An aligned copy is in use: the original can come back.
    #[uniffi(default = false)]
    pub undo: bool,
}

/// The intro marking as the menus show it.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct IntroMenuState {
    /// The open file can be marked (a local video with a selected audio track, played here).
    #[uniffi(default = false)]
    pub can_mark: bool,
    /// Where the start was marked in this file, seconds.
    #[uniffi(default = None)]
    pub start_at: Option<f64>,
    /// The series has a mark, or one is being made.
    #[uniffi(default = false)]
    pub has_mark: bool,
}

/// The sleep timer as the menus show it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SleepMenuState {
    pub setting: SleepSetting,
    /// Whole minutes left of a timer set in minutes.
    pub minutes_left: Option<u32>,
    pub action: SleepAction,
}

/// The TVs found, and whether a cast or a search is running.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CastMenuState {
    #[uniffi(default = [])]
    pub devices: Vec<CastDeviceItem>,
    #[uniffi(default = false)]
    pub casting: bool,
    #[uniffi(default = false)]
    pub searching: bool,
    /// No search ran since the launch, so an empty list does not mean that there is no TV.
    #[uniffi(default = false)]
    pub never_searched: bool,
}

/// The "keep the subtitle style" entry.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SubStyleMenuState {
    /// The selected subtitles are ASS/SSA and a TV is (or can be) cast to: the entry is shown.
    #[uniffi(default = false)]
    pub shown: bool,
    /// The choice, kept for the session.
    #[uniffi(default = false)]
    pub on: bool,
    /// No video encoder exists on this Mac: the entry is greyed and says so.
    #[uniffi(default = false)]
    pub no_encoder: bool,
}

/// A file or an address of the recent list.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RecentItem {
    pub path: String,
    pub title: String,
}

/// What decides which entries can be used.
#[derive(Debug, Clone, uniffi::Record)]
pub struct MenuFacts {
    pub has_media: bool,
    pub loading: bool,
    pub profile: MediaProfile,
    pub is360: bool,
    pub can_level: bool,
    pub pip: bool,
    pub casting: bool,
    pub transcript_open: bool,
    pub address: bool,
    pub playlist_count: u32,
    pub has_previous: bool,
    pub has_next: bool,
    pub slideshow: bool,
    pub can_motion: bool,
    /// The switches of the open 3D model.
    pub model: Option<ModelViewState>,
    pub can_repeat_ab: bool,
    pub chapter_count: u32,
    pub audio_count: u32,
    pub passthrough: bool,
    pub muted: bool,
}

impl From<MenuFacts> for core::MenuFacts {
    fn from(f: MenuFacts) -> Self {
        core::MenuFacts {
            has_media: f.has_media,
            loading: f.loading,
            profile: f.profile.into(),
            is_360: f.is360,
            can_level: f.can_level,
            pip: f.pip,
            casting: f.casting,
            transcript_open: f.transcript_open,
            address: f.address,
            playlist_count: f.playlist_count as usize,
            has_previous: f.has_previous,
            has_next: f.has_next,
            slideshow: f.slideshow,
            can_motion: f.can_motion,
            model: f.model.map(Into::into),
            can_repeat_ab: f.can_repeat_ab,
            chapter_count: f.chapter_count as usize,
            audio_count: f.audio_count as usize,
            passthrough: f.passthrough,
            muted: f.muted,
            convert: lc::convert::available(),
        }
    }
}

macro_rules! availability {
    ($($flag:ident),+ $(,)?) => {
        /// Which entries can be used; the core has the meaning of each flag (`lanterna_core::menu::Availability`).
        #[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
        pub struct MenuAvailability { $(pub $flag: bool,)+ }

        impl From<core::Availability> for MenuAvailability {
            fn from(a: core::Availability) -> Self {
                MenuAvailability { $($flag: a.$flag,)+ }
            }
        }
    };
}

availability!(
    sound_menus,
    playback_menu,
    video_menu,
    subtitles,
    transcript,
    audio_tracks,
    volume,
    mute,
    play_pause,
    seek,
    speed,
    repeat,
    repeat_ab,
    shuffle,
    playlist,
    previous_file,
    next_file,
    slideshow,
    motion,
    chapters,
    chapter_jump,
    intro,
    sleep_timer,
    phone_remote,
    statistics,
    image_info,
    edit,
    model,
    model_wireframe,
    model_layers,
    zoom,
    aspect,
    fill_screen,
    rotate,
    log_colors,
    view360,
    level_horizon,
    reset_view,
    screenshot,
    always_on_top,
    pip,
    cast,
    panels,
);

#[uniffi::export]
pub fn menu_availability(facts: MenuFacts) -> MenuAvailability {
    core::MenuFacts::from(facts).availability(MacOs).into()
}

/// Everything the menus show.
#[derive(Debug, Clone, uniffi::Record)]
pub struct MenuState {
    pub has_media: bool,
    pub loading: bool,
    /// What the kind of the open file allows.
    pub profile: MediaProfile,
    /// Identifies the load of the open file (it changes with every load): the chapters belong to it.
    pub load_id: Option<i64>,
    pub is360: bool,
    /// The video carries the motion data that levels its horizon.
    pub can_level: bool,
    pub pip: bool,
    /// The transcript panel is open.
    pub transcript_open: bool,
    /// The file is a network address.
    pub address: bool,
    pub playlist_count: u32,
    pub has_previous: bool,
    pub has_next: bool,
    pub slideshow: bool,
    /// The picture has a clip to play, and the clip plays.
    pub can_motion: bool,
    /// The switches of the open 3D model.
    pub model: Option<ModelViewState>,
    pub motion: bool,
    pub can_repeat_ab: bool,
    /// The sound goes to a receiver, which has the volume.
    pub passthrough: bool,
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
    pub secondary: SecondaryMenuState,
    pub subtitle_sync: SyncMenuState,
    pub sub_style: SubStyleMenuState,
    pub speech: SpeechMenuState,
    pub speed: f64,
    pub repeat_mode: Repeat,
    pub ab_loop: AbLoop,
    pub shuffled: bool,
    pub chapters: Vec<Chapter>,
    pub chapter_current: Option<u32>,
    pub intro: IntroMenuState,
    pub sleep: SleepMenuState,
    pub remote_on: bool,
    pub slideshow_interval_secs: u32,
    pub image_view: Option<ImageViewState>,
    pub aspect: AspectChoice,
    pub fill_screen: bool,
    /// Degrees clockwise the user added.
    pub rotation: u32,
    /// `off`, the id of a format or `lut:<path>`.
    pub log_colors: String,
    /// The 360 mode chosen for the file (`None`: automatic).
    pub projection: Option<ProjectionOverride>,
    pub level_horizon: bool,
    pub topmost: bool,
    pub cast: CastMenuState,
    pub recents: Vec<RecentItem>,
    pub remember_recent: bool,
}

/// The state with nothing open.
#[uniffi::export]
pub fn empty_menu_state() -> MenuState {
    MenuState {
        has_media: false,
        loading: false,
        profile: lc::MediaProfile::default().into(),
        load_id: None,
        is360: false,
        can_level: false,
        pip: false,
        transcript_open: false,
        address: false,
        playlist_count: 0,
        has_previous: false,
        has_next: false,
        slideshow: false,
        can_motion: false,
        model: None,
        motion: false,
        can_repeat_ab: false,
        passthrough: false,
        audio: Vec::new(),
        audio_current: None,
        audio_delay: 0.0,
        audio_devices: Vec::new(),
        audio_device: None,
        clearer_dialogue: false,
        subtitles: Vec::new(),
        subtitle_current: None,
        subtitle_delay: 0.0,
        subtitle_size: SubtitleSize::Normal,
        subtitle_background: false,
        secondary: SecondaryMenuState {
            current: None,
            original: None,
            delay: 0.0,
            position: None,
        },
        subtitle_sync: SyncMenuState {
            enabled: false,
            progress: None,
            undo: false,
        },
        sub_style: SubStyleMenuState {
            shown: false,
            on: false,
            no_encoder: false,
        },
        speech: SpeechMenuState {
            run: SpeechRunMenu::Idle,
            language: None,
            can_generate: false,
            translate_run: TranslateRunMenu::Idle,
            translate_target: String::new(),
            translate: TranslateAvailability::NoSubtitle,
        },
        speed: 1.0,
        repeat_mode: Repeat::Off,
        ab_loop: AbLoop::Off,
        shuffled: false,
        chapters: Vec::new(),
        chapter_current: None,
        intro: IntroMenuState {
            can_mark: false,
            start_at: None,
            has_mark: false,
        },
        sleep: SleepMenuState {
            setting: SleepSetting::Off,
            minutes_left: None,
            action: SleepAction::Pause,
        },
        remote_on: false,
        slideshow_interval_secs: lc::settings::SLIDESHOW_INTERVAL_DEFAULT,
        image_view: None,
        aspect: AspectChoice::Auto,
        fill_screen: false,
        rotation: 0,
        log_colors: "off".into(),
        projection: None,
        level_horizon: true,
        topmost: false,
        cast: CastMenuState {
            devices: Vec::new(),
            casting: false,
            searching: false,
            never_searched: false,
        },
        recents: Vec::new(),
        remember_recent: true,
    }
}

fn tracks(list: Vec<TrackItem>) -> Vec<core::TrackItem> {
    list.into_iter()
        .map(|t| core::TrackItem {
            id: t.id,
            label: t.label,
        })
        .collect()
}

fn percent(value: u32) -> u8 {
    value.min(100) as u8
}

impl From<CastMenuState> for core::CastMenu {
    fn from(c: CastMenuState) -> Self {
        core::CastMenu {
            devices: c
                .devices
                .into_iter()
                .map(|d| core::CastDeviceItem {
                    id: d.id,
                    name: d.name,
                    model: d.model,
                })
                .collect(),
            casting: c.casting,
            searching: c.searching,
            never_searched: c.never_searched,
        }
    }
}

fn speech(s: &SpeechMenuState) -> core::SpeechMenu {
    core::SpeechMenu {
        run: match s.run {
            SpeechRunMenu::Idle => core::SpeechRun::Idle,
            SpeechRunMenu::Downloading { percent: p } => core::SpeechRun::Downloading(percent(p)),
            SpeechRunMenu::Generating { percent: p } => core::SpeechRun::Generating(percent(p)),
        },
        language: s.language.clone(),
        can_generate: s.can_generate,
    }
}

fn translate(s: &SpeechMenuState) -> core::TranslateMenu {
    use lc::subtitles::source::TranslateAvail;
    let code = &s.translate_target;
    core::TranslateMenu {
        run: match s.translate_run {
            TranslateRunMenu::Idle => core::TranslateRun::Idle,
            TranslateRunMenu::Downloading { percent: p } => {
                core::TranslateRun::Downloading(percent(p))
            }
            TranslateRunMenu::Translating { percent: p } => {
                core::TranslateRun::Translating(percent(p))
            }
        },
        language: lc::common::messages::language_name(&word, code)
            .map_or_else(|| code.to_uppercase(), str::to_owned),
        avail: match s.translate {
            TranslateAvailability::Ready => TranslateAvail::Ready,
            TranslateAvailability::SameLanguage => TranslateAvail::SameLanguage,
            TranslateAvailability::Pictures => TranslateAvail::Pictures,
            TranslateAvailability::NoSubtitle => TranslateAvail::NoSubtitle,
        },
    }
}

impl From<MenuState> for core::MenuState {
    fn from(s: MenuState) -> Self {
        let chapters: Vec<core::ChapterItem> = match s.load_id {
            Some(_) => s
                .chapters
                .into_iter()
                .map(|c| core::ChapterItem {
                    title: c.title,
                    start: c.start,
                })
                .collect(),
            None => Vec::new(),
        };
        let facts = core::MenuFacts {
            has_media: s.has_media,
            loading: s.loading,
            profile: s.profile.into(),
            is_360: s.is360,
            can_level: s.can_level,
            pip: s.pip,
            casting: s.cast.casting,
            transcript_open: s.transcript_open,
            address: s.address,
            playlist_count: s.playlist_count as usize,
            has_previous: s.has_previous,
            has_next: s.has_next,
            slideshow: s.slideshow,
            can_motion: s.can_motion,
            model: s.model.map(Into::into),
            can_repeat_ab: s.can_repeat_ab,
            chapter_count: chapters.len(),
            audio_count: s.audio.len(),
            passthrough: s.passthrough,
            muted: false,
            convert: lc::convert::available(),
        };
        core::MenuState {
            facts,
            audio: tracks(s.audio),
            audio_current: s.audio_current,
            audio_delay: s.audio_delay,
            audio_devices: s
                .audio_devices
                .into_iter()
                .map(|d| core::AudioDevice {
                    name: d.name,
                    description: d.description,
                })
                .collect(),
            audio_device: s.audio_device,
            clearer_dialogue: s.clearer_dialogue,
            subtitles: tracks(s.subtitles),
            subtitle_current: s.subtitle_current,
            subtitle_delay: s.subtitle_delay,
            subtitle_size: s.subtitle_size.into(),
            subtitle_background: s.subtitle_background,
            secondary: core::SecondaryMenu {
                current: s.secondary.current,
                original: s.secondary.original,
                delay: s.secondary.delay,
                position: s.secondary.position,
            },
            subtitle_sync: core::SyncMenu {
                enabled: s.subtitle_sync.enabled,
                progress: s.subtitle_sync.progress,
                undo: s.subtitle_sync.undo,
            },
            sub_style: core::SubStyleMenu {
                shown: s.sub_style.shown,
                on: s.sub_style.on,
                no_encoder: s.sub_style.no_encoder,
            },
            speech: speech(&s.speech),
            translate: translate(&s.speech),
            speed: s.speed,
            repeat: s.repeat_mode.into(),
            ab_loop: s.ab_loop.into(),
            shuffled: s.shuffled,
            chapters,
            chapter_current: s.chapter_current.map(|i| i as usize),
            intro: core::IntroMenu {
                can_mark: s.intro.can_mark,
                start_at: s.intro.start_at,
                has_mark: s.intro.has_mark,
            },
            sleep: core::SleepMenu {
                setting: s.sleep.setting.into(),
                minutes_left: s.sleep.minutes_left,
                action: s.sleep.action.into(),
                can_suspend: true,
                can_shutdown: true,
            },
            remote_on: s.remote_on,
            motion: s.motion,
            slideshow_interval_secs: s.slideshow_interval_secs,
            image_view: s.image_view.map(|v| lc::ImageViewState {
                scale: v.scale,
                fit: v.fit,
                pannable: v.pannable,
            }),
            aspect: s.aspect.into(),
            fill_screen: s.fill_screen,
            rotation: s.rotation,
            log_colors: lc::media::log_video::LogColors::from_id(&s.log_colors).unwrap_or_default(),
            projection: s.projection.map(Into::into),
            level_horizon: s.level_horizon,
            topmost: s.topmost,
            cast: s.cast.into(),
            recent: s
                .recents
                .into_iter()
                .map(|r| core::RecentItem {
                    path: r.path.into(),
                    title: r.title,
                })
                .collect(),
            remember_recent: s.remember_recent,
        }
    }
}

/// The right-click menu, in display order.
#[uniffi::export]
pub fn context_menu_entries(state: MenuState) -> Vec<MenuEntry> {
    entries(core::context_menu(&state.into(), MacOs, &by_id))
}

/// A list of the context menu that the menu bar shows as a menu of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MenuPart {
    AudioTracks,
    /// What follows the tracks in the Audio menu.
    AudioOptions,
    Subtitles,
    Speed,
    Repeat,
    Chapters,
    Intro,
    Sleep,
    Aspect,
    Rotate,
    LogColors,
    Projection,
    Recent,
    Cast,
}

mirror_enum!(
    core::MenuPart, MenuPart;
    AudioTracks, AudioOptions, Subtitles, Speed, Repeat, Chapters, Intro, Sleep, Aspect, Rotate, LogColors,
    Projection, Recent, Cast,
);

#[uniffi::export]
pub fn menu_part_entries(part: MenuPart, state: MenuState) -> Vec<MenuEntry> {
    entries(core::menu_part(part.into(), &state.into(), MacOs, &by_id))
}

/// The languages the speech can be in, for the button of the transcript panel.
#[uniffi::export]
pub fn spoken_language_menu_entries(chosen: Option<String>) -> Vec<MenuEntry> {
    entries(core::spoken_language_menu(chosen.as_deref(), MacOs, &by_id))
}

/// The languages of the "Translate…" button of the transcript panel.
pub(crate) fn transcript_language_entries(target: &str, audio: Option<&str>) -> Vec<MenuEntry> {
    entries(core::transcript_language_menu(&by_id, target, audio))
}

/// The list of TVs, for the button of the bar.
#[uniffi::export]
pub fn cast_menu_entries(state: CastMenuState) -> Vec<MenuEntry> {
    entries(core::cast_menu(&state.into(), MacOs, &by_id))
}

/// The title of the sleep menu: its name, and what the timer is set to once it is on.
#[uniffi::export]
pub fn sleep_menu_title(setting: SleepSetting, minutes_left: Option<u32>) -> String {
    core::sleep_menu_title(&by_id, setting.into(), minutes_left)
}

/// The title of the A-B entry: what the next press does.
#[uniffi::export]
pub fn ab_menu_title(state: AbLoop) -> String {
    by_id(core::ab_menu_id(state.into())).to_owned()
}

/// What the sleep timer is set to, for its message: for minutes, what is left.
#[uniffi::export]
pub fn sleep_state_text(setting: SleepSetting, minutes_left: Option<u32>) -> String {
    core::sleep_state(&by_id, setting.into(), minutes_left)
}

/// A page of the gear panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum GearPage {
    Root,
    Speed,
    Subtitles,
    SecondarySubtitles,
    Audio,
    Chapters,
    Sleep,
    Rotate,
    View360,
    SlideshowInterval,
}

mirror_enum!(
    core::GearPage, GearPage;
    Root, Speed, Subtitles, SecondarySubtitles, Audio, Chapters, Sleep, Rotate, View360, SlideshowInterval,
);

/// The page Back returns to.
#[uniffi::export]
pub fn gear_page_parent(page: GearPage) -> Option<GearPage> {
    core::GearPage::from(page).parent().map(Into::into)
}

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum GearRowKind {
    /// Opens a page; `value` is the choice made there.
    Page {
        target: GearPage,
        value: String,
    },
    /// Does something and closes the panel; the check rows of a 3D model's layers (`ToggleModelLayer`) keep it open.
    Action {
        action: MenuAction,
        kind: MenuItemKind,
        checked: bool,
    },
    Divider,
}

/// A row of a page.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct GearRow {
    pub label: String,
    pub enabled: bool,
    pub kind: GearRowKind,
}

impl From<core::GearRow> for GearRow {
    fn from(row: core::GearRow) -> Self {
        GearRow {
            label: row.label,
            enabled: row.enabled,
            kind: match row.kind {
                core::GearRowKind::Page { target, value } => GearRowKind::Page {
                    target: target.into(),
                    value,
                },
                core::GearRowKind::Action {
                    action,
                    kind,
                    checked,
                } => GearRowKind::Action {
                    action: action.into(),
                    kind: kind.into(),
                    checked,
                },
                core::GearRowKind::Divider => GearRowKind::Divider,
            },
        }
    }
}

/// A page as the panel shows it. The one asked for gives way to its parent when nothing leads to it any more.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct GearContent {
    pub page: GearPage,
    /// The root has none.
    pub title: Option<String>,
    pub rows: Vec<GearRow>,
}

#[uniffi::export]
pub fn gear_content(page: GearPage, state: MenuState) -> GearContent {
    let state = core::MenuState::from(state);
    let asked = core::GearPage::from(page);
    let page = if core::gear_page_applies(asked, &state, MacOs) {
        asked
    } else {
        asked.parent().unwrap_or(asked)
    };
    let (title, rows) = core::gear_page(page, &state, MacOs, &by_id);
    GearContent {
        page: page.into(),
        title,
        rows: rows.into_iter().map(Into::into).collect(),
    }
}

/// Width of the gear panel in a window `client_w` wide.
#[uniffi::export]
pub fn gear_width(client_w: f32) -> f32 {
    lanterna_core::panels::gear::gear_width(client_w)
}

#[cfg(test)]
mod tests;
