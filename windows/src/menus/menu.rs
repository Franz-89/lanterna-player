//! The context menu: a plain-data model of its entries (so it can be tested) and the native popup
//! built from it. A native menu gives keyboard navigation, mnemonics and accessibility for free;
//! it is switched to the dark theme through the documented-in-practice `uxtheme` ordinals.

use std::path::PathBuf;
use std::sync::Once;

use lanterna_core::{FilePrefs, ProjectionOverride, Repeat, StereoLayout, SubtitleSize};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyMenu, HMENU, InsertMenuItemW, MENUITEMINFOW, MFS_CHECKED, MFS_DISABLED, MFT_RADIOCHECK, MFT_SEPARATOR,
    MFT_STRING, MIIM_FTYPE, MIIM_ID, MIIM_STATE, MIIM_STRING, MIIM_SUBMENU, PostMessageW, SetForegroundWindow, TPM_BOTTOMALIGN,
    TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTALIGN, TPM_RIGHTBUTTON, TPM_TOPALIGN, TPMPARAMS, TrackPopupMenuEx, WM_NULL,
};
use windows::core::{PCSTR, PWSTR, w};

use crate::panels::settings::preferences::AbLoop;
use crate::input::{Command, menu_keys};
use crate::strings::{self, Key};
use crate::empty_state::empty::recent_name;
use crate::platform::util::wide;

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
    pub const ALL: [Aspect; 5] = [Aspect::Auto, Aspect::Wide16x9, Aspect::Standard4x3, Aspect::Cinema21x9, Aspect::Square];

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

/// Speeds offered by the menu.
pub const SPEEDS: [f64; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];

/// What choosing an entry does.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Audio(i64),
    /// `None` turns subtitles off.
    Subtitle(Option<i64>),
    LoadSubtitles,
    DelayValue,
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
    ToggleShuffle,
    OpenPlaylist,
    OutputDevice(Option<String>),
    ToggleClearerDialogue,
    Speed(f64),
    Aspect(Aspect),
    ToggleFillScreen,
    Rotate(u32),
    /// The 360 mode of the current file: `None` follows the file's metadata.
    Projection(Option<ProjectionOverride>),
    ResetView,
    /// Level the horizon of Insta360 videos with the camera's motion data.
    ToggleLevelHorizon,
    ToggleTopmost,
    TogglePip,
    OpenFile,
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
        TranslateMenu { run: TranslateRun::Idle, language: String::new(), avail: crate::speech::logic::TranslateAvail::NoSubtitle }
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
    pub audio_mode: bool,
    pub audio: Vec<TrackItem>,
    pub audio_current: Option<i64>,
    pub subtitles: Vec<TrackItem>,
    pub subtitle_current: Option<i64>,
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
    pub cast: CastMenu,
    pub sub_style: SubStyleMenu,
    pub prefs: FilePrefs,
    pub subtitle_size: SubtitleSize,
    pub subtitle_background: bool,
    pub repeat: Repeat,
    pub ab_loop: AbLoop,
    pub can_repeat_ab: bool,
    pub playlist_count: usize,
    pub shuffled: bool,
    pub fill_screen: bool,
    pub audio_devices: Vec<AudioDevice>,
    pub audio_device: Option<String>,
    pub clearer_dialogue: bool,
    pub recent: Vec<PathBuf>,
    pub remember_recent: bool,
    pub speech: SpeechMenu,
    pub translate: TranslateMenu,
    /// A local file with an audio stream, not being cast: subtitles can be generated for it.
    pub can_generate: bool,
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

pub const ROTATIONS: [u32; 4] = [0, 90, 180, 270];

pub fn repeat_label(repeat: Repeat) -> &'static str {
    strings::text(match repeat {
        Repeat::Off => Key::RepeatOff,
        Repeat::File => Key::RepeatFile,
        Repeat::Folder => Key::RepeatFolder,
    })
}

