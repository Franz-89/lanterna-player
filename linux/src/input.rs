//! Keyboard mapping and wheel steps: keys to application commands (the table of the specification,
//! with Ctrl where it says Ctrl on Windows). Pure: no GTK types, so the whole table is unit tested.
//!
//! Every binding is one row of [`BINDINGS`]. `map_key` looks the keys up in it, and the keyboard
//! shortcuts panel (F1) is generated from the same rows, so the two cannot drift apart.

use crate::i18n;
use crate::i18n::Key as Text;

mod bindings;
mod volume_keys;
mod wheel;

use crate::input::Modifier::Alt;
use crate::input::Modifier::Ctrl;
use crate::input::Modifier::Plain;
use crate::input::Modifier::Shift;
pub(crate) use bindings::*;
pub(crate) use lanterna_core::media::profile::KeyScope;
pub(crate) use volume_keys::volume_focus_key;
pub(crate) use wheel::*;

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
    Home,
    End,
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
    /// The digit keys: jump to 0-90 % of the file.
    SeekPercent(u8),
    /// Shift+arrow: one frame while paused, otherwise one minute.
    FrameOrMinute(i32),
    /// `,` and `.`: one frame back or forward while paused.
    FrameStep(i32),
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
    /// C: subtitles on or off.
    ToggleSubtitles,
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
    /// X: skips the intro, recap, credits or preview that plays, or undoes an automatic skip.
    SkipIntro,
    /// Shift+X: marks the start of the series intro, then its end.
    MarkIntro,
    /// T: the sleep timer goes to its next setting.
    CycleSleepTimer,
    /// B: sets point A, then point B, then clears the A-B repeat.
    RepeatAb,
    /// Z: the picture fills the window, cropping what does not fit.
    ToggleFillScreen,
    /// Ctrl+P: the playlist side panel (toggles).
    ShowPlaylist,
    OpenFile,
    /// Ctrl+L: asks for a network address to open.
    OpenAddress,
    /// Ctrl+V: opens the address on the clipboard.
    PasteAddress,
    /// Ctrl+I: the statistics panel (toggles).
    ShowStatistics,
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
    /// Ctrl+arrows (360 video, and a picture shown as 360, so in every scope): turn the view by
    /// steps of 15 degrees, `yaw` right (+) and `pitch` up (+).
    LookStep {
        yaw: i32,
        pitch: i32,
    },
    /// Ctrl+Plus / Ctrl+Minus (360 video): narrower (+1) or wider (-1) field of view.
    ZoomView(i32),
    /// R (360 video): back to the initial view.
    ResetView,
    /// Space (pictures): starts or stops the slideshow.
    ToggleSlideshow,
    /// Z (pictures): between fitting the window and the actual size.
    ImageToggleActualSize,
    /// Plus and Minus (pictures): zoom in (+1) or out (-1) around the centre.
    ImageZoom(i32),
    /// Ctrl+0 (pictures): fit the window again.
    ImageResetView,
    /// R and Shift+R (pictures): turn a quarter clockwise (+1) or back (-1).
    RotateStep(i32),
    /// I (pictures): the information panel of the picture (toggles).
    ShowImageInfo,
    /// L (pictures with a clip): plays the motion of a photo, or brings the picture back.
    ToggleMotion,
    /// Ctrl+0 (3D models): the camera goes back to the fitted view.
    ModelResetView,
    /// Space (3D models): the turntable on or off.
    ModelToggleAutoRotate,
    /// W (3D models): wireframe on or off.
    ModelToggleWireframe,
    /// Plus and Minus (3D models): zoom in (+1) or out (-1) around the centre of the window.
    ModelZoom(i32),
}

