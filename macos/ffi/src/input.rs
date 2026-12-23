//! The keyboard table and the command rules of the core for the Mac app: Swift translates `NSEvent` to a
//! [`ShortcutKey`] with [`KeyMods`], gives the menu items their key equivalents and runs the commands.

use lanterna_core::input as core;
use lanterna_core::input::Platform::MacOs;

use crate::media::{KeyScope, MediaProfile};
use crate::mirror::mirror_enum;
use crate::model::{ModelLayer, layer_set};
use crate::strings::by_id;

/// Everything the user can ask for with the keyboard, the menus or the phone. The definition repeats the
/// core's, which has the descriptions; the compiler checks that the two are the same.
type Command = core::Command;

#[uniffi::remote(Enum)]
pub enum Command {
    TogglePause,
    ToggleFullscreen,
    LeaveFullscreen,
    TogglePip,
    SeekSecs(f64),
    SeekStep(i32),
    SeekPercent(u8),
    FrameOrMinute(i32),
    FrameStep(i32),
    VolumeStep(i32),
    ToggleMute,
    SpeedStep(i32),
    SpeedReset,
    NextChapter,
    PreviousChapter,
    SkipIntro,
    MarkIntro,
    CycleSleepTimer,
    NextFile,
    PreviousFile,
    ToggleSubtitles,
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
    OpenAddress,
    PasteAddress,
    ShowStatistics,
    Screenshot,
    Quit,
    CloseWindow,
    ShowMenu,
    OpenSettings,
    ShowShortcuts,
    MoveFocus { backwards: bool },
    ActivateFocused,
    LookStep { yaw: i32, pitch: i32 },
    ZoomView(i32),
    ResetView,
    ToggleSlideshow,
    ImageToggleActualSize,
    ImageZoom(i32),
    ImageResetView,
    RotateStep(i32),
    ShowImageInfo,
    EditPicture,
    ToggleMotion,
    ModelZoom(i32),
    ModelResetView,
    ToggleTurntable,
    ToggleWireframe,
    ToggleModelLayer(ModelLayer),
}

/// A key without AppKit.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ShortcutKey {
    Space,
    Enter,
    Escape,
    Backspace,
    Tab,
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    Print,
    /// The context-menu key of a PC keyboard.
    Menu,
    Function {
        number: u8,
    },
    /// The key that types one character.
    Character {
        value: String,
    },
}

macro_rules! plain_keys {
    ($($name:ident),+ $(,)?) => {
        impl ShortcutKey {
            /// The key of the core, `None` when a character key does not give exactly one character.
            pub(crate) fn to_core(&self) -> Option<core::Key> {
                Some(match self {
                    $(ShortcutKey::$name => core::Key::$name,)+
                    ShortcutKey::Function { number } => core::Key::F(*number),
                    ShortcutKey::Character { value } => {
                        let mut chars = value.chars();
                        let typed = chars.next()?;
                        if chars.next().is_some() {
                            return None;
                        }
                        core::Key::typed(typed)
                    }
                })
            }
        }

        impl From<core::Key> for ShortcutKey {
            fn from(key: core::Key) -> Self {
                match key {
                    $(core::Key::$name => ShortcutKey::$name,)+
                    core::Key::F(number) => ShortcutKey::Function { number },
                    core::Key::Char(c) => ShortcutKey::Character { value: c.to_string() },
                }
            }
        }
    };
}

plain_keys!(
    Space, Enter, Escape, Backspace, Tab, Left, Right, Up, Down, PageUp, PageDown, Home, End,
    Print, Menu,
);

/// The modifiers held with a key.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Record)]
pub struct KeyMods {
    pub command: bool,
    pub control: bool,
    pub option: bool,
    pub shift: bool,
}

impl From<KeyMods> for core::Mods {
    fn from(m: KeyMods) -> Self {
        Self {
            primary: m.command,
            control: m.control,
            shift: m.shift,
            alt: m.option,
        }
    }
}

/// A key with its modifiers.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct KeyChord {
    pub mods: KeyMods,
    pub key: ShortcutKey,
}

impl From<core::Chord> for KeyChord {
    fn from(chord: core::Chord) -> Self {
        let m = chord.mods;
        Self {
            mods: KeyMods {
                command: m.primary,
                control: m.control,
                option: m.alt,
                shift: m.shift,
            },
            key: chord.key.into(),
        }
    }
}

/// What the player is doing, as far as the commands care.
#[derive(Debug, Clone, uniffi::Record)]
pub struct CommandSituation {
    pub has_media: bool,
    pub profile: MediaProfile,
    pub is360: bool,
    pub paused: bool,
    pub casting: bool,
    /// The layers the open 3D model has (`ModelViewState.available`).
    pub model_layers: Vec<ModelLayer>,
}