/// The choices of the 360 submenu, in display order.
fn projection_choices() -> [(Option<ProjectionOverride>, &'static str); 4] {
    let mono = StereoLayout::Mono;
    [
        (None, strings::projection_auto()),
        (Some(ProjectionOverride::Equirectangular { stereo: mono }), strings::projection_on()),
        (Some(ProjectionOverride::Equirectangular180 { stereo: mono }), strings::projection_on_180()),
        (Some(ProjectionOverride::Flat), strings::projection_off()),
    ]
}

#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    Item { action: Action, label: String, checked: bool, radio: bool, enabled: bool },
    Submenu { label: String, enabled: bool, items: Vec<Entry> },
    Separator,
}

fn radio(action: Action, label: impl Into<String>, checked: bool) -> Entry {
    Entry::Item { action, label: label.into(), checked, radio: true, enabled: true }
}

fn plain(action: Action, label: impl Into<String>, checked: bool, enabled: bool) -> Entry {
    Entry::Item { action, label: label.into(), checked, radio: false, enabled }
}

pub fn delay_millis(seconds: f64) -> i64 {
    (seconds * 1000.0).round() as i64
}

fn delay_items(delay: f64, audio: bool, enabled: bool) -> [Entry; 2] {
    let ms = delay_millis(delay);
    let value = strings::text_with(Key::MenuDelay, &[("value", &strings::delay_ms(ms))]);
    let (keys, reset) = if audio {
        ([Command::AudioDelay(-50), Command::AudioDelay(50)], Action::ResetAudioDelay)
    } else {
        ([Command::SubtitleDelay(-100), Command::SubtitleDelay(100)], Action::ResetSubtitleDelay)
    };
    [
        plain(Action::DelayValue, menu_keys(&value, &keys), false, false),
        plain(reset, strings::text(Key::ResetDelay), false, enabled && delay != 0.0),
    ]
}

fn output_devices(s: &MenuState) -> Vec<Entry> {
    let mut items = vec![radio(Action::OutputDevice(None), strings::text(Key::WindowsDefault), s.audio_device.is_none())];
    for device in s.audio_devices.iter().filter(|d| d.name != "auto") {
        items.push(radio(Action::OutputDevice(Some(device.name.clone())), device.description.clone(),
            s.audio_device.as_ref() == Some(&device.name)));
    }
    items
}

/// The entry that generates (or stops generating) subtitles, and the language of the speech.
fn speech_items(s: &MenuState) -> [Entry; 2] {
    let (label, enabled) = match s.speech.run {
        SpeechRun::Idle => (strings::text(Key::MenuSpeechGenerate).to_string(), s.can_generate),
        SpeechRun::Downloading(percent) => {
            (strings::text_with(Key::MenuSpeechCancelDownload, &[("percent", &percent.to_string())]), true)
        }
        SpeechRun::Generating(percent) => {
            (strings::text_with(Key::MenuSpeechStop, &[("percent", &percent.to_string())]), true)
        }
    };
    let running = s.speech.run != SpeechRun::Idle;
    let mut languages = vec![radio(Action::SpokenLanguage(None), strings::text(Key::SpeechLanguageAuto), s.speech.language.is_none())];
    languages.extend(crate::panels::settings::settings_panel::LANGUAGES.iter().map(|(code, key)| {
        radio(Action::SpokenLanguage(Some((*code).to_string())), strings::text(*key), s.speech.language.as_deref() == Some(*code))
    }));
    [
        plain(Action::SpeechToggle, label, running, enabled),
        Entry::Submenu { label: strings::text(Key::MenuSpeechLanguage).into(), enabled: true, items: languages },
    ]
}

