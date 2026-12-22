//! The types of the keyboard shortcut map: commands, modifiers and bindings.

use crate::strings::{self, Key as Text};
pub use lanterna_core::media::profile::KeyScope;
use windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY;

/// What a turn of the mouse wheel does when no panel takes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WheelTarget {
    /// Zooms the 360 view.
    Zoom,
    /// Zooms a flat image at the pointer.
    ImageZoom,
    /// Zooms a 3D model at the pointer.
    Model,
    /// Steps the volume.
    Volume,
}

/// Where a wheel turn goes: on a 3D model it always zooms at the pointer; on a flat image (`zoom_pan && !is_360`), both plain and Ctrl+wheel
/// zoom at the pointer; on a 360 view, the wheel zooms except over the volume controls unless Ctrl
/// is held; elsewhere it steps the volume.
pub fn wheel_target(
    model: bool,
    is_360: bool,
    image_zoom: bool,
    ctrl: bool,
    over_volume_control: bool,
) -> WheelTarget {
    if model {
        WheelTarget::Model
    } else if is_360 && (ctrl || !over_volume_control) {
        WheelTarget::Zoom
    } else if image_zoom {
        WheelTarget::ImageZoom
    } else {
        WheelTarget::Volume
    }
}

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
    /// 0–9: jump to `percent * 10` percent of the duration.
    SeekPercent(u8),
    /// Shift+arrow: one frame while paused, otherwise one minute.
    FrameOrMinute(i32),
    /// `,` / `.`: one frame back or forward while paused.
    FrameStep(i32),
    /// Volume in steps of `settings.volume_step`.
    VolumeStep(i32),
    ToggleMute,
    /// Speed in steps of 0.25.
    SpeedStep(i32),
    SpeedReset,
    NextChapter,
    PreviousChapter,
    /// X: skip the intro, recap or credits being played (or undo the automatic skip).
    SkipIntro,
    /// Shift+X: mark the start of the intro of the series, then its end.
    MarkIntro,
    /// T: the next setting of the sleep timer.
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
    /// Context menu at the keyboard-friendly spot (menu key, Shift+F10).
    ShowMenu,
    /// Ctrl+, : the settings panel.
    OpenSettings,
    /// F1: the keyboard shortcuts panel (toggles).
    ShowShortcuts,
    /// I: compact always-on-top window.
    TogglePip,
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
    /// Space (flat image): start or stop the slideshow.
    ToggleSlideshow,
    /// Z (flat image): toggle between Fit and actual size.
    ImageToggleActualSize,
    /// Plus / Minus (flat image): zoom in (+1) or out (-1) around the centre.
    ImageZoom(i32),
    /// Ctrl+0 (flat image): reset zoom and pan to Fit.
    ImageResetView,
    /// L (picture with a clip): play or stop the motion of a photo.
    ToggleMotion,
    /// I (picture): open or close the information panel of the picture.
    ShowImageInfo,
    /// R / Shift+R (flat image): rotate 90 degrees clockwise (+1) or counterclockwise (-1).
    RotateStep(i32),
    /// Plus / Minus (3D model): zoom in (+1) or out (-1) around the centre.
    ModelZoom(i32),
    /// Ctrl+0 (3D model): back to the first view.
    ModelResetView,
    /// Space (3D model): the model turns by itself, or stops.
    ToggleTurntable,
    /// W (3D model): the edges instead of the faces, or back.
    ToggleWireframe,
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
    Models,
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
        Topic::Models,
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
            Topic::Images => Text::ImageFiles,
            Topic::Models => Text::ModelFiles,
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
    pub(crate) fn holds(self, focus_active: bool) -> bool {
        match self {
            When::Always => true,
            When::Focused => focus_active,
            When::Unfocused => !focus_active,
        }
    }

    #[cfg(test)]
    pub(crate) fn overlaps(self, other: When) -> bool {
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
    pub scope: KeyScope,
    pub command: Command,
    pub topic: Topic,
    /// What the shortcut does, in the user's language. Bindings of one topic with the same text share a line.
    pub text: Text,
}
