//! Keyboard mapping: virtual keys to application commands (the table of the specification).
//!
//! Every binding is one row of [`BINDINGS`]. `map_key` and `map_char` look the keys up in it, and
//! the shortcuts panel (F1) is generated from the same rows, so the two cannot drift apart.

use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_ADD, VK_APPS, VK_BACK, VK_DOWN, VK_ESCAPE, VK_F1, VK_F10, VK_F11, VK_LEFT,
    VK_NEXT, VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PLUS, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SNAPSHOT,
    VK_SPACE, VK_SUBTRACT, VK_TAB, VK_UP,
};

use crate::strings::{self, Key as Text};

/// Everything the user can ask for with the keyboard (and, for some, the mouse).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    TogglePause,
    ToggleFullscreen,
    LeaveFullscreen,
    /// Seek by a fixed number of seconds.
    SeekSecs(f64),
    /// Seek by `settings.seek_step_secs` in the direction of the sign.
    SeekStep(i32),
    /// Shift+arrow: one frame while paused, otherwise one minute.
    FrameOrMinute(i32),
    /// Volume in steps of `settings.volume_step`.
    VolumeStep(i32),
    ToggleMute,
    /// Speed in steps of 0.25.
    SpeedStep(i32),
    SpeedReset,
    NextChapter,
    PreviousChapter,
    NextFile,
    PreviousFile,
    CycleSubtitles,
    CycleAudio,
    SubtitleDelay(i64),
    AudioDelay(i64),
    ToggleClearerDialogue,
    CycleRepeat,
    RepeatAb,
    ToggleFillScreen,
    ShowPlaylist,
    OpenFile,
    Screenshot,
    Quit,
    /// Context menu at the keyboard-friendly spot (menu key, Shift+F10).
    ShowMenu,
    /// Ctrl+, : the settings panel.
    OpenSettings,
    /// F1: the keyboard shortcuts panel (toggles).
    ShowShortcuts,
    /// I: compact always-on-top window.
    TogglePip,
    /// Tab / Shift+Tab: move the keyboard focus ring.
    MoveFocus { backwards: bool },
    /// Space / Enter on a focused control.
    ActivateFocused,
    /// Ctrl+arrows (360 video): turn the view by steps of 15 degrees, `yaw` right (+) and `pitch` up (+).
    LookStep { yaw: i32, pitch: i32 },
    /// Ctrl+Plus / Ctrl+Minus (360 video): narrower (+1) or wider (-1) field of view.
    ZoomView(i32),
    /// R (360 video): back to the initial view.
    ResetView,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// The heading a binding is listed under in the shortcuts panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Topic {
    Playback,
    Seeking,
    Volume,
    Subtitles,
    Window,
    Video,
    View360,
    General,
    Focus,
}

impl Topic {
    /// Display order of the panel.
    pub const ALL: [Topic; 9] = [
        Topic::Playback,
        Topic::Seeking,
        Topic::Volume,
        Topic::Subtitles,
        Topic::Window,
        Topic::Video,
        Topic::View360,
        Topic::General,
        Topic::Focus,
    ];

    pub fn title(self) -> &'static str {
        strings::text(match self {
            Topic::Playback => Text::MenuPlayback,
            Topic::Seeking => Text::ShortcutsSeeking,
            Topic::Volume => Text::ShortcutsVolume,
            Topic::Subtitles => Text::MenuSubtitles,
            Topic::Window => Text::ShortcutsWindow,
            Topic::Video => Text::MenuVideo,
            Topic::View360 => Text::Menu360,
            Topic::General => Text::ShortcutsGeneral,
            Topic::Focus => Text::ShortcutsFocus,
        })
    }
}

/// Which modifier a binding needs. `None` ignores Shift (Shift+K is still K); `Shift` is tried first
/// while Shift is held, so Shift+Left (frame step) wins over plain Left (seek).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modifier {
    None,
    Shift,
    Ctrl,
    Alt,
}

/// A condition on the keyboard focus ring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    Always,
    /// Only while a control has the keyboard focus.
    Focused,
    /// Only while no control has the keyboard focus.
    Unfocused,
}