/// The command the window runs for a key press while no control of the bar has the keyboard. The keys of the
/// menu bar are not among them.
#[uniffi::export]
pub fn command_for_key(key: ShortcutKey, mods: KeyMods, scope: KeyScope) -> Option<Command> {
    core::command_for_key(MacOs, key.to_core()?, mods.into(), false, scope.into())
}

/// Whether holding the key keeps repeating `command`.
#[uniffi::export]
pub fn command_repeats(command: Command) -> bool {
    command.repeats()
}

/// What `command` does in `situation`: the command to run, `None` when it does nothing.
#[uniffi::export]
pub fn resolve_command(command: Command, situation: CommandSituation) -> Option<Command> {
    command.resolve(&core::Situation {
        has_media: situation.has_media,
        profile: situation.profile.into(),
        is_360: situation.is360,
        paused: situation.paused,
        casting: situation.casting,
        model_layers: layer_set(&situation.model_layers),
    })
}

/// The key equivalent of the menu bar item that does what `command` does.
#[uniffi::export]
pub fn menu_bar_chord(command: Command) -> Option<KeyChord> {
    core::menu_bar_chord(command).map(Into::into)
}

/// The first key of `command`, whoever acts on it.
#[uniffi::export]
pub fn command_chord(command: Command, scope: KeyScope) -> Option<KeyChord> {
    core::chord_of(MacOs, command, scope.into()).map(Into::into)
}

/// The key in the tooltip of a button that does what `command` does.
#[uniffi::export]
pub fn tooltip_key(command: Command, scope: KeyScope) -> Option<String> {
    core::tooltip_key(MacOs, command, scope.into(), &by_id)
}

/// A line of the shortcuts panel: the key caps of every key that does the same thing, and what they do.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ShortcutEntry {
    /// Each alternative is one chord: `["⌘", "O"]`.
    pub alternatives: Vec<Vec<String>>,
    pub description: String,
    /// "⌘+O: Open file", for assistive technology.
    pub spoken: String,
}

/// A topic of the shortcuts panel.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ShortcutGroup {
    pub title: String,
    pub entries: Vec<ShortcutEntry>,
}

/// The keyboard table by topic, in display order and in the interface language.
#[uniffi::export]
pub fn shortcut_groups(model_open: bool) -> Vec<ShortcutGroup> {
    core::shortcut_groups(MacOs, &by_id, model_open)
        .into_iter()
        .map(|group| ShortcutGroup {
            title: group.title,
            entries: group
                .entries
                .into_iter()
                .map(|e| ShortcutEntry {
                    alternatives: e.alternatives,
                    description: e.description,
                    spoken: e.spoken,
                })
                .collect(),
        })
        .collect()
}

/// The control of the volume that has the keyboard focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum VolumeControl {
    Mute,
    Slider,
}

mirror_enum!(core::VolumeControl, VolumeControl; Mute, Slider);

/// What a volume key asks for: the new volume, and whether it unmutes.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct VolumeKeyChange {
    pub volume: f64,
    pub unmute: bool,
}

/// The volume a key asks for while `focused` has the keyboard; `None` when it is not a volume key there.
#[uniffi::export]
#[allow(clippy::too_many_arguments)]
pub fn volume_key(
    focused: VolumeControl,
    key: ShortcutKey,
    mods: KeyMods,
    repeating: bool,
    current: f64,
    step: u32,
    maximum: f64,
) -> Option<VolumeKeyChange> {
    core::volume_key(
        focused.into(),
        key.to_core()?,
        mods.into(),
        repeating,
        current,
        step,
        maximum,
    )
    .map(|(volume, unmute)| VolumeKeyChange { volume, unmute })
}

/// The speed `steps` quarters away from `current`.
#[uniffi::export]
pub fn step_speed(current: f64, steps: i32) -> f64 {
    core::step_speed(current, steps)
}

/// The time a digit key jumps to in a file of `duration` seconds.
#[uniffi::export]
pub fn percent_target(digit: u8, duration: f64) -> f64 {
    core::percent_target(digit, duration)
}

/// What a turn of the wheel does when no panel takes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum WheelTarget {
    Zoom,
    ImageZoom,
    /// Zooms a 3D model at the pointer.
    Model,
    Volume,
}

mirror_enum!(core::WheelTarget, WheelTarget; Zoom, ImageZoom, Model, Volume);

/// Where a wheel turn or a two-finger scroll goes.
#[uniffi::export]
pub fn wheel_target(
    model: bool,
    is360: bool,
    image_zoom: bool,
    command: bool,
    over_volume_control: bool,
) -> WheelTarget {
    core::wheel_target(model, is360, image_zoom, command, over_volume_control).into()
}

#[cfg(test)]
mod tests;