impl Command {
    /// True for the commands that do nothing for a 3D model and show nothing: they belong to a
    /// video, a picture or the sound.
    pub const fn is_inert_for_model(self) -> bool {
        matches!(
            self,
            Command::TogglePause
                | Command::SeekSecs(_)
                | Command::SeekStep(_)
                | Command::SeekPercent(_)
                | Command::FrameOrMinute(_)
                | Command::FrameStep(_)
                | Command::VolumeStep(_)
                | Command::ToggleMute
                | Command::SpeedStep(_)
                | Command::SpeedReset
                | Command::NextChapter
                | Command::PreviousChapter
                | Command::SkipIntro
                | Command::MarkIntro
                | Command::CycleSleepTimer
                | Command::ToggleSubtitles
                | Command::CycleSubtitles
                | Command::CycleAudio
                | Command::SubtitleDelay(_)
                | Command::AudioDelay(_)
                | Command::ToggleClearerDialogue
                | Command::CycleRepeat
                | Command::RepeatAb
                | Command::ToggleFillScreen
                | Command::Screenshot
                | Command::ShowStatistics
                | Command::TogglePip
                | Command::ZoomView(_)
                | Command::ResetView
                | Command::ToggleSlideshow
                | Command::ImageToggleActualSize
                | Command::ImageZoom(_)
                | Command::ImageResetView
                | Command::ToggleMotion
                | Command::RotateStep(_)
        )
    }

    /// The scope a binding of this command has unless its row says another.
    pub const fn default_scope(self) -> KeyScope {
        match self {
            Command::TogglePause
            | Command::SeekSecs(_)
            | Command::SeekStep(_)
            | Command::SeekPercent(_)
            | Command::VolumeStep(_)
            | Command::ToggleMute
            | Command::SpeedStep(_)
            | Command::SpeedReset
            | Command::NextChapter
            | Command::PreviousChapter
            | Command::ToggleSubtitles
            | Command::CycleSubtitles
            | Command::CycleAudio
            | Command::SubtitleDelay(_)
            | Command::AudioDelay(_)
            | Command::ToggleClearerDialogue
            | Command::SkipIntro
            | Command::MarkIntro
            | Command::CycleSleepTimer
            | Command::RepeatAb
            | Command::ToggleFillScreen
            | Command::TogglePip
            | Command::ZoomView(_)
            | Command::ResetView => KeyScope::Timed,
            Command::ToggleSlideshow
            | Command::ImageToggleActualSize
            | Command::ImageZoom(_)
            | Command::ImageResetView
            | Command::RotateStep(_)
            | Command::ShowImageInfo
            | Command::ToggleMotion => KeyScope::Image,
            Command::ModelResetView
            | Command::ModelToggleAutoRotate
            | Command::ModelToggleWireframe
            | Command::ModelZoom(_) => KeyScope::Model,
            _ => KeyScope::Any,
        }
    }
}

/// What a command of the Image scope does to a picture shown as a 360 view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ViewInstead {
    /// Zoom the view by this many steps (the step of the 360 keys).
    Zoom(i32),
    /// Back to the first view: Fit, Actual size and the turns.
    Reset,
}

/// The effect `cmd` has on the view of a picture shown as a sphere, `None` for the commands that
/// work as on any picture.
pub(crate) fn view_instead(cmd: Command) -> Option<ViewInstead> {
    match cmd {
        Command::ImageZoom(steps) => Some(ViewInstead::Zoom(steps)),
        Command::ImageToggleActualSize | Command::ImageResetView | Command::RotateStep(_) => {
            Some(ViewInstead::Reset)
        }
        _ => None,
    }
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
    Images,
    Model,
    General,
    Focus,
}

impl Topic {
    /// Display order of the panel.
    pub const ALL: [Topic; 11] = [
        Topic::Playback,
        Topic::Seeking,
        Topic::Volume,
        Topic::Subtitles,
        Topic::Window,
        Topic::Video,
        Topic::View360,
        Topic::Images,
        Topic::Model,
        Topic::General,
        Topic::Focus,
    ];

