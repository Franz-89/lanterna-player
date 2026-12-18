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
mod tests {
    use super::*;

    const NONE: Mods = Mods {
        ctrl: false,
        shift: false,
        alt: false,
    };
    const SHIFT: Mods = Mods {
        ctrl: false,
        shift: true,
        alt: false,
    };
    const CTRL: Mods = Mods {
        ctrl: true,
        shift: false,
        alt: false,
    };
    const ALT: Mods = Mods {
        ctrl: false,
        shift: false,
        alt: true,
    };

    fn c(ch: char) -> Key {
        Key::Char(ch)
    }

    #[test]
    fn follows_the_specification_table() {
        assert_eq!(map_key(Key::Space, NONE, false), Some(Command::TogglePause));
        assert_eq!(map_key(c('k'), NONE, false), Some(Command::TogglePause));
        assert_eq!(
            map_key(c('f'), NONE, false),
            Some(Command::ToggleFullscreen)
        );
        assert_eq!(
            map_key(Key::F11, NONE, false),
            Some(Command::ToggleFullscreen)
        );
        assert_eq!(
            map_key(Key::Enter, NONE, false),
            Some(Command::ToggleFullscreen)
        );
        assert_eq!(
            map_key(Key::Enter, ALT, false),
            Some(Command::ToggleFullscreen)
        );
        assert_eq!(
            map_key(Key::Escape, NONE, false),
            Some(Command::LeaveFullscreen)
        );
        assert_eq!(map_key(Key::Left, NONE, false), Some(Command::SeekStep(-1)));
        assert_eq!(map_key(Key::Right, NONE, false), Some(Command::SeekStep(1)));
        assert_eq!(
            map_key(Key::Left, SHIFT, false),
            Some(Command::FrameOrMinute(-1))
        );
        assert_eq!(
            map_key(Key::Right, SHIFT, false),
            Some(Command::FrameOrMinute(1))
        );
        assert_eq!(map_key(c('j'), NONE, false), Some(Command::SeekSecs(-10.0)));
        assert_eq!(map_key(c('l'), NONE, false), Some(Command::SeekSecs(10.0)));
        assert_eq!(map_key(Key::Up, NONE, false), Some(Command::VolumeStep(1)));
        assert_eq!(
            map_key(Key::Down, NONE, false),
            Some(Command::VolumeStep(-1))
        );
        assert_eq!(map_key(c('m'), NONE, false), Some(Command::ToggleMute));
        assert_eq!(map_key(c('['), NONE, false), Some(Command::SpeedStep(-1)));
        assert_eq!(map_key(c(']'), NONE, false), Some(Command::SpeedStep(1)));
        assert_eq!(
            map_key(Key::Backspace, NONE, false),
            Some(Command::SpeedReset)
        );
        assert_eq!(
            map_key(Key::PageUp, NONE, false),
            Some(Command::PreviousChapter)
        );
        assert_eq!(
            map_key(Key::PageDown, NONE, false),
            Some(Command::NextChapter)
        );
        assert_eq!(map_key(c('n'), NONE, false), Some(Command::NextFile));
        assert_eq!(map_key(c('p'), NONE, false), Some(Command::PreviousFile));
        assert_eq!(map_key(c('s'), NONE, false), Some(Command::CycleSubtitles));
        assert_eq!(map_key(c('a'), NONE, false), Some(Command::CycleAudio));
        assert_eq!(map_key(c('o'), CTRL, false), Some(Command::OpenFile));
        assert_eq!(map_key(c('s'), CTRL, false), Some(Command::Screenshot));
        assert_eq!(map_key(Key::Print, NONE, false), Some(Command::Screenshot));
        assert_eq!(map_key(c(','), CTRL, false), Some(Command::OpenSettings));
    }

    #[test]
    fn non_latin_layouts_use_the_latin_key_of_the_same_position() {
        // Russian: the key of Q gives "й", then Latin q in the other group.
        assert_eq!(
            first_latin(&[Some('й'), Some('Й'), Some('q'), Some('Q')]),
            Some('q')
        );
        assert_eq!(first_latin(&[Some('ς'), None, Some('W')]), Some('w'));
        assert_eq!(first_latin(&[Some('й'), None]), None);
        assert_eq!(first_latin(&[]), None);
    }

    #[test]
    fn three_ways_to_quit() {
        assert_eq!(map_key(c('q'), NONE, false), Some(Command::Quit));
        assert_eq!(map_key(c('q'), CTRL, false), Some(Command::Quit));
        assert_eq!(map_key(c('w'), CTRL, false), Some(Command::Quit));
        assert_eq!(map_key(c('w'), NONE, false), None);
    }