/// The entry that translates the selected subtitles into the target language, or stops that. When
/// the subtitles cannot be translated the entry stays, greyed, and says why.
fn translate_item(s: &MenuState, video: bool) -> Entry {
    use crate::speech::logic::TranslateAvail;
    let t = &s.translate;
    let language = [("language", t.language.as_str())];
    let (label, enabled) = match t.run {
        TranslateRun::Downloading(percent) => (strings::text_with(Key::MenuSpeechCancelDownload, &[("percent", &percent.to_string())]), true),
        TranslateRun::Translating(percent) => (strings::text_with(Key::MenuTranslateStop, &[("percent", &percent.to_string())]), true),
        TranslateRun::Idle => match t.avail {
            TranslateAvail::Ready => (strings::text_with(Key::MenuTranslate, &language), video),
            TranslateAvail::SameLanguage => (strings::text_with(Key::MenuTranslateSame, &language), false),
            TranslateAvail::Pictures => (strings::text_with(Key::MenuTranslatePictures, &language), false),
            TranslateAvail::NoSubtitle => (strings::text_with(Key::MenuTranslate, &language), false),
        },
    };
    plain(Action::TranslateToggle, label, t.run != TranslateRun::Idle, enabled)
}

fn recent_menu(s: &MenuState) -> Entry {
    let enabled = s.remember_recent && !s.recent.is_empty();
    let mut items = Vec::new();
    if enabled {
        items.extend(s.recent.iter().take(10).map(|path| {
            plain(Action::OpenRecent(path.clone()), recent_name(path), false, true)
        }));
        items.push(Entry::Separator);
    }
    items.push(plain(Action::ClearRecent, strings::text(Key::ClearRecent), false, enabled));
    Entry::Submenu { label: strings::text(Key::MenuOpenRecent).into(), enabled, items }
}

/// The entries of the cast list: the TVs (or a stop entry while casting), then the search.
pub fn build_cast(c: &CastMenu) -> Vec<Entry> {
    let mut entries = Vec::new();
    if c.casting {
        entries.push(plain(Action::CastStop, strings::text(strings::Key::MenuCastStop), false, true));
    } else if c.devices.is_empty() {
        entries.push(plain(Action::CastSearch, strings::text(strings::Key::MenuCastNone), false, false));
    } else {
        for d in &c.devices {
            let label = if d.model.is_empty() { d.name.clone() } else { strings::menu_shortcut(&d.name, &d.model) };
            entries.push(plain(Action::CastTo(d.id), label, false, true));
        }
    }
    entries.push(Entry::Separator);
    if c.searching {
        entries.push(plain(Action::CastSearch, strings::text(strings::Key::MenuCastSearching), false, false));
    } else {
        entries.push(plain(Action::CastSearch, strings::text(strings::Key::MenuCastSearch), false, true));
    }
    entries
}