    pub fn title(self) -> &'static str {
        i18n::text(match self {
            Topic::Playback => Text::MenuPlayback,
            Topic::Seeking => Text::ShortcutsSeeking,
            Topic::Volume => Text::ShortcutsVolume,
            Topic::Subtitles => Text::MenuSubtitles,
            Topic::Window => Text::ShortcutsWindow,
            Topic::Video => Text::MenuVideo,
            Topic::View360 => Text::Menu360,
            Topic::Images => Text::ImageFiles,
            Topic::Model => Text::ModelFiles,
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
    /// The media mode the key acts in.
    pub scope: KeyScope,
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
        scope: command.default_scope(),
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
        scope: command.default_scope(),
        command,
        topic,
        text,
    }
}

impl Binding {
    /// The same row acting in `scope`.
    const fn in_scope(mut self, scope: KeyScope) -> Self {
        self.scope = scope;
        self
    }
}

/// Maps a key press to a command for the media mode `scope`. `focus_active` is true while a
/// control has the keyboard focus.
pub fn map_key(key: Key, m: Mods, focus_active: bool, scope: KeyScope) -> Option<Command> {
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
            .find(|b| {
                b.modifier == *pass
                    && b.key == key
                    && b.when.holds(focus_active)
                    && b.scope.matches(scope)
            })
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
        Modifier::Shift => caps.push(i18n::text(Text::KeyShift).to_string()),
        Modifier::Ctrl => caps.push(i18n::text(Text::KeyCtrl).to_string()),
        Modifier::Alt => caps.push(i18n::text(Text::KeyAlt).to_string()),
    }
    caps.push(key_name(b.key, spoken));
    caps
}

/// The binding of `cmd` to show for `scope`: for a picture the one made for pictures first, then any
/// that acts in the scope.
pub fn binding_for(cmd: Command, scope: KeyScope) -> Option<&'static Binding> {
    let plain_letter = |b: &&Binding| {
        b.modifier == Modifier::Plain && matches!(b.key, Key::Char(c) if c.is_ascii_alphabetic())
    };
    let find = |fits: &dyn Fn(&&Binding) -> bool| {
        BINDINGS
            .iter()
            .find(|b| b.command == cmd && fits(b) && plain_letter(b))
            .or_else(|| BINDINGS.iter().find(|b| b.command == cmd && fits(b)))
    };
    find(&|b| matches!(scope, KeyScope::Image | KeyScope::Model) && b.scope == scope)
        .or_else(|| find(&|b| b.scope.matches(scope)))
}

/// The key shown in the tooltip of a bar button for `cmd` in `scope`, from the same table as the
/// shortcuts panel. A plain letter wins when several keys do the same (shown lowercase, as on
/// YouTube).
pub fn tooltip_key(cmd: Command, scope: KeyScope) -> Option<String> {
    let binding = binding_for(cmd, scope)?;
    let joined = caps(binding, false).join("+");
    if binding.modifier == Modifier::Plain && joined.chars().count() == 1 {
        Some(joined.to_lowercase())
    } else {
        Some(joined)
    }
}

fn key_name(key: Key, spoken: bool) -> String {
    let arrow = |symbol: &str, word: Text| {
        if spoken {
            i18n::text(word).to_string()
        } else {
            symbol.to_string()
        }
    };
    let text = |key: Text| i18n::text(key).to_string();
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
        Key::Home => "Home".to_string(),
        Key::End => "End".to_string(),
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
            | Command::FrameStep(_)
            | Command::LookStep { .. }
            | Command::ZoomView(_)
            | Command::ImageZoom(_)
            | Command::ModelZoom(_)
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
            | Command::OpenAddress
            | Command::PasteAddress
            | Command::Quit
            | Command::ShowMenu
            | Command::ShowShortcuts
            | Command::VolumeStep(_)
            | Command::ToggleMute
            | Command::OpenSettings
            | Command::ToggleClearerDialogue
            | Command::CycleSleepTimer
    )
}

pub(crate) mod commands;
#[cfg(test)]
mod tests;