    #[test]
    fn view_keys_for_360_video() {
        assert_eq!(
            map_key(Key::Left, CTRL, false),
            Some(Command::LookStep { yaw: -1, pitch: 0 })
        );
        assert_eq!(
            map_key(Key::Right, CTRL, false),
            Some(Command::LookStep { yaw: 1, pitch: 0 })
        );
        assert_eq!(
            map_key(Key::Up, CTRL, false),
            Some(Command::LookStep { yaw: 0, pitch: 1 })
        );
        assert_eq!(
            map_key(Key::Down, CTRL, false),
            Some(Command::LookStep { yaw: 0, pitch: -1 })
        );
        assert_eq!(map_key(c('='), CTRL, false), Some(Command::ZoomView(1)));
        assert_eq!(map_key(c('+'), CTRL, false), Some(Command::ZoomView(1)));
        assert_eq!(map_key(c('-'), CTRL, false), Some(Command::ZoomView(-1)));
        assert_eq!(map_key(c('r'), NONE, false), Some(Command::ResetView));
        // Without Ctrl the arrows keep seeking and the volume.
        assert_eq!(map_key(Key::Left, NONE, false), Some(Command::SeekStep(-1)));
    }

    #[test]
    fn video_and_playlist_keys_map_like_windows() {
        assert_eq!(map_key(c('b'), NONE, false), Some(Command::RepeatAb));
        assert_eq!(map_key(c('p'), CTRL, false), Some(Command::ShowPlaylist));
        assert_eq!(map_key(c('p'), NONE, false), Some(Command::PreviousFile));
        assert_eq!(
            map_key(c('z'), NONE, false),
            Some(Command::ToggleFillScreen)
        );
        // They need a file: none of them is in the list of the commands that work without one.
        for cmd in [
            Command::RepeatAb,
            Command::ShowPlaylist,
            Command::ToggleFillScreen,
        ] {
            assert!(!works_without_media(cmd));
            assert!(!repeats(cmd));
        }
    }

    #[test]
    fn ignores_unmapped_and_modified_keys() {
        assert_eq!(map_key(c('y'), NONE, false), None);
        assert_eq!(map_key(c('f'), CTRL, false), None);
        assert_eq!(map_key(c('k'), CTRL, false), None);
        assert_eq!(map_key(Key::PageUp, CTRL, false), None);
        assert_eq!(map_key(c('r'), ALT, false), None);
        assert_eq!(map_key(c('f'), ALT, false), None);
        assert_eq!(map_key(Key::Space, ALT, false), None);
    }

    #[test]
    fn focus_changes_what_space_and_enter_do() {
        assert_eq!(
            map_key(Key::Space, NONE, true),
            Some(Command::ActivateFocused)
        );
        assert_eq!(
            map_key(Key::Enter, NONE, true),
            Some(Command::ActivateFocused)
        );
        assert_eq!(
            map_key(Key::Tab, NONE, false),
            Some(Command::MoveFocus { backwards: false })
        );
        assert_eq!(
            map_key(Key::Tab, SHIFT, false),
            Some(Command::MoveFocus { backwards: true })
        );
        // Other keys do not depend on the focus.
        assert_eq!(map_key(c('m'), NONE, true), Some(Command::ToggleMute));
    }

    #[test]
    fn i_toggles_picture_in_picture() {
        let none = Mods::default();
        assert_eq!(
            map_key(Key::Char('i'), none, false),
            Some(Command::TogglePip)
        );
        assert_eq!(
            map_key(Key::Char('i'), Mods { ctrl: true, ..none }, false),
            None
        );
    }

    #[test]
    fn only_seeking_and_volume_repeat() {
        for cmd in [
            Command::SeekStep(1),
            Command::SeekSecs(-10.0),
            Command::VolumeStep(-1),
            Command::FrameOrMinute(1),
            Command::LookStep { yaw: 1, pitch: 0 },
            Command::ZoomView(1),
            Command::SubtitleDelay(100),
            Command::AudioDelay(-50),
        ] {
            assert!(repeats(cmd), "{cmd:?}");
        }
        for cmd in [
            Command::TogglePause,
            Command::ToggleMute,
            Command::ToggleFullscreen,
            Command::TogglePip,
            Command::CycleSubtitles,
            Command::CycleAudio,
            Command::SpeedStep(1),
            Command::NextFile,
            Command::Screenshot,
            Command::Quit,
            Command::OpenFile,
            Command::ResetView,
            Command::CycleRepeat,
            Command::ToggleClearerDialogue,
            Command::MoveFocus { backwards: false },
        ] {
            assert!(!repeats(cmd), "{cmd:?}");
        }
    }