impl When {
    fn holds(self, focus_active: bool) -> bool {
        match self {
            When::Always => true,
            When::Focused => focus_active,
            When::Unfocused => !focus_active,
        }
    }

    #[cfg(test)]
    fn overlaps(self, other: When) -> bool {
        self == When::Always || other == When::Always || self == other
    }
}

/// The physical key of a binding: a virtual key, or a character (`[` and `]` need different keys on different keyboards).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyCode {
    Vk(VIRTUAL_KEY),
    Char(char),
}

/// One row of the keyboard table.
#[derive(Debug, Clone, Copy)]
pub struct Binding {
    pub key: KeyCode,
    pub modifier: Modifier,
    pub when: When,
    pub command: Command,
    pub topic: Topic,
    /// What the shortcut does, in the user's language. Bindings of one topic with the same text share a line.
    pub text: Text,
}

const fn letter(c: char) -> VIRTUAL_KEY {
    VIRTUAL_KEY(c as u16)
}

const fn row(
    key: VIRTUAL_KEY,
    modifier: Modifier,
    command: Command,
    topic: Topic,
    text: Text,
) -> Binding {
    Binding {
        key: KeyCode::Vk(key),
        modifier,
        when: When::Always,
        command,
        topic,
        text,
    }
}

const fn row_when(
    key: VIRTUAL_KEY,
    when: When,
    command: Command,
    topic: Topic,
    text: Text,
) -> Binding {
    Binding {
        key: KeyCode::Vk(key),
        modifier: Modifier::None,
        when,
        command,
        topic,
        text,
    }
}

const fn row_char(c: char, command: Command, topic: Topic, text: Text) -> Binding {
    Binding {
        key: KeyCode::Char(c),
        modifier: Modifier::None,
        when: When::Always,
        command,
        topic,
        text,
    }
}

use Command as C;
use Modifier::{Alt, Ctrl, None as Plain, Shift};
use Topic as T;

