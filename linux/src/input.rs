//! Keyboard mapping and wheel steps: keys to application commands (the table of the specification,
//! with Ctrl where it says Ctrl on Windows). Pure: no GTK types, so the whole table is unit tested.
//!
//! Every binding is one row of [`BINDINGS`]. `map_key` looks the keys up in it, and the keyboard
//! shortcuts panel (F1) is generated from the same rows, so the two cannot drift apart.

use crate::strings::{self, Key as Text};

/// A key, independent of the toolkit. Letters are lower case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Space,
    Enter,
    Escape,
    Left,
    Right,
    Up,
    Down,
    Backspace,
    PageUp,
    PageDown,
    Tab,
    F1,
    F10,
    F11,
    Print,
    /// The context-menu key of the keyboard.
    Menu,
    /// A character key (letters in lower case, `[`, `]`, `,`).
    Char(char),
}

/// Everything the user can ask for with the keyboard (and, for some, the mouse).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    TogglePause,
    ToggleFullscreen,
    LeaveFullscreen,
    /// I: Picture-in-Picture.
    TogglePip,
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
    /// G and H: the subtitle delay by this many milliseconds.
    SubtitleDelay(i64),
    /// Shift+G and Shift+H: the audio delay by this many milliseconds.
    AudioDelay(i64),
    /// D: clearer dialogue on or off.
    ToggleClearerDialogue,
    /// Ctrl+R: off, repeat the file, repeat the folder.
    CycleRepeat,
    /// B: sets point A, then point B, then clears the A-B repeat.
    RepeatAb,
    /// Z: the picture fills the window, cropping what does not fit.
    ToggleFillScreen,
    /// Ctrl+P: the playlist side panel (toggles).
    ShowPlaylist,
    OpenFile,
    Screenshot,
    Quit,
    /// Ctrl+, : the settings panel.
    OpenSettings,
    /// Menu key, Shift+F10: the context menu at the keyboard-friendly spot.
    ShowMenu,
    /// F1, Ctrl+?: the keyboard shortcuts panel (toggles).
    ShowShortcuts,
    /// Tab / Shift+Tab: move the keyboard focus ring.
    MoveFocus {
        backwards: bool,
    },
    /// Space / Enter on a focused control.
    ActivateFocused,
    /// Ctrl+arrows (360 video): turn the view by steps of 15 degrees, `yaw` right (+) and `pitch` up (+).
    LookStep {
        yaw: i32,
        pitch: i32,
    },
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

/// Which modifier a binding needs. `Plain` ignores Shift (Shift+K is still K); `Shift` is tried
/// first while Shift is held, so Shift+Left (frame step) wins over plain Left (seek). `Ctrl` and
/// `Alt` ignore Shift.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modifier {
    Plain,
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

/// One row of the keyboard table.
#[derive(Debug, Clone, Copy)]
pub struct Binding {
    pub key: Key,
    pub modifier: Modifier,
    pub when: When,
    pub command: Command,
    pub topic: Topic,
    /// What the shortcut does, in the user's language. Bindings of one topic with the same text
    /// share a line of the panel.
    pub text: Text,
}

const fn row(key: Key, modifier: Modifier, command: Command, topic: Topic, text: Text) -> Binding {
    Binding {
        key,
        modifier,
        when: When::Always,
        command,
        topic,
        text,
    }
}

const fn row_when(key: Key, when: When, command: Command, topic: Topic, text: Text) -> Binding {
    Binding {
        key,
        modifier: Modifier::Plain,
        when,
        command,
        topic,
        text,
    }
}

use Command as C;
use Key::Char as Ch;
use Modifier::{Alt, Ctrl, Plain, Shift};
use Topic as T;

