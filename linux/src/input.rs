//! Keyboard mapping and wheel steps: keys to application commands (the table of the specification,
//! with Ctrl where it says Ctrl on Windows). Pure: no GTK types, so the whole table is unit tested.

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
    F11,
    Print,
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
    OpenFile,
    Screenshot,
    Quit,
    /// Ctrl+, : the settings panel.
    OpenSettings,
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

/// Maps a key press to a command. `focus_active` is true while a control has the keyboard focus.
pub fn map_key(key: Key, m: Mods, focus_active: bool) -> Option<Command> {
    if m.alt {
        return (key == Key::Enter).then_some(Command::ToggleFullscreen);
    }
    if m.ctrl {
        return match key {
            Key::Char('o') => Some(Command::OpenFile),
            Key::Char('s') => Some(Command::Screenshot),
            // Ctrl+Q and Ctrl+W are how GNOME applications quit.
            Key::Char('w') | Key::Char('q') => Some(Command::Quit),
            Key::Char(',') => Some(Command::OpenSettings),
            Key::Left => Some(Command::LookStep { yaw: -1, pitch: 0 }),
            Key::Right => Some(Command::LookStep { yaw: 1, pitch: 0 }),
            Key::Up => Some(Command::LookStep { yaw: 0, pitch: 1 }),
            Key::Down => Some(Command::LookStep { yaw: 0, pitch: -1 }),
            // `=` is the unshifted Plus key of most layouts; the keypad keys give `+` and `-`.
            Key::Char('+') | Key::Char('=') => Some(Command::ZoomView(1)),
            Key::Char('-') | Key::Char('_') => Some(Command::ZoomView(-1)),
            _ => None,
        };
    }
    let dir = |positive: Key| if key == positive { 1 } else { -1 };
    match key {
        Key::Space | Key::Enter if focus_active => Some(Command::ActivateFocused),
        Key::Space => Some(Command::TogglePause),
        Key::Enter | Key::F11 => Some(Command::ToggleFullscreen),
        Key::Escape => Some(Command::LeaveFullscreen),
        Key::Left | Key::Right if m.shift => Some(Command::FrameOrMinute(dir(Key::Right))),
        Key::Left | Key::Right => Some(Command::SeekStep(dir(Key::Right))),
        Key::Up | Key::Down => Some(Command::VolumeStep(dir(Key::Up))),
        Key::Backspace => Some(Command::SpeedReset),
        Key::PageUp => Some(Command::PreviousChapter),
        Key::PageDown => Some(Command::NextChapter),
        Key::Print => Some(Command::Screenshot),
        Key::Tab => Some(Command::MoveFocus { backwards: m.shift }),
        // `[` and `]` are matched as characters: they sit on different keys on different layouts.
        Key::Char('[') => Some(Command::SpeedStep(-1)),
        Key::Char(']') => Some(Command::SpeedStep(1)),
        Key::Char('k') => Some(Command::TogglePause),
        Key::Char('f') => Some(Command::ToggleFullscreen),
        Key::Char('i') => Some(Command::TogglePip),
        Key::Char('j') => Some(Command::SeekSecs(-10.0)),
        Key::Char('l') => Some(Command::SeekSecs(10.0)),
        Key::Char('m') => Some(Command::ToggleMute),
        Key::Char('n') => Some(Command::NextFile),
        Key::Char('p') => Some(Command::PreviousFile),
        Key::Char('s') => Some(Command::CycleSubtitles),
        Key::Char('a') => Some(Command::CycleAudio),
        Key::Char('q') => Some(Command::Quit),
        Key::Char('r') => Some(Command::ResetView),
        _ => None,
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
            | Command::VolumeStep(_)
            | Command::ToggleMute
            | Command::OpenSettings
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
    fn ignores_unmapped_and_modified_keys() {
        assert_eq!(map_key(c('z'), NONE, false), None);
        assert_eq!(map_key(c('f'), CTRL, false), None);
        assert_eq!(map_key(c('k'), CTRL, false), None);
        assert_eq!(map_key(Key::PageUp, CTRL, false), None);
        assert_eq!(map_key(c('r'), CTRL, false), None);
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
            Command::MoveFocus { backwards: false },
        ] {
            assert!(!repeats(cmd), "{cmd:?}");
        }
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
}