/// The entries of the menu for `s`, in display order.
pub fn build(s: &MenuState) -> Vec<Entry> {
    let video = s.has_media && !s.audio_mode;
    let flat_video = video && !s.is_360 && !s.loading;
    let mut audio: Vec<Entry> = if s.audio.is_empty() {
        vec![plain(Action::Audio(0), strings::menu_no_tracks(), false, false)]
    } else {
        s.audio.iter().map(|t| radio(Action::Audio(t.id), t.label.clone(), s.audio_current == Some(t.id))).collect()
    };
    audio.push(Entry::Separator);
    audio.extend(delay_items(s.prefs.audio_delay.unwrap_or_default(), true, s.has_media && !s.audio.is_empty()));
    audio.push(Entry::Submenu { label: strings::text(Key::MenuOutputDevice).into(), enabled: true, items: output_devices(s) });
    audio.push(plain(Action::ToggleClearerDialogue,
        menu_keys(strings::text(Key::ClearerDialogue), &[Command::ToggleClearerDialogue]), s.clearer_dialogue, true));
    let mut subtitles = vec![Entry::Item {
        action: Action::Subtitle(None), label: strings::subtitles_none().into(), checked: s.subtitle_current.is_none(),
        radio: true, enabled: video,
    }];
    subtitles.extend(s.subtitles.iter().map(|t| radio(Action::Subtitle(Some(t.id)), t.label.clone(), s.subtitle_current == Some(t.id))));
    subtitles.push(Entry::Separator);
    subtitles.push(plain(Action::LoadSubtitles, strings::load_subtitles(), false, video));
    subtitles.extend(delay_items(s.prefs.sub_delay.unwrap_or_default(), false, video));
    subtitles.push(Entry::Submenu {
        label: strings::text(Key::SubtitleSize).into(),
        enabled: true,
        items: SUBTITLE_SIZES.into_iter().map(|(size, key)| {
            radio(Action::SubtitleSize(size), strings::text(key), size == s.subtitle_size)
        }).collect(),
    });
    subtitles.push(plain(Action::ToggleSubtitleBackground, strings::text(Key::SubtitleBackground), s.subtitle_background, true));
    if s.sub_style.shown {
        subtitles.push(if s.sub_style.no_encoder {
            plain(Action::ToggleKeepSubStyle, strings::text(Key::MenuKeepSubStyleNoEncoder), false, false)
        } else {
            plain(Action::ToggleKeepSubStyle, strings::text(Key::MenuKeepSubStyle), s.sub_style.on, true)
        });
    }
    subtitles.extend(speech_items(s));
    subtitles.push(translate_item(s, video));
    let speeds = SPEEDS.iter().map(|v| radio(Action::Speed(*v), strings::speed_label(*v), (s.speed - v).abs() < 0.005)).collect();
    let aspects = Aspect::ALL.iter().map(|a| radio(Action::Aspect(*a), a.label(), s.aspect == *a)).collect();
    let mut spherical: Vec<Entry> = projection_choices()
        .into_iter()
        .map(|(choice, label)| radio(Action::Projection(choice), label, s.projection == choice))
        .collect();
    spherical.push(Entry::Separator);
    spherical.push(plain(Action::ToggleLevelHorizon, strings::text(Key::LevelHorizon), s.level_horizon, s.is_360 && s.can_level));
    spherical.push(plain(
        Action::ResetView,
        strings::menu_shortcut(strings::reset_view(), "R"),
        false,
        s.is_360,
    ));
    let playback = vec![
        Entry::Submenu { label: strings::menu_speed().into(), enabled: s.has_media, items: speeds },
        Entry::Submenu {
            label: menu_keys(strings::text(Key::MenuRepeat), &[Command::CycleRepeat]),
            enabled: s.has_media,
            items: REPEAT_MODES.into_iter().map(|(mode, key)| radio(Action::Repeat(mode), strings::text(key), s.repeat == mode)).collect(),
        },
        plain(Action::RepeatAb, menu_keys(strings::text(s.ab_loop.menu_key()), &[Command::RepeatAb]),
            s.ab_loop != AbLoop::Off, s.can_repeat_ab),
        plain(Action::ToggleShuffle, strings::text(Key::MenuShuffle), s.shuffled,
            s.has_media && !s.loading && s.playlist_count > 1),
        plain(Action::OpenPlaylist, menu_keys(strings::text(Key::PlaylistTitle), &[Command::ShowPlaylist]),
            false, s.has_media && !s.loading && s.playlist_count > 0 && !s.pip),
    ];
    let video_items = vec![
        Entry::Submenu {
            label: strings::menu_aspect().into(),
            enabled: video,
            items: aspects,
        },
        plain(Action::ToggleFillScreen, menu_keys(strings::text(Key::MenuFillScreen), &[Command::ToggleFillScreen]),
            s.fill_screen, flat_video),
        Entry::Submenu {
            label: strings::text(Key::MenuRotate).into(),
            enabled: flat_video,
            items: ROTATIONS.into_iter().map(|degrees| {
                Entry::Item {
                    action: Action::Rotate(degrees), label: format!("{degrees}°"),
                    checked: s.prefs.rotation.unwrap_or_default() == degrees, radio: true, enabled: flat_video,
                }
            }).collect(),
        },
        Entry::Submenu {
            label: strings::menu_360().into(),
            enabled: video,
            items: spherical,
        },
        Entry::Separator,
        plain(
            Action::Screenshot,
            strings::menu_shortcut(strings::menu_screenshot(), "Ctrl+S"),
            false,
            video,
        ),
    ];
    vec![
        Entry::Submenu {
            label: strings::menu_audio().into(),
            enabled: true,
            items: audio,
        },
        Entry::Submenu {
            label: strings::menu_subtitles().into(),
            enabled: true,
            items: subtitles,
        },
        Entry::Submenu {
            label: strings::menu_playback().into(),
            enabled: s.has_media,
            items: playback,
        },
        Entry::Submenu {
            label: strings::menu_video().into(),
            enabled: video,
            items: video_items,
        },
        Entry::Separator,
        plain(Action::ToggleTopmost, strings::always_on_top(), s.topmost || s.pip, !s.pip),
        plain(Action::TogglePip, strings::menu_shortcut(strings::picture_in_picture(), "I"), s.pip, video),
        Entry::Submenu { label: strings::text(strings::Key::MenuCast).into(), enabled: s.has_media, items: build_cast(&s.cast) },
        Entry::Separator,
        plain(
            Action::OpenFile,
            strings::menu_shortcut(strings::menu_open_file(), "Ctrl+O"),
            false,
            true,
        ),
        recent_menu(s),
        plain(
            Action::OpenSettings,
            strings::menu_shortcut(strings::menu_settings(), "Ctrl+,"),
            false,
            true,
        ),
        plain(Action::OpenAbout, strings::menu_about(), false, true),
    ]
}