/// The keyboard table: the single source of `map_key` and of the shortcuts panel.
pub static BINDINGS: &[Binding] = &[
    // Playback
    row_when(
        Key::Space,
        When::Unfocused,
        C::TogglePause,
        T::Playback,
        Text::ShortcutPlayPause,
    ),
    row(
        Ch('k'),
        Plain,
        C::TogglePause,
        T::Playback,
        Text::ShortcutPlayPause,
    ),
    row(
        Ch('['),
        Plain,
        C::SpeedStep(-1),
        T::Playback,
        Text::ShortcutSpeedDown,
    ),
    row(
        Ch(']'),
        Plain,
        C::SpeedStep(1),
        T::Playback,
        Text::ShortcutSpeedUp,
    ),
    row(
        Ch('r'),
        Ctrl,
        C::CycleRepeat,
        T::Playback,
        Text::ShortcutRepeat,
    ),
    row(
        Key::Backspace,
        Plain,
        C::SpeedReset,
        T::Playback,
        Text::ShortcutSpeedReset,
    ),
    row(
        Key::PageUp,
        Plain,
        C::PreviousChapter,
        T::Playback,
        Text::ShortcutPreviousChapter,
    ),
    row(
        Key::PageDown,
        Plain,
        C::NextChapter,
        T::Playback,
        Text::ShortcutNextChapter,
    ),
    row(
        Ch('p'),
        Plain,
        C::PreviousFile,
        T::Playback,
        Text::AccPrevious,
    ),
    row(Ch('n'), Plain, C::NextFile, T::Playback, Text::AccNext),
    row(
        Ch('b'),
        Plain,
        C::RepeatAb,
        T::Playback,
        Text::ShortcutRepeatAb,
    ),
    row(
        Ch('p'),
        Ctrl,
        C::ShowPlaylist,
        T::Playback,
        Text::ShortcutPlaylist,
    ),
    // Seeking
    row(
        Key::Left,
        Plain,
        C::SeekStep(-1),
        T::Seeking,
        Text::ShortcutSeekBack,
    ),
    row(
        Key::Right,
        Plain,
        C::SeekStep(1),
        T::Seeking,
        Text::ShortcutSeekForward,
    ),
    row(
        Ch('j'),
        Plain,
        C::SeekSecs(-10.0),
        T::Seeking,
        Text::ShortcutBack10,
    ),
    row(
        Ch('l'),
        Plain,
        C::SeekSecs(10.0),
        T::Seeking,
        Text::ShortcutForward10,
    ),
    row(
        Key::Left,
        Shift,
        C::FrameOrMinute(-1),
        T::Seeking,
        Text::ShortcutFrameBack,
    ),
    row(
        Key::Right,
        Shift,
        C::FrameOrMinute(1),
        T::Seeking,
        Text::ShortcutFrameForward,
    ),
    // Volume and audio
    row(
        Key::Up,
        Plain,
        C::VolumeStep(1),
        T::Volume,
        Text::ShortcutVolumeUp,
    ),
    row(
        Key::Down,
        Plain,
        C::VolumeStep(-1),
        T::Volume,
        Text::ShortcutVolumeDown,
    ),
    row(Ch('m'), Plain, C::ToggleMute, T::Volume, Text::ShortcutMute),
    row(
        Ch('a'),
        Plain,
        C::CycleAudio,
        T::Volume,
        Text::ShortcutCycleAudio,
    ),
    row(
        Ch('g'),
        Shift,
        C::AudioDelay(-50),
        T::Volume,
        Text::ShortcutAudioDelay,
    ),
    row(
        Ch('h'),
        Shift,
        C::AudioDelay(50),
        T::Volume,
        Text::ShortcutAudioDelay,
    ),
    row(
        Ch('d'),
        Plain,
        C::ToggleClearerDialogue,
        T::Volume,
        Text::ClearerDialogue,
    ),
    // Subtitles
    row(
        Ch('s'),
        Plain,
        C::CycleSubtitles,
        T::Subtitles,
        Text::ShortcutCycleSubtitles,
    ),
    row(
        Ch('g'),
        Plain,
        C::SubtitleDelay(-100),
        T::Subtitles,
        Text::ShortcutSubDelay,
    ),
    row(
        Ch('h'),
        Plain,
        C::SubtitleDelay(100),
        T::Subtitles,
        Text::ShortcutSubDelay,
    ),
    // Window
    row_when(
        Key::Enter,
        When::Unfocused,
        C::ToggleFullscreen,
        T::Window,
        Text::AccFullscreen,
    ),
    row(
        Key::Enter,
        Alt,
        C::ToggleFullscreen,
        T::Window,
        Text::AccFullscreen,
    ),
    row(
        Key::F11,
        Plain,
        C::ToggleFullscreen,
        T::Window,
        Text::AccFullscreen,
    ),
    row(
        Ch('f'),
        Plain,
        C::ToggleFullscreen,
        T::Window,
        Text::AccFullscreen,
    ),
    row(
        Key::Escape,
        Plain,
        C::LeaveFullscreen,
        T::Window,
        Text::AccWindowed,
    ),
    row(
        Ch('i'),
        Plain,
        C::TogglePip,
        T::Window,
        Text::PictureInPicture,
    ),
    // Video
    row(
        Ch('z'),
        Plain,
        C::ToggleFillScreen,
        T::Video,
        Text::ShortcutFillScreen,
    ),
    // 360 video
    row(
        Key::Left,
        Ctrl,
        C::LookStep { yaw: -1, pitch: 0 },
        T::View360,
        Text::ShortcutLook,
    ),
    row(
        Key::Right,
        Ctrl,
        C::LookStep { yaw: 1, pitch: 0 },
        T::View360,
        Text::ShortcutLook,
    ),
    row(
        Key::Up,
        Ctrl,
        C::LookStep { yaw: 0, pitch: 1 },
        T::View360,
        Text::ShortcutLook,
    ),
    row(
        Key::Down,
        Ctrl,
        C::LookStep { yaw: 0, pitch: -1 },
        T::View360,
        Text::ShortcutLook,
    ),
    // `=` is the unshifted Plus key of most layouts; the keypad keys give `+` and `-`.
    row(
        Ch('+'),
        Ctrl,
        C::ZoomView(1),
        T::View360,
        Text::ShortcutZoomIn,
    ),
    row(
        Ch('='),
        Ctrl,
        C::ZoomView(1),
        T::View360,
        Text::ShortcutZoomIn,
    ),
    row(
        Ch('-'),
        Ctrl,
        C::ZoomView(-1),
        T::View360,
        Text::ShortcutZoomOut,
    ),
    row(
        Ch('_'),
        Ctrl,
        C::ZoomView(-1),
        T::View360,
        Text::ShortcutZoomOut,
    ),
    row(Ch('r'), Plain, C::ResetView, T::View360, Text::ResetView),
    // General
    row(Ch('o'), Ctrl, C::OpenFile, T::General, Text::OpenFile),
    row(
        Ch('s'),
        Ctrl,
        C::Screenshot,
        T::General,
        Text::MenuScreenshot,
    ),
    row(
        Key::Print,
        Plain,
        C::Screenshot,
        T::General,
        Text::MenuScreenshot,
    ),
    row(
        Ch(','),
        Ctrl,
        C::OpenSettings,
        T::General,
        Text::SettingsTitle,
    ),
    row(
        Key::F1,
        Plain,
        C::ShowShortcuts,
        T::General,
        Text::ShortcutsTitle,
    ),
    // GNOME's own key for the shortcuts window is Ctrl+? (Ctrl+Shift+/ on a US keyboard).
    row(
        Ch('?'),
        Ctrl,
        C::ShowShortcuts,
        T::General,
        Text::ShortcutsTitle,
    ),
    row(
        Ch('/'),
        Ctrl,
        C::ShowShortcuts,
        T::General,
        Text::ShortcutsTitle,
    ),
    row(
        Key::Menu,
        Plain,
        C::ShowMenu,
        T::General,
        Text::ShortcutContextMenu,
    ),
    row(
        Key::F10,
        Shift,
        C::ShowMenu,
        T::General,
        Text::ShortcutContextMenu,
    ),
    // Ctrl+Q and Ctrl+W are how GNOME applications quit.
    row(Ch('q'), Plain, C::Quit, T::General, Text::ShortcutQuit),
    row(Ch('q'), Ctrl, C::Quit, T::General, Text::ShortcutQuit),
    row(Ch('w'), Ctrl, C::Quit, T::General, Text::ShortcutQuit),
    // Keyboard focus
    row(
        Key::Tab,
        Plain,
        C::MoveFocus { backwards: false },
        T::Focus,
        Text::ShortcutMoveFocus,
    ),
    row(
        Key::Tab,
        Shift,
        C::MoveFocus { backwards: true },
        T::Focus,
        Text::ShortcutMoveFocus,
    ),
    row_when(
        Key::Space,
        When::Focused,
        C::ActivateFocused,
        T::Focus,
        Text::ShortcutActivate,
    ),
    row_when(
        Key::Enter,
        When::Focused,
        C::ActivateFocused,
        T::Focus,
        Text::ShortcutActivate,
    ),
];

