//! Keyboard mapping: virtual keys to application commands (the table of the specification).

use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_ADD, VK_APPS, VK_BACK, VK_DOWN, VK_ESCAPE, VK_F10, VK_F11, VK_LEFT, VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PLUS, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SNAPSHOT, VK_SPACE,
    VK_SUBTRACT, VK_TAB, VK_UP,
};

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
    OpenFile,
    Screenshot,
    Quit,
    /// Context menu at the keyboard-friendly spot (menu key, Shift+F10).
    ShowMenu,
    /// Ctrl+, : the settings panel.
    OpenSettings,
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

const fn letter(c: char) -> u16 {
    c as u16
}

/// Maps a key press to a command. `focus_active` is true while a control has the keyboard focus.
pub fn map_key(vk: VIRTUAL_KEY, m: Mods, focus_active: bool) -> Option<Command> {
    let code = vk.0;
    if m.alt {
        return (vk == VK_RETURN).then_some(Command::ToggleFullscreen);
    }
    if m.ctrl {
        return match code {
            c if c == letter('O') => Some(Command::OpenFile),
            c if c == letter('S') => Some(Command::Screenshot),
            c if c == letter('W') => Some(Command::Quit),
            _ if vk == VK_OEM_COMMA => Some(Command::OpenSettings),
            _ if vk == VK_LEFT => Some(Command::LookStep { yaw: -1, pitch: 0 }),
            _ if vk == VK_RIGHT => Some(Command::LookStep { yaw: 1, pitch: 0 }),
            _ if vk == VK_UP => Some(Command::LookStep { yaw: 0, pitch: 1 }),
            _ if vk == VK_DOWN => Some(Command::LookStep { yaw: 0, pitch: -1 }),
            _ if vk == VK_OEM_PLUS || vk == VK_ADD => Some(Command::ZoomView(1)),
            _ if vk == VK_OEM_MINUS || vk == VK_SUBTRACT => Some(Command::ZoomView(-1)),
            _ => None,
        };
    }
    let dir = |positive: VIRTUAL_KEY| if vk == positive { 1 } else { -1 };
    match vk {
        VK_SPACE if focus_active => Some(Command::ActivateFocused),
        VK_RETURN if focus_active => Some(Command::ActivateFocused),
        VK_SPACE => Some(Command::TogglePause),
        VK_RETURN | VK_F11 => Some(Command::ToggleFullscreen),
        VK_ESCAPE => Some(Command::LeaveFullscreen),
        VK_LEFT | VK_RIGHT if m.shift => Some(Command::FrameOrMinute(dir(VK_RIGHT))),
        VK_LEFT | VK_RIGHT => Some(Command::SeekStep(dir(VK_RIGHT))),
        VK_UP | VK_DOWN => Some(Command::VolumeStep(dir(VK_UP))),
        VK_BACK => Some(Command::SpeedReset),
        VK_PRIOR => Some(Command::PreviousChapter),
        VK_NEXT => Some(Command::NextChapter),
        VK_SNAPSHOT => Some(Command::Screenshot),
        VK_APPS => Some(Command::ShowMenu),
        VK_F10 if m.shift => Some(Command::ShowMenu),
        VK_TAB => Some(Command::MoveFocus { backwards: m.shift }),
        _ => match code {
            c if c == letter('K') => Some(Command::TogglePause),
            c if c == letter('F') => Some(Command::ToggleFullscreen),
            c if c == letter('J') => Some(Command::SeekSecs(-10.0)),
            c if c == letter('L') => Some(Command::SeekSecs(10.0)),
            c if c == letter('M') => Some(Command::ToggleMute),
            c if c == letter('N') => Some(Command::NextFile),
            c if c == letter('P') => Some(Command::PreviousFile),
            c if c == letter('S') => Some(Command::CycleSubtitles),
            c if c == letter('A') => Some(Command::CycleAudio),
            c if c == letter('I') => Some(Command::TogglePip),
            c if c == letter('Q') => Some(Command::Quit),
            c if c == letter('R') => Some(Command::ResetView),
            _ => None,
        },
    }
}

/// Layout-independent characters: `[` and `]` need different keys on different keyboards.
pub fn map_char(c: char) -> Option<Command> {
    match c {
        '[' => Some(Command::SpeedStep(-1)),
        ']' => Some(Command::SpeedStep(1)),
        _ => None,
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
        assert_eq!(map_key(key('Z'), NONE, false), None);
        assert_eq!(map_key(key('F'), CTRL, false), None);
        assert_eq!(map_key(key('K'), CTRL, false), None);
        assert_eq!(map_key(VK_PRIOR, CTRL, false), None);
        assert_eq!(map_key(key('R'), CTRL, false), None);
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
}