// ---------------------------------------------------------------------------- native popup

/// Where the menu opens.
#[derive(Debug, Clone, Copy)]
pub struct Anchor {
    /// Screen position of the pointer or of the corner the menu grows from.
    pub x: i32,
    pub y: i32,
    /// When set, the menu opens above and to the left of `(x, y)` and avoids this screen rectangle.
    pub avoid: Option<RECT>,
    /// The list of TVs opens instead of the context menu (the cast button was pressed).
    pub cast: bool,
}

/// `&` starts a mnemonic in menu strings: double it so track titles show literally.
fn menu_text(label: &str) -> String {
    label.replace('&', "&&")
}

fn insert(menu: HMENU, position: u32, info: &MENUITEMINFOW) {
    // SAFETY: `info` is fully initialised and its string outlives the call.
    unsafe {
        let _ = InsertMenuItemW(menu, position, true, info);
    }
}

fn fill(menu: HMENU, entries: &[Entry], actions: &mut Vec<Action>) {
    for (position, entry) in entries.iter().enumerate() {
        let size = std::mem::size_of::<MENUITEMINFOW>() as u32;
        match entry {
            Entry::Separator => {
                let info = MENUITEMINFOW { cbSize: size, fMask: MIIM_FTYPE, fType: MFT_SEPARATOR, ..Default::default() };
                insert(menu, position as u32, &info);
            }
            Entry::Item { action, label, checked, radio, enabled } => {
                actions.push(action.clone());
                let mut text = wide(&menu_text(label));
                let mut state = windows::Win32::UI::WindowsAndMessaging::MENU_ITEM_STATE(0);
                if *checked {
                    state |= MFS_CHECKED;
                }
                if !*enabled {
                    state |= MFS_DISABLED;
                }
                let info = MENUITEMINFOW {
                    cbSize: size,
                    fMask: MIIM_FTYPE | MIIM_ID | MIIM_STATE | MIIM_STRING,
                    fType: if *radio { MFT_STRING | MFT_RADIOCHECK } else { MFT_STRING },
                    fState: state,
                    wID: actions.len() as u32,
                    dwTypeData: PWSTR(text.as_mut_ptr()),
                    ..Default::default()
                };
                insert(menu, position as u32, &info);
            }
            Entry::Submenu { label, enabled, items } => {
                // SAFETY: creating a popup menu that the parent owns from now on.
                let Ok(sub) = (unsafe { CreatePopupMenu() }) else { continue };
                fill(sub, items, actions);
                let mut text = wide(&menu_text(label));
                let info = MENUITEMINFOW {
                    cbSize: size,
                    fMask: MIIM_FTYPE | MIIM_STATE | MIIM_STRING | MIIM_SUBMENU,
                    fType: MFT_STRING,
                    fState: if *enabled { windows::Win32::UI::WindowsAndMessaging::MENU_ITEM_STATE(0) } else { MFS_DISABLED },
                    hSubMenu: sub,
                    dwTypeData: PWSTR(text.as_mut_ptr()),
                    ..Default::default()
                };
                insert(menu, position as u32, &info);
            }
        }
    }
}