/// The keyboard table: the single source of `map_key`, `map_char` and the shortcuts panel.
pub static BINDINGS: &[Binding] = &[
    // Playback
    row_when(
        VK_SPACE,
        When::Unfocused,
        C::TogglePause,
        T::Playback,
        Text::ShortcutPlayPause,
    ),
    row(
        letter('K'),
        Plain,
        C::TogglePause,
        T::Playback,
        Text::ShortcutPlayPause,
    ),
    row_char('[', C::SpeedStep(-1), T::Playback, Text::ShortcutSpeedDown),
    row_char(']', C::SpeedStep(1), T::Playback, Text::ShortcutSpeedUp),
    row(letter('R'), Ctrl, C::CycleRepeat, T::Playback, Text::ShortcutRepeat),
    row(letter('B'), Plain, C::RepeatAb, T::Playback, Text::ShortcutRepeatAb),
    row(letter('P'), Ctrl, C::ShowPlaylist, T::Playback, Text::ShortcutPlaylist),
    row(letter('Z'), Plain, C::ToggleFillScreen, T::Video, Text::ShortcutFillScreen),
    row(
        VK_BACK,
        Plain,
        C::SpeedReset,
        T::Playback,
        Text::ShortcutSpeedReset,
    ),
    row(
        VK_PRIOR,
        Plain,
        C::PreviousChapter,
        T::Playback,
        Text::ShortcutPreviousChapter,
    ),
    row(
        VK_NEXT,
        Plain,
        C::NextChapter,
        T::Playback,
        Text::ShortcutNextChapter,
    ),
    row(
        letter('P'),
        Plain,
        C::PreviousFile,
        T::Playback,
        Text::AccPrevious,
    ),
    row(letter('N'), Plain, C::NextFile, T::Playback, Text::AccNext),
    // Seeking
    row(
        VK_LEFT,
        Plain,
        C::SeekStep(-1),
        T::Seeking,
        Text::ShortcutSeekBack,
    ),
    row(
        VK_RIGHT,
        Plain,
        C::SeekStep(1),
        T::Seeking,
        Text::ShortcutSeekForward,
    ),
    row(
        letter('J'),
        Plain,
        C::SeekSecs(-10.0),
        T::Seeking,
        Text::ShortcutBack10,
    ),
    row(
        letter('L'),
        Plain,
        C::SeekSecs(10.0),
        T::Seeking,
        Text::ShortcutForward10,
    ),
    row(
        VK_LEFT,
        Shift,
        C::FrameOrMinute(-1),
        T::Seeking,
        Text::ShortcutFrameBack,
    ),
    row(
        VK_RIGHT,
        Shift,
        C::FrameOrMinute(1),
        T::Seeking,
        Text::ShortcutFrameForward,
    ),
    // Volume and audio
    row(
        VK_UP,
        Plain,
        C::VolumeStep(1),
        T::Volume,
        Text::ShortcutVolumeUp,
    ),
    row(
        VK_DOWN,
        Plain,
        C::VolumeStep(-1),
        T::Volume,
        Text::ShortcutVolumeDown,
    ),
    row(
        letter('M'),
        Plain,
        C::ToggleMute,
        T::Volume,
        Text::ShortcutMute,
    ),
    row(
        letter('A'),
        Plain,
        C::CycleAudio,
        T::Volume,
        Text::ShortcutCycleAudio,
    ),
    row(letter('G'), Shift, C::AudioDelay(-50), T::Volume, Text::ShortcutAudioDelay),
    row(letter('H'), Shift, C::AudioDelay(50), T::Volume, Text::ShortcutAudioDelay),
    row(letter('D'), Plain, C::ToggleClearerDialogue, T::Volume, Text::ClearerDialogue),
    // Subtitles
    row(
        letter('S'),
        Plain,
        C::CycleSubtitles,
        T::Subtitles,
        Text::ShortcutCycleSubtitles,
    ),
    row(letter('G'), Plain, C::SubtitleDelay(-100), T::Subtitles, Text::ShortcutSubDelay),
    row(letter('H'), Plain, C::SubtitleDelay(100), T::Subtitles, Text::ShortcutSubDelay),
    // Window
    row_when(
        VK_RETURN,
        When::Unfocused,
        C::ToggleFullscreen,
        T::Window,
        Text::AccFullscreen,
    ),
    row(
        VK_RETURN,
        Alt,
        C::ToggleFullscreen,
        T::Window,
        Text::AccFullscreen,
    ),
    row(
        VK_F11,
        Plain,
        C::ToggleFullscreen,
        T::Window,
        Text::AccFullscreen,
    ),
    row(
        letter('F'),
        Plain,
        C::ToggleFullscreen,
        T::Window,
        Text::AccFullscreen,
    ),
    row(
        VK_ESCAPE,
        Plain,
        C::LeaveFullscreen,
        T::Window,
        Text::AccWindowed,
    ),
    row(
        letter('I'),
        Plain,
        C::TogglePip,
        T::Window,
        Text::PictureInPicture,
    ),
    // 360 video
    row(
        VK_LEFT,
        Ctrl,
        C::LookStep { yaw: -1, pitch: 0 },
        T::View360,
        Text::ShortcutLook,
    ),
    row(
        VK_RIGHT,
        Ctrl,
        C::LookStep { yaw: 1, pitch: 0 },
        T::View360,
        Text::ShortcutLook,
    ),
    row(
        VK_UP,
        Ctrl,
        C::LookStep { yaw: 0, pitch: 1 },
        T::View360,
        Text::ShortcutLook,
    ),
    row(
        VK_DOWN,
        Ctrl,
        C::LookStep { yaw: 0, pitch: -1 },
        T::View360,
        Text::ShortcutLook,
    ),
    row(
        VK_OEM_PLUS,
        Ctrl,
        C::ZoomView(1),
        T::View360,
        Text::ShortcutZoomIn,
    ),
    row(
        VK_ADD,
        Ctrl,
        C::ZoomView(1),
        T::View360,
        Text::ShortcutZoomIn,
    ),
    row(
        VK_OEM_MINUS,
        Ctrl,
        C::ZoomView(-1),
        T::View360,
        Text::ShortcutZoomOut,
    ),
    row(
        VK_SUBTRACT,
        Ctrl,
        C::ZoomView(-1),
        T::View360,
        Text::ShortcutZoomOut,
    ),
    row(
        letter('R'),
        Plain,
        C::ResetView,
        T::View360,
        Text::ResetView,
    ),
    // General
    row(letter('O'), Ctrl, C::OpenFile, T::General, Text::OpenFile),
    row(
        letter('S'),
        Ctrl,
        C::Screenshot,
        T::General,
        Text::MenuScreenshot,
    ),
    row(
        VK_SNAPSHOT,
        Plain,
        C::Screenshot,
        T::General,
        Text::MenuScreenshot,
    ),
    row(
        VK_OEM_COMMA,
        Ctrl,
        C::OpenSettings,
        T::General,
        Text::SettingsTitle,
    ),
    row(
        VK_F1,
        Plain,
        C::ShowShortcuts,
        T::General,
        Text::ShortcutsTitle,
    ),
    row(
        VK_APPS,
        Plain,
        C::ShowMenu,
        T::General,
        Text::ShortcutContextMenu,
    ),
    row(
        VK_F10,
        Shift,
        C::ShowMenu,
        T::General,
        Text::ShortcutContextMenu,
    ),
    row(letter('Q'), Plain, C::Quit, T::General, Text::ShortcutQuit),
    row(letter('W'), Ctrl, C::Quit, T::General, Text::ShortcutQuit),
    // Keyboard focus
    row(
        VK_TAB,
        Plain,
        C::MoveFocus { backwards: false },
        T::Focus,
        Text::ShortcutMoveFocus,
    ),
    row(
        VK_TAB,
        Shift,
        C::MoveFocus { backwards: true },
        T::Focus,
        Text::ShortcutMoveFocus,
    ),
    row_when(
        VK_SPACE,
        When::Focused,
        C::ActivateFocused,
        T::Focus,
        Text::ShortcutActivate,
    ),
    row_when(
        VK_RETURN,
        When::Focused,
        C::ActivateFocused,
        T::Focus,
        Text::ShortcutActivate,
    ),
];

