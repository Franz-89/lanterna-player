//! The menu as plain data (so it can be tested): the entries, their order, separators and check
//! marks. The same model feeds the context menu and the menu button of the title bar; `ui/menus.rs`
//! turns it into a `GMenu`. Mirrors `windows/src/menu.rs` minus what Linux does not have: "always
//! on top" (Wayland has no such request; the window menu of GNOME has it, and the app says so when
//! Picture-in-Picture starts).

use std::path::PathBuf;

use lanterna_core::{ProjectionOverride, Repeat, StereoLayout, SubtitleSize};

use crate::input::{self, Command};
use crate::recent::recent_name;
use crate::strings::{self, Key};
use crate::ui::AbLoop;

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
            Aspect::Wide16x9 => "16:9",
            Aspect::Standard4x3 => "4:3",
            Aspect::Cinema21x9 => "21:9",
            Aspect::Square => "1:1",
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

/// Speeds offered by the menu.
pub const SPEEDS: [f64; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];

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
    strings::text(match repeat {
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

/// The rotations of the Rotate submenu, in degrees clockwise.
pub const ROTATIONS: [u32; 4] = [0, 90, 180, 270];

/// What choosing an entry does.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Audio(i64),
    /// `None` turns subtitles off.
    Subtitle(Option<i64>),
    LoadSubtitles,
    /// The line that shows a delay: it only informs.
    DelayValue,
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

/// Everything the menu needs to know about the player.
#[derive(Debug, Clone, Default)]
pub struct MenuState {
    pub has_media: bool,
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
    /// The compact Picture-in-Picture window is on: no panels there.
    pub pip: bool,
    /// The open file is audio: no aspect ratio, 360 view or Picture-in-Picture.
    pub audio_file: bool,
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
}

/// The choices of the 360 submenu, in display order, with the key the menu action carries.
pub fn projection_choices() -> [(Option<ProjectionOverride>, &'static str, &'static str); 4] {
    let mono = StereoLayout::Mono;
    [
        (None, "auto", strings::projection_auto()),
        (
            Some(ProjectionOverride::Equirectangular { stereo: mono }),
            "on",
            strings::projection_on(),
        ),
        (
            Some(ProjectionOverride::Equirectangular180 { stereo: mono }),
            "on180",
            strings::projection_on_180(),
        ),
        (
            Some(ProjectionOverride::Flat),
            "off",
            strings::projection_off(),
        ),
    ]
}

/// The menu key of a 360 choice.
pub fn projection_key(choice: Option<ProjectionOverride>) -> &'static str {
    projection_choices()
        .into_iter()
        .find(|(c, _, _)| *c == choice)
        .map_or("auto", |(_, key, _)| key)
}

/// The entry that generates (or stops generating) subtitles, and the language of the speech.
fn speech_items(s: &MenuState) -> [Entry; 2] {
    let (label, enabled) = match s.speech.run {
        SpeechRun::Idle => (
            strings::text(Key::MenuSpeechGenerate).to_string(),
            s.can_generate,
        ),
        SpeechRun::Downloading(percent) => (
            strings::text_with(
                Key::MenuSpeechCancelDownload,
                &[("percent", &percent.to_string())],
            ),
            true,
        ),
        SpeechRun::Generating(percent) => (
            strings::text_with(Key::MenuSpeechStop, &[("percent", &percent.to_string())]),
            true,
        ),
    };
    let mut languages = vec![radio(
        Action::SpokenLanguage(None),
        strings::text(Key::SpeechLanguageAuto),
        s.speech.language.is_none(),
    )];
    languages.extend(crate::ui::LANGUAGES.iter().map(|code| {
        radio(
            Action::SpokenLanguage(Some((*code).to_string())),
            strings::language_name(code).unwrap_or(code),
            s.speech.language.as_deref() == Some(*code),
        )
    }));
    [
        plain(Action::SpeechToggle, label, enabled, None),
        Entry::Submenu {
            label: strings::text(Key::MenuSpeechLanguage).into(),
            enabled: true,
            items: languages,
        },
    ]
}

/// The entry that translates the selected subtitles into the target language, or stops that. When
/// the subtitles cannot be translated the entry stays, greyed, and says why.
fn translate_item(s: &MenuState) -> Entry {
    use crate::speech::logic::TranslateAvail;
    let t = &s.translate;
    let language = [("language", t.language.as_str())];
    let (label, enabled) = match t.run {
        TranslateRun::Downloading(percent) => (
            strings::text_with(
                Key::MenuSpeechCancelDownload,
                &[("percent", &percent.to_string())],
            ),
            true,
        ),
        TranslateRun::Translating(percent) => (
            strings::text_with(Key::MenuTranslateStop, &[("percent", &percent.to_string())]),
            true,
        ),
        TranslateRun::Idle => match t.avail {
            TranslateAvail::Ready => (
                strings::text_with(Key::MenuTranslate, &language),
                !s.audio_file,
            ),
            TranslateAvail::SameLanguage => {
                (strings::text_with(Key::MenuTranslateSame, &language), false)
            }
            TranslateAvail::Pictures => (
                strings::text_with(Key::MenuTranslatePictures, &language),
                false,
            ),
            TranslateAvail::NoSubtitle => {
                (strings::text_with(Key::MenuTranslate, &language), false)
            }
        },
    };
    plain(Action::TranslateToggle, label, enabled, None)
}

/// The 360 choice of a menu key.
pub fn projection_from_key(key: &str) -> Option<Option<ProjectionOverride>> {
    projection_choices()
        .into_iter()
        .find(|(_, k, _)| *k == key)
        .map(|(c, _, _)| c)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    /// `accel` is the shortcut shown next to the label (GTK accelerator syntax); it is only a hint,
    /// the key handler of the window does the work.
    Item {
        action: Action,
        label: String,
        checked: bool,
        radio: bool,
        enabled: bool,
        accel: Option<&'static str>,
    },
    Submenu {
        label: String,
        enabled: bool,
        items: Vec<Entry>,
    },
    Separator,
}

fn radio(action: Action, label: impl Into<String>, checked: bool) -> Entry {
    Entry::Item {
        action,
        label: label.into(),
        checked,
        radio: true,
        enabled: true,
        accel: None,
    }
}

/// A radio entry that can be greyed out.
fn radio_when(action: Action, label: impl Into<String>, checked: bool, enabled: bool) -> Entry {
    Entry::Item {
        action,
        label: label.into(),
        checked,
        radio: true,
        enabled,
        accel: None,
    }
}

/// A check entry.
fn toggle(
    action: Action,
    label: impl Into<String>,
    checked: bool,
    enabled: bool,
    accel: Option<&'static str>,
) -> Entry {
    Entry::Item {
        action,
        label: label.into(),
        checked,
        radio: false,
        enabled,
        accel,
    }
}

/// Milliseconds of a delay in seconds.
pub fn delay_millis(seconds: f64) -> i64 {
    (seconds * 1000.0).round() as i64
}

/// A label followed by the keys of `commands`, taken from the keyboard table the F1 panel shows.
fn menu_keys(label: &str, commands: &[Command]) -> String {
    let keys: Vec<String> = commands
        .iter()
        .filter_map(|cmd| input::BINDINGS.iter().find(|b| b.command == *cmd))
        .map(|b| input::caps(b, false).join("+"))
        .collect();
    strings::menu_keys(label, &keys.join(" / "))
}

/// The delay line and its reset, for the subtitles (`audio` false) or the audio track.
fn delay_items(delay: f64, audio: bool, enabled: bool) -> [Entry; 2] {
    let value = strings::text_with(
        Key::MenuDelay,
        &[("value", &strings::delay_ms(delay_millis(delay)))],
    );
    let (keys, reset) = if audio {
        (
            [Command::AudioDelay(-50), Command::AudioDelay(50)],
            Action::ResetAudioDelay,
        )
    } else {
        (
            [Command::SubtitleDelay(-100), Command::SubtitleDelay(100)],
            Action::ResetSubtitleDelay,
        )
    };
    [
        plain(Action::DelayValue, menu_keys(&value, &keys), false, None),
        plain(reset, strings::reset_delay(), enabled && delay != 0.0, None),
    ]
}

fn output_devices(s: &MenuState) -> Vec<Entry> {
    let mut items = vec![radio(
        Action::OutputDevice(None),
        strings::output_device_default(),
        s.audio_device.is_none(),
    )];
    for device in s.audio_devices.iter().filter(|d| d.name != "auto") {
        items.push(radio(
            Action::OutputDevice(Some(device.name.clone())),
            device.description.clone(),
            s.audio_device.as_ref() == Some(&device.name),
        ));
    }
    items
}

fn recent_menu(s: &MenuState) -> Entry {
    let enabled = s.remember_recent && !s.recent.is_empty();
    let mut items = Vec::new();
    if enabled {
        items.extend(s.recent.iter().take(10).map(|path| {
            plain(
                Action::OpenRecent(path.clone()),
                recent_name(path),
                true,
                None,
            )
        }));
        items.push(Entry::Separator);
    }
    items.push(plain(
        Action::ClearRecent,
        strings::clear_recent(),
        enabled,
        None,
    ));
    Entry::Submenu {
        label: strings::menu_open_recent().into(),
        enabled,
        items,
    }
}

fn plain(
    action: Action,
    label: impl Into<String>,
    enabled: bool,
    accel: Option<&'static str>,
) -> Entry {
    Entry::Item {
        action,
        label: label.into(),
        checked: false,
        radio: false,
        enabled,
        accel,
    }
}

/// The entries of the cast list: the TVs (or a stop entry while casting), then the search.
pub fn build_cast(c: &CastMenu) -> Vec<Entry> {
    let mut entries = Vec::new();
    if c.casting {
        entries.push(plain(
            Action::CastStop,
            strings::text(strings::Key::MenuCastStop),
            true,
            None,
        ));
    } else if c.devices.is_empty() {
        entries.push(plain(
            Action::CastSearch,
            strings::text(strings::Key::MenuCastNone),
            false,
            None,
        ));
    } else {
        for d in &c.devices {
            let label = if d.model.is_empty() {
                d.name.clone()
            } else {
                format!("{} \u{b7} {}", d.name, d.model)
            };
            entries.push(plain(Action::CastTo(d.id), label, true, None));
        }
    }
    entries.push(Entry::Separator);
    if c.searching {
        entries.push(plain(
            Action::CastSearch,
            strings::text(strings::Key::MenuCastSearching),
            false,
            None,
        ));
    } else {
        entries.push(plain(
            Action::CastSearch,
            strings::text(strings::Key::MenuCastSearch),
            true,
            None,
        ));
    }
    entries
}

/// The entries of the menu for `s`, in display order.
pub fn build(s: &MenuState) -> Vec<Entry> {
    let video = s.has_media && !s.audio_file;
    // Fill screen and rotation do not apply to a sphere, which has its own view.
    let flat_video = video && !s.is_360 && !s.loading;
    let mut audio: Vec<Entry> = if s.audio.is_empty() {
        vec![plain(
            Action::Audio(0),
            strings::menu_no_tracks(),
            false,
            None,
        )]
    } else {
        s.audio
            .iter()
            .map(|t| {
                radio(
                    Action::Audio(t.id),
                    t.label.clone(),
                    s.audio_current == Some(t.id),
                )
            })
            .collect()
    };
    audio.push(Entry::Separator);
    audio.extend(delay_items(
        s.audio_delay,
        true,
        s.has_media && !s.audio.is_empty(),
    ));
    audio.push(Entry::Submenu {
        label: strings::menu_output_device().into(),
        enabled: true,
        items: output_devices(s),
    });
    audio.push(toggle(
        Action::ToggleClearerDialogue,
        strings::clearer_dialogue(),
        s.clearer_dialogue,
        true,
        Some("d"),
    ));
    let mut subtitles = vec![radio_when(
        Action::Subtitle(None),
        strings::subtitles_none(),
        s.subtitle_current.is_none(),
        video,
    )];
    subtitles.extend(s.subtitles.iter().map(|t| {
        radio(
            Action::Subtitle(Some(t.id)),
            t.label.clone(),
            s.subtitle_current == Some(t.id),
        )
    }));
    subtitles.push(Entry::Separator);
    subtitles.push(plain(
        Action::LoadSubtitles,
        strings::load_subtitles(),
        video,
        None,
    ));
    subtitles.extend(delay_items(s.sub_delay, false, video));
    subtitles.push(Entry::Submenu {
        label: strings::subtitle_size().into(),
        enabled: true,
        items: SUBTITLE_SIZES
            .into_iter()
            .map(|(size, key)| {
                radio(
                    Action::SubtitleSize(size),
                    strings::text(key),
                    size == s.subtitle_size,
                )
            })
            .collect(),
    });
    subtitles.push(toggle(
        Action::ToggleSubtitleBackground,
        strings::subtitle_background(),
        s.subtitle_background,
        true,
        None,
    ));
    if s.sub_style.shown {
        subtitles.push(if s.sub_style.no_encoder {
            toggle(
                Action::ToggleKeepSubStyle,
                strings::text(Key::MenuKeepSubStyleNoEncoder),
                false,
                false,
                None,
            )
        } else {
            toggle(
                Action::ToggleKeepSubStyle,
                strings::text(Key::MenuKeepSubStyle),
                s.sub_style.on,
                true,
                None,
            )
        });
    }
    subtitles.extend(speech_items(s));
    subtitles.push(translate_item(s));
    let speeds = SPEEDS
        .iter()
        .map(|v| {
            radio(
                Action::Speed(*v),
                strings::speed_label(*v),
                (s.speed - v).abs() < 0.005,
            )
        })
        .collect();
    let aspects = Aspect::ALL
        .iter()
        .map(|a| radio(Action::Aspect(*a), a.label(), s.aspect == *a))
        .collect();
    let mut spherical: Vec<Entry> = projection_choices()
        .into_iter()
        .map(|(choice, _, label)| radio(Action::Projection(choice), label, s.projection == choice))
        .collect();
    spherical.push(Entry::Separator);
    spherical.push(toggle(
        Action::ToggleLevelHorizon,
        strings::text(strings::Key::LevelHorizon),
        s.level_horizon,
        s.is_360 && s.can_level,
        None,
    ));
    spherical.push(plain(
        Action::ResetView,
        strings::reset_view(),
        s.is_360,
        Some("r"),
    ));
    let playback = vec![
        Entry::Submenu {
            label: strings::menu_speed().into(),
            enabled: s.has_media,
            items: speeds,
        },
        Entry::Submenu {
            label: menu_keys(strings::menu_repeat(), &[Command::CycleRepeat]),
            enabled: s.has_media,
            items: REPEAT_MODES
                .into_iter()
                .map(|(mode, key)| {
                    radio(Action::Repeat(mode), strings::text(key), s.repeat == mode)
                })
                .collect(),
        },
        toggle(
            Action::RepeatAb,
            strings::text(s.ab_loop.menu_key()),
            s.ab_loop != AbLoop::Off,
            s.can_repeat_ab,
            Some("b"),
        ),
        toggle(
            Action::ToggleShuffle,
            strings::text(strings::Key::MenuShuffle),
            s.shuffled,
            s.has_media && !s.loading && s.playlist_count > 1,
            None,
        ),
        plain(
            Action::OpenPlaylist,
            strings::text(strings::Key::PlaylistTitle),
            s.has_media && !s.loading && s.playlist_count > 0 && !s.pip,
            Some("<Control>p"),
        ),
    ];
    let video_items = vec![
        Entry::Submenu {
            label: strings::menu_aspect().into(),
            enabled: video,
            items: aspects,
        },
        toggle(
            Action::ToggleFillScreen,
            strings::text(strings::Key::MenuFillScreen),
            s.fill_screen,
            flat_video,
            Some("z"),
        ),
        Entry::Submenu {
            label: strings::text(strings::Key::MenuRotate).into(),
            enabled: flat_video,
            items: ROTATIONS
                .into_iter()
                .map(|degrees| {
                    radio_when(
                        Action::Rotate(degrees),
                        format!("{degrees}\u{b0}"),
                        s.rotation == degrees,
                        flat_video,
                    )
                })
                .collect(),
        },
        Entry::Submenu {
            label: strings::menu_360().into(),
            enabled: video,
            items: spherical,
        },
        Entry::Separator,
        plain(
            Action::Screenshot,
            strings::text(strings::Key::MenuScreenshot),
            video,
            Some("<Control>s"),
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
        plain(
            Action::TogglePip,
            strings::picture_in_picture(),
            video,
            Some("i"),
        ),
        Entry::Submenu {
            label: strings::text(strings::Key::MenuCast).into(),
            enabled: s.has_media,
            items: build_cast(&s.cast),
        },
        Entry::Separator,
        plain(
            Action::OpenFile,
            strings::menu_open_file(),
            true,
            Some("<Control>o"),
        ),
        recent_menu(s),
        plain(
            Action::OpenSettings,
            strings::menu_settings(),
            !s.pip,
            Some("<Control>comma"),
        ),
        plain(Action::OpenAbout, strings::menu_about(), !s.pip, None),
    ]
}

#[cfg(test)]
mod tests;