/// Maps a key press to a command. `focus_active` is true while a control has the keyboard focus.
pub fn map_key(key: Key, m: Mods, focus_active: bool) -> Option<Command> {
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
            .find(|b| b.modifier == *pass && b.key == key && b.when.holds(focus_active))
            .map(|b| b.command)
    })
}

/// The key caps of a binding, modifier first: `["Ctrl", "O"]`. With `spoken` the arrows are words,
/// for assistive technology; otherwise they are symbols. Keys that sit on the same physical key
/// (`+` and `=`, `-` and `_`, `?` and `/`) show the same cap.
pub fn caps(b: &Binding, spoken: bool) -> Vec<String> {
    let mut caps = Vec::with_capacity(2);
    match b.modifier {
        Modifier::Plain => {}
        Modifier::Shift => caps.push(strings::text(Text::KeyShift).to_string()),
        Modifier::Ctrl => caps.push(strings::text(Text::KeyCtrl).to_string()),
        Modifier::Alt => caps.push(strings::text(Text::KeyAlt).to_string()),
    }
    caps.push(key_name(b.key, spoken));
    caps
}

fn key_name(key: Key, spoken: bool) -> String {
    let arrow = |symbol: &str, word: Text| {
        if spoken {
            strings::text(word).to_string()
        } else {
            symbol.to_string()
        }
    };
    let text = |key: Text| strings::text(key).to_string();
    match key {
        Key::Left => arrow("\u{2190}", Text::KeyLeft),
        Key::Right => arrow("\u{2192}", Text::KeyRight),
        Key::Up => arrow("\u{2191}", Text::KeyUp),
        Key::Down => arrow("\u{2193}", Text::KeyDown),
        Key::Space => text(Text::KeySpace),
        Key::Enter => text(Text::KeyEnter),
        Key::Escape => text(Text::KeyEsc),
        Key::Backspace => text(Text::KeyBackspace),
        Key::Tab => text(Text::KeyTab),
        Key::PageUp => text(Text::KeyPageUp),
        Key::PageDown => text(Text::KeyPageDown),
        Key::Print => text(Text::KeyPrintScreen),
        Key::Menu => text(Text::KeyMenu),
        Key::F1 => "F1".to_string(),
        Key::F10 => "F10".to_string(),
        Key::F11 => "F11".to_string(),
        Key::Char('=') => "+".to_string(),
        Key::Char('_') => "-".to_string(),
        Key::Char('/') => "?".to_string(),
        Key::Char(c) => c.to_uppercase().collect(),
    }
}