/// Maps a key press to a command. `focus_active` is true while a control has the keyboard focus.
pub fn map_key(vk: VIRTUAL_KEY, m: Mods, focus_active: bool) -> Option<Command> {
    // Alt and Ctrl bindings ignore Shift; with Shift alone the Shift rows come before the plain ones.
    let passes: &[Modifier] = if m.alt {
        &[Alt]
    } else if m.ctrl {
        &[Ctrl]
    } else if m.shift {
        &[Shift, Plain]
    } else {
        &[Plain]
    };
    passes.iter().find_map(|pass| {
        BINDINGS
            .iter()
            .find(|b| b.modifier == *pass && b.key == KeyCode::Vk(vk) && b.when.holds(focus_active))
            .map(|b| b.command)
    })
}

/// Layout-independent characters: `[` and `]` need different keys on different keyboards.
pub fn map_char(c: char) -> Option<Command> {
    BINDINGS
        .iter()
        .find(|b| b.key == KeyCode::Char(c))
        .map(|b| b.command)
}

/// The key caps of a binding, modifier first: `["Ctrl", "O"]`. With `spoken` the arrows are words, for
/// assistive technology; otherwise they are symbols.
pub fn caps(b: &Binding, spoken: bool) -> Vec<String> {
    let mut caps = Vec::with_capacity(2);
    match b.modifier {
        Modifier::None => {}
        Modifier::Shift => caps.push(strings::text(Text::KeyShift).to_string()),
        Modifier::Ctrl => caps.push(strings::text(Text::KeyCtrl).to_string()),
        Modifier::Alt => caps.push(strings::text(Text::KeyAlt).to_string()),
    }
    caps.push(match b.key {
        KeyCode::Char(c) => c.to_string(),
        KeyCode::Vk(vk) => vk_name(vk, spoken),
    });
    caps
}

/// Adds menu shortcuts from the same bindings shown by F1.
pub fn menu_keys(label: &str, commands: &[Command]) -> String {
    let keys: Vec<_> = commands.iter().filter_map(|cmd| BINDINGS.iter().find(|b| b.command == *cmd))
        .map(|b| caps(b, false).join("+")).collect();
    strings::menu_shortcut(label, &keys.join(" / "))
}