    #[test]
    fn delay_repeat_and_dialogue_keys_follow_the_windows_table() {
        for (letter, sub, audio) in [('g', -100, -50), ('h', 100, 50)] {
            assert_eq!(
                map_key(c(letter), NONE, false),
                Some(Command::SubtitleDelay(sub))
            );
            assert_eq!(
                map_key(c(letter), SHIFT, false),
                Some(Command::AudioDelay(audio))
            );
        }
        assert_eq!(
            map_key(c('d'), NONE, false),
            Some(Command::ToggleClearerDialogue)
        );
        assert_eq!(map_key(c('r'), CTRL, false), Some(Command::CycleRepeat));
        assert_eq!(map_key(c('r'), NONE, false), Some(Command::ResetView));
        assert!(works_without_media(Command::ToggleClearerDialogue));
        assert!(!works_without_media(Command::CycleRepeat));
        assert!(!works_without_media(Command::SubtitleDelay(100)));
    }

    #[test]
    fn what_works_with_nothing_open() {
        assert!(works_without_media(Command::OpenFile));
        assert!(works_without_media(Command::Quit));
        assert!(works_without_media(Command::VolumeStep(1)));
        assert!(works_without_media(Command::ToggleMute));
        assert!(!works_without_media(Command::TogglePause));
        assert!(!works_without_media(Command::SeekStep(1)));
        assert!(!works_without_media(Command::Screenshot));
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

    #[test]
    fn a_wheel_notch_is_one_step() {
        let mut w = WheelSteps::default();
        assert_eq!(w.push(-1.0), -1);
        assert_eq!(w.push(1.0), 1);
        assert_eq!(w.push(2.0), 2);
        assert_eq!(w.push(0.0), 0);
        assert_eq!(w.push(f64::NAN), 0);
    }

    #[test]
    fn smooth_scrolling_accumulates_to_steps() {
        let mut w = WheelSteps::default();
        let per = SMOOTH_PIXELS_PER_STEP;
        assert_eq!(w.push(10.0 / per), 0);
        assert_eq!(w.push(20.0 / per), 0);
        assert_eq!(w.push(15.0 / per), 1, "45 px is one step");
        assert_eq!(w.push(35.0 / per), 1, "5 px left over plus 35 px");
        assert_eq!(w.push(10.0 / per), 0);
        assert_eq!(
            w.push(-30.0 / per),
            0,
            "the other way drops the 10 px left over"
        );
        assert_eq!(w.push(-10.0 / per), -1);
        w.push(30.0 / per);
        w.reset();
        assert_eq!(w.push(30.0 / per), 0);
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
            assert_eq!(
                map_key(b.key, mods_of(b.modifier), b.when == When::Focused),
                Some(b.command),
                "{b:?}"
            );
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
    fn f1_and_ctrl_question_mark_show_the_shortcuts_and_the_menu_keys_the_menu() {
        for focused in [false, true] {
            assert_eq!(
                map_key(Key::F1, NONE, focused),
                Some(Command::ShowShortcuts)
            );
            assert_eq!(map_key(c('?'), CTRL, focused), Some(Command::ShowShortcuts));
            assert_eq!(map_key(c('/'), CTRL, focused), Some(Command::ShowShortcuts));
        }
        assert_eq!(map_key(Key::F1, CTRL, false), None);
        assert_eq!(map_key(Key::Menu, NONE, false), Some(Command::ShowMenu));
        assert_eq!(map_key(Key::F10, SHIFT, false), Some(Command::ShowMenu));
        assert_eq!(map_key(Key::F10, NONE, false), None);
        assert!(works_without_media(Command::ShowShortcuts));
        assert!(works_without_media(Command::ShowMenu));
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
        let find = |cmd: Command| BINDINGS.iter().find(|b| b.command == cmd).unwrap();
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
        let zoom: Vec<Vec<String>> = BINDINGS
            .iter()
            .filter(|b| b.command == Command::ZoomView(1))
            .map(|b| caps(b, false))
            .collect();
        assert_eq!(zoom[0], zoom[1], "+ and = show the same cap");
    }
}