/// The Latin character a key stands for when the layout is not Latin (Russian, Greek...): the
/// first ASCII letter, digit or punctuation among the characters the same hardware key gives in
/// the layout's groups and levels. Shortcuts then follow the physical key, as on Windows.
pub fn first_latin(candidates: &[Option<char>]) -> Option<char> {
    candidates
        .iter()
        .flatten()
        .copied()
        .find(|c| c.is_ascii_graphic())
        .map(|c| c.to_ascii_lowercase())
}

/// Holding a key repeats the press: only the commands that make sense repeated follow it (seeking
/// and the volume); toggles ignore the repeats.
pub fn repeats(cmd: Command) -> bool {
    matches!(
        cmd,
        Command::SeekStep(_)
            | Command::SeekSecs(_)
            | Command::VolumeStep(_)
            | Command::FrameOrMinute(_)
            | Command::LookStep { .. }
            | Command::ZoomView(_)
            | Command::SubtitleDelay(_)
            | Command::AudioDelay(_)
    )
}

/// Commands that also work with nothing open.
pub fn works_without_media(cmd: Command) -> bool {
    matches!(
        cmd,
        Command::ToggleFullscreen
            | Command::LeaveFullscreen
            | Command::OpenFile
            | Command::Quit
            | Command::ShowMenu
            | Command::ShowShortcuts
            | Command::VolumeStep(_)
            | Command::ToggleMute
            | Command::OpenSettings
            | Command::ToggleClearerDialogue
    )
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

/// Pixels of a smooth (touchpad) scroll that make one wheel step.
pub const SMOOTH_PIXELS_PER_STEP: f64 = 40.0;

/// Turns scroll deltas into whole steps: a mouse wheel notch is one step, a touchpad's smooth
/// scrolling accumulates until it adds up to one. Scrolling the other way drops what was left over.
#[derive(Debug, Default)]
pub struct WheelSteps {
    rest: f64,
}

impl WheelSteps {
    /// `delta` in steps (a notch is 1.0, positive is scrolling down). Returns the whole steps now
    /// due, positive for down.
    pub fn push(&mut self, delta: f64) -> i32 {
        if !delta.is_finite() || delta == 0.0 {
            return 0;
        }
        if self.rest != 0.0 && self.rest.signum() != delta.signum() {
            self.rest = 0.0;
        }
        self.rest += delta;
        let whole = self.rest.trunc();
        self.rest -= whole;
        whole as i32
    }

    /// The scroll ended: nothing carries over to the next one.
    pub fn reset(&mut self) {
        self.rest = 0.0;
    }
}

#[cfg(test)]
mod tests;