fn vk_name(vk: VIRTUAL_KEY, spoken: bool) -> String {
    let arrow = |symbol: &str, word: Text| {
        if spoken {
            strings::text(word).to_string()
        } else {
            symbol.to_string()
        }
    };
    let text = |key: Text| strings::text(key).to_string();
    match vk {
        VK_LEFT => arrow("\u{2190}", Text::KeyLeft),
        VK_RIGHT => arrow("\u{2192}", Text::KeyRight),
        VK_UP => arrow("\u{2191}", Text::KeyUp),
        VK_DOWN => arrow("\u{2193}", Text::KeyDown),
        VK_SPACE => text(Text::KeySpace),
        VK_RETURN => text(Text::KeyEnter),
        VK_ESCAPE => text(Text::KeyEsc),
        VK_BACK => text(Text::KeyBackspace),
        VK_TAB => text(Text::KeyTab),
        VK_PRIOR => text(Text::KeyPageUp),
        VK_NEXT => text(Text::KeyPageDown),
        VK_SNAPSHOT => text(Text::KeyPrintScreen),
        VK_APPS => text(Text::KeyMenu),
        VK_OEM_COMMA => ",".to_string(),
        VK_OEM_PLUS | VK_ADD => "+".to_string(),
        VK_OEM_MINUS | VK_SUBTRACT => "-".to_string(),
        v if (0x70..=0x87).contains(&v.0) => format!("F{}", v.0 - 0x6F),
        v => char::from_u32(u32::from(v.0)).map_or_else(String::new, |c| c.to_string()),
    }
}

/// Next speed for a step of `steps` quarter units, clamped to 0.25..=4.
pub fn stepped_speed(current: f64, steps: i32) -> f64 {
    let quarters = (current * 4.0).round() + f64::from(steps);
    (quarters / 4.0).clamp(0.25, 4.0)
}