/// Windows build number, 0 when it cannot be read.
fn windows_build() -> u32 {
    type RtlGetVersion = unsafe extern "system" fn(*mut OSVERSIONINFOW) -> i32;
    // SAFETY: ntdll is always loaded; the function has the documented signature.
    unsafe {
        let Ok(ntdll) = GetModuleHandleW(w!("ntdll.dll")) else { return 0 };
        let Some(f) = GetProcAddress(ntdll, PCSTR(c"RtlGetVersion".as_ptr().cast())) else { return 0 };
        let f: RtlGetVersion = std::mem::transmute(f);
        let mut v = OSVERSIONINFOW { dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
        if f(&mut v) == 0 { v.dwBuildNumber } else { 0 }
    }
}

/// Switches the process's popup menus to the dark theme (`SetPreferredAppMode(ForceDark)` and
/// `FlushMenuThemes`, ordinals 135 and 136 of `uxtheme.dll`, Windows 10 1903 and later). Any
/// failure leaves the menus light.
fn enable_dark_menus() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        if windows_build() < 18362 {
            return;
        }
        // SAFETY: both ordinals have been stable since 1903; the signatures are `int(int)` and `void()`.
        unsafe {
            let Ok(ux) = LoadLibraryW(w!("uxtheme.dll")) else { return };
            let set = GetProcAddress(ux, PCSTR(135usize as *const u8));
            let flush = GetProcAddress(ux, PCSTR(136usize as *const u8));
            if let (Some(set), Some(flush)) = (set, flush) {
                let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set);
                let flush: unsafe extern "system" fn() = std::mem::transmute(flush);
                set(2); // ForceDark
                flush();
            }
        }
    });
}

/// Shows the menu and returns the chosen action. Runs the menu's modal loop: call it without
/// holding the application state.
pub fn show(hwnd: HWND, entries: &[Entry], anchor: Anchor) -> Option<Action> {
    enable_dark_menus();
    // SAFETY: the menu is created, shown and destroyed here; every pointer outlives the calls.
    unsafe {
        let root = CreatePopupMenu().ok()?;
        let mut actions = Vec::new();
        fill(root, entries, &mut actions);
        let _ = SetForegroundWindow(hwnd);
        let mut flags = TPM_RETURNCMD | TPM_RIGHTBUTTON;
        let mut params = TPMPARAMS { cbSize: std::mem::size_of::<TPMPARAMS>() as u32, ..Default::default() };
        let exclude = match anchor.avoid {
            Some(r) => {
                flags |= TPM_RIGHTALIGN | TPM_BOTTOMALIGN;
                params.rcExclude = r;
                Some(&raw const params)
            }
            None => {
                flags |= TPM_LEFTALIGN | TPM_TOPALIGN;
                None
            }
        };
        let id = TrackPopupMenuEx(root, flags.0, anchor.x, anchor.y, hwnd, exclude).0;
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(root);
        let _ = SetFocus(Some(hwnd));
        usize::try_from(id).ok().and_then(|i| i.checked_sub(1)).and_then(|i| actions.into_iter().nth(i))
    }
}

#[cfg(test)]
mod tests;