/// Next volume for `steps` steps of `step` percent, clamped to 0..=130.
pub fn stepped_volume(current: f64, steps: i32, step: u32) -> f64 {
    (current + f64::from(steps) * f64::from(step)).clamp(0.0, 130.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(c: char) -> VIRTUAL_KEY {
        VIRTUAL_KEY(c as u16)
    }
    const NONE: Mods = Mods { ctrl: false, shift: false, alt: false };
    const SHIFT: Mods = Mods { ctrl: false, shift: true, alt: false };
    const CTRL: Mods = Mods { ctrl: true, shift: false, alt: false };

    #[test]
    fn follows_the_specification_table() {
        assert_eq!(map_key(VK_SPACE, NONE, false), Some(Command::TogglePause));
        assert_eq!(map_key(key('K'), NONE, false), Some(Command::TogglePause));
        assert_eq!(map_key(key('F'), NONE, false), Some(Command::ToggleFullscreen));
        assert_eq!(map_key(VK_RETURN, NONE, false), Some(Command::ToggleFullscreen));
        assert_eq!(map_key(VK_ESCAPE, NONE, false), Some(Command::LeaveFullscreen));
        assert_eq!(map_key(VK_LEFT, NONE, false), Some(Command::SeekStep(-1)));
        assert_eq!(map_key(VK_RIGHT, NONE, false), Some(Command::SeekStep(1)));
        assert_eq!(map_key(VK_LEFT, SHIFT, false), Some(Command::FrameOrMinute(-1)));
        assert_eq!(map_key(VK_RIGHT, SHIFT, false), Some(Command::FrameOrMinute(1)));
        assert_eq!(map_key(key('J'), NONE, false), Some(Command::SeekSecs(-10.0)));
        assert_eq!(map_key(key('L'), NONE, false), Some(Command::SeekSecs(10.0)));
        assert_eq!(map_key(VK_UP, NONE, false), Some(Command::VolumeStep(1)));
        assert_eq!(map_key(VK_DOWN, NONE, false), Some(Command::VolumeStep(-1)));
        assert_eq!(map_key(key('M'), NONE, false), Some(Command::ToggleMute));
        assert_eq!(map_key(VK_BACK, NONE, false), Some(Command::SpeedReset));
        assert_eq!(map_key(VK_PRIOR, NONE, false), Some(Command::PreviousChapter));
        assert_eq!(map_key(VK_NEXT, NONE, false), Some(Command::NextChapter));
        assert_eq!(map_key(key('N'), NONE, false), Some(Command::NextFile));
        assert_eq!(map_key(key('P'), NONE, false), Some(Command::PreviousFile));
        assert_eq!(map_key(key('S'), NONE, false), Some(Command::CycleSubtitles));
        assert_eq!(map_key(key('A'), NONE, false), Some(Command::CycleAudio));
        assert_eq!(map_key(key('O'), CTRL, false), Some(Command::OpenFile));
        assert_eq!(map_key(key('S'), CTRL, false), Some(Command::Screenshot));
        assert_eq!(map_key(VK_SNAPSHOT, NONE, false), Some(Command::Screenshot));
        assert_eq!(map_key(key('Q'), NONE, false), Some(Command::Quit));
        assert_eq!(map_key(key('W'), CTRL, false), Some(Command::Quit));
        assert_eq!(map_key(key('I'), NONE, false), Some(Command::TogglePip));
        assert_eq!(map_key(VK_OEM_COMMA, CTRL, false), Some(Command::OpenSettings));
        assert_eq!(map_key(VK_APPS, NONE, false), Some(Command::ShowMenu));
        assert_eq!(map_key(VK_F10, SHIFT, false), Some(Command::ShowMenu));
    }

    #[test]
    fn ignores_unmapped_and_modified_keys() {
        assert_eq!(map_key(key('Y'), NONE, false), None);
        assert_eq!(map_key(key('F'), CTRL, false), None);
        assert_eq!(map_key(key('K'), CTRL, false), None);
        assert_eq!(map_key(VK_PRIOR, CTRL, false), None);
        assert_eq!(map_key(key('R'), Mods { alt: true, ..NONE }, false), None);
        assert_eq!(map_key(VK_RETURN, Mods { alt: true, ..NONE }, false), Some(Command::ToggleFullscreen));
        assert_eq!(map_key(key('F'), Mods { alt: true, ..NONE }, false), None);
    }

    #[test]
    fn view_keys_for_360_video() {
        assert_eq!(map_key(VK_LEFT, CTRL, false), Some(Command::LookStep { yaw: -1, pitch: 0 }));
        assert_eq!(map_key(VK_RIGHT, CTRL, false), Some(Command::LookStep { yaw: 1, pitch: 0 }));
        assert_eq!(map_key(VK_UP, CTRL, false), Some(Command::LookStep { yaw: 0, pitch: 1 }));
        assert_eq!(map_key(VK_DOWN, CTRL, false), Some(Command::LookStep { yaw: 0, pitch: -1 }));
        assert_eq!(map_key(VK_OEM_PLUS, CTRL, false), Some(Command::ZoomView(1)));
        assert_eq!(map_key(VK_OEM_MINUS, CTRL, false), Some(Command::ZoomView(-1)));
        assert_eq!(map_key(VK_ADD, CTRL, false), Some(Command::ZoomView(1)));
        assert_eq!(map_key(VK_SUBTRACT, CTRL, false), Some(Command::ZoomView(-1)));
        assert_eq!(map_key(key('R'), NONE, false), Some(Command::ResetView));
        // the plain arrows keep seeking and the volume
        assert_eq!(map_key(VK_LEFT, NONE, false), Some(Command::SeekStep(-1)));
        assert_eq!(map_key(VK_UP, NONE, false), Some(Command::VolumeStep(1)));
    }

    #[test]
    fn focus_changes_what_space_and_enter_do() {
        assert_eq!(map_key(VK_SPACE, NONE, true), Some(Command::ActivateFocused));
        assert_eq!(map_key(VK_RETURN, NONE, true), Some(Command::ActivateFocused));
        assert_eq!(map_key(VK_TAB, NONE, false), Some(Command::MoveFocus { backwards: false }));
        assert_eq!(map_key(VK_TAB, SHIFT, false), Some(Command::MoveFocus { backwards: true }));
    }

    #[test]
    fn brackets_adjust_speed() {
        assert_eq!(map_char('['), Some(Command::SpeedStep(-1)));
        assert_eq!(map_char(']'), Some(Command::SpeedStep(1)));
        assert_eq!(map_char('x'), None);
    }

    #[test]
    fn speed_and_volume_stepping() {
        assert_eq!(stepped_speed(1.0, 1), 1.25);
        assert_eq!(stepped_speed(1.0, -1), 0.75);
        assert_eq!(stepped_speed(0.25, -1), 0.25);
        assert_eq!(stepped_speed(4.0, 1), 4.0);
        assert_eq!(stepped_speed(1.1, 1), 1.25, "snaps to quarter steps");
        assert_eq!(stepped_volume(100.0, 1, 5), 105.0);
        assert_eq!(stepped_volume(128.0, 1, 5), 130.0);
        assert_eq!(stepped_volume(2.0, -1, 5), 0.0);
    }

    fn mods_of(m: Modifier) -> Mods {
        Mods {
            ctrl: m == Modifier::Ctrl,
            shift: m == Modifier::Shift,
            alt: m == Modifier::Alt,
        }
    }

    #[test]
    fn every_table_row_maps_back_to_its_command() {
        for b in BINDINGS {
            let got = match b.key {
                KeyCode::Vk(vk) => map_key(vk, mods_of(b.modifier), b.when == When::Focused),
                KeyCode::Char(c) => map_char(c),
            };
            assert_eq!(got, Some(b.command), "{b:?}");
        }
    }

    #[test]
    fn no_two_rows_conflict() {
        for (i, a) in BINDINGS.iter().enumerate() {
            for b in &BINDINGS[i + 1..] {
                let same_keys = a.key == b.key && a.modifier == b.modifier;
                assert!(
                    !(same_keys && a.when.overlaps(b.when)),
                    "{a:?} conflicts with {b:?}"
                );
            }
        }
    }

    #[test]
    fn f1_toggles_the_shortcuts_panel() {
        assert_eq!(map_key(VK_F1, NONE, false), Some(Command::ShowShortcuts));
        assert_eq!(map_key(VK_F1, NONE, true), Some(Command::ShowShortcuts));
        assert_eq!(map_key(VK_F1, CTRL, false), None);
    }

    #[test]
    fn playback_preference_shortcuts_use_the_expected_modifiers() {
        for (letter, sub, audio) in [('G', -100, -50), ('H', 100, 50)] {
            assert_eq!(map_key(key(letter), NONE, false), Some(Command::SubtitleDelay(sub)));
            assert_eq!(map_key(key(letter), SHIFT, false), Some(Command::AudioDelay(audio)));
        }
        assert_eq!(map_key(key('D'), NONE, false), Some(Command::ToggleClearerDialogue));
        assert_eq!(map_key(key('R'), CTRL, false), Some(Command::CycleRepeat));
        assert_eq!(map_key(key('R'), NONE, false), Some(Command::ResetView));
        assert_eq!(map_key(key('B'), NONE, false), Some(Command::RepeatAb));
        assert_eq!(map_key(key('P'), CTRL, false), Some(Command::ShowPlaylist));
        assert_eq!(map_key(key('P'), NONE, false), Some(Command::PreviousFile));
        assert_eq!(map_key(key('Z'), NONE, false), Some(Command::ToggleFillScreen));
    }

    #[test]
    fn every_topic_has_rows_and_every_row_a_topic_in_the_order_list() {
        for t in Topic::ALL {
            assert!(BINDINGS.iter().any(|b| b.topic == t), "{t:?} is empty");
        }
        assert!(BINDINGS.iter().all(|b| Topic::ALL.contains(&b.topic)));
    }

    #[test]
    fn caps_name_the_modifier_first() {
        strings::set_language(strings::Lang::En);
        let find = |c: Command| BINDINGS.iter().find(|b| b.command == c).unwrap();
        assert_eq!(caps(find(Command::OpenFile), false), ["Ctrl", "O"]);
        assert_eq!(
            caps(find(Command::FrameOrMinute(-1)), false),
            ["Shift", "\u{2190}"]
        );
        assert_eq!(
            caps(find(Command::FrameOrMinute(-1)), true),
            ["Shift", "Left arrow"]
        );
        assert_eq!(caps(find(Command::ShowShortcuts), false), ["F1"]);
        assert_eq!(caps(find(Command::SpeedStep(1)), false), ["]"]);
    }
}
