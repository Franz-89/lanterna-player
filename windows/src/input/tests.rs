use super::*;
use crate::strings;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_ADD, VK_APPS, VK_BACK, VK_DOWN, VK_ESCAPE, VK_F1, VK_F10, VK_LEFT, VK_NEXT,
    VK_NUMPAD0, VK_NUMPAD9, VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PLUS, VK_PRIOR, VK_RETURN, VK_RIGHT,
    VK_SNAPSHOT, VK_SPACE, VK_SUBTRACT, VK_TAB, VK_UP,
};

fn key(c: char) -> VIRTUAL_KEY {
    VIRTUAL_KEY(c as u16)
}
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

#[test]
fn follows_the_specification_table() {
    assert_eq!(map_key(VK_SPACE, NONE, false), Some(Command::TogglePause));
    assert_eq!(map_key(key('K'), NONE, false), Some(Command::TogglePause));
    assert_eq!(
        map_key(key('F'), NONE, false),
        Some(Command::ToggleFullscreen)
    );
    assert_eq!(
        map_key(VK_RETURN, NONE, false),
        Some(Command::ToggleFullscreen)
    );
    assert_eq!(
        map_key(VK_ESCAPE, NONE, false),
        Some(Command::LeaveFullscreen)
    );
    assert_eq!(map_key(VK_LEFT, NONE, false), Some(Command::SeekStep(-1)));
    assert_eq!(map_key(VK_RIGHT, NONE, false), Some(Command::SeekStep(1)));
    assert_eq!(
        map_key(VK_LEFT, SHIFT, false),
        Some(Command::FrameOrMinute(-1))
    );
    assert_eq!(
        map_key(VK_RIGHT, SHIFT, false),
        Some(Command::FrameOrMinute(1))
    );
    assert_eq!(
        map_key(key('J'), NONE, false),
        Some(Command::SeekSecs(-10.0))
    );
    assert_eq!(
        map_key(key('L'), NONE, false),
        Some(Command::SeekSecs(10.0))
    );
    assert_eq!(map_key(VK_UP, NONE, false), Some(Command::VolumeStep(1)));
    assert_eq!(map_key(VK_DOWN, NONE, false), Some(Command::VolumeStep(-1)));
    assert_eq!(map_key(key('M'), NONE, false), Some(Command::ToggleMute));
    assert_eq!(map_key(VK_BACK, NONE, false), Some(Command::SpeedReset));
    assert_eq!(
        map_key(VK_PRIOR, NONE, false),
        Some(Command::PreviousChapter)
    );
    assert_eq!(map_key(VK_NEXT, NONE, false), Some(Command::NextChapter));
    assert_eq!(map_key(key('N'), NONE, false), Some(Command::NextFile));
    assert_eq!(map_key(key('P'), NONE, false), Some(Command::PreviousFile));
    assert_eq!(
        map_key(key('S'), NONE, false),
        Some(Command::CycleSubtitles)
    );
    assert_eq!(map_key(key('A'), NONE, false), Some(Command::CycleAudio));
    assert_eq!(map_key(key('O'), CTRL, false), Some(Command::OpenFile));
    assert_eq!(map_key(key('L'), CTRL, false), Some(Command::OpenAddress));
    assert_eq!(
        map_key(key('I'), CTRL, false),
        Some(Command::ShowStatistics)
    );
    assert_eq!(map_key(key('V'), CTRL, false), Some(Command::PasteAddress));
    assert_eq!(map_key(key('S'), CTRL, false), Some(Command::Screenshot));
    assert_eq!(map_key(VK_SNAPSHOT, NONE, false), Some(Command::Screenshot));
    assert_eq!(map_key(key('Q'), NONE, false), Some(Command::Quit));
    assert_eq!(map_key(key('W'), CTRL, false), Some(Command::Quit));
    assert_eq!(map_key(key('I'), NONE, false), Some(Command::TogglePip));
    assert_eq!(
        map_key(VK_OEM_COMMA, CTRL, false),
        Some(Command::OpenSettings)
    );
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
    assert_eq!(
        map_key(VK_RETURN, Mods { alt: true, ..NONE }, false),
        Some(Command::ToggleFullscreen)
    );
    assert_eq!(map_key(key('F'), Mods { alt: true, ..NONE }, false), None);
}

#[test]
fn view_keys_for_360_video() {
    assert_eq!(
        map_key(VK_LEFT, CTRL, false),
        Some(Command::LookStep { yaw: -1, pitch: 0 })
    );
    assert_eq!(
        map_key(VK_RIGHT, CTRL, false),
        Some(Command::LookStep { yaw: 1, pitch: 0 })
    );
    assert_eq!(
        map_key(VK_UP, CTRL, false),
        Some(Command::LookStep { yaw: 0, pitch: 1 })
    );
    assert_eq!(
        map_key(VK_DOWN, CTRL, false),
        Some(Command::LookStep { yaw: 0, pitch: -1 })
    );
    assert_eq!(
        map_key(VK_OEM_PLUS, CTRL, false),
        Some(Command::ZoomView(1))
    );
    assert_eq!(
        map_key(VK_OEM_MINUS, CTRL, false),
        Some(Command::ZoomView(-1))
    );
    assert_eq!(map_key(VK_ADD, CTRL, false), Some(Command::ZoomView(1)));
    assert_eq!(
        map_key(VK_SUBTRACT, CTRL, false),
        Some(Command::ZoomView(-1))
    );
    assert_eq!(map_key(key('R'), NONE, false), Some(Command::ResetView));
    // the plain arrows keep seeking and the volume
    assert_eq!(map_key(VK_LEFT, NONE, false), Some(Command::SeekStep(-1)));
    assert_eq!(map_key(VK_UP, NONE, false), Some(Command::VolumeStep(1)));
}

#[test]
fn focus_changes_what_space_and_enter_do() {
    assert_eq!(
        map_key(VK_SPACE, NONE, true),
        Some(Command::ActivateFocused)
    );
    assert_eq!(
        map_key(VK_RETURN, NONE, true),
        Some(Command::ActivateFocused)
    );
    assert_eq!(
        map_key(VK_TAB, NONE, false),
        Some(Command::MoveFocus { backwards: false })
    );
    assert_eq!(
        map_key(VK_TAB, SHIFT, false),
        Some(Command::MoveFocus { backwards: true })
    );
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
        assert_eq!(
            map_key(key(letter), NONE, false),
            Some(Command::SubtitleDelay(sub))
        );
        assert_eq!(
            map_key(key(letter), SHIFT, false),
            Some(Command::AudioDelay(audio))
        );
    }
    assert_eq!(
        map_key(key('D'), NONE, false),
        Some(Command::ToggleClearerDialogue)
    );
    assert_eq!(map_key(key('R'), CTRL, false), Some(Command::CycleRepeat));
    assert_eq!(map_key(key('R'), NONE, false), Some(Command::ResetView));
    assert_eq!(map_key(key('B'), NONE, false), Some(Command::RepeatAb));
    assert_eq!(map_key(key('P'), CTRL, false), Some(Command::ShowPlaylist));
    assert_eq!(map_key(key('P'), NONE, false), Some(Command::PreviousFile));
    assert_eq!(
        map_key(key('Z'), NONE, false),
        Some(Command::ToggleFillScreen)
    );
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

#[test]
fn youtube_keys_map_without_conflicts() {
    assert_eq!(
        map_key(key('C'), NONE, false),
        Some(Command::ToggleSubtitles)
    );
    assert_eq!(map_char(','), Some(Command::FrameStep(-1)));
    assert_eq!(map_char('.'), Some(Command::FrameStep(1)));
    assert_eq!(map_char('<'), Some(Command::SpeedStep(-1)));
    assert_eq!(map_char('>'), Some(Command::SpeedStep(1)));
    // Bound by character so layout differences (e.g. Shift+< on Italian) still match `<` and `>`.
    assert_eq!(map_key(VK_OEM_COMMA, NONE, false), None);
    assert_eq!(map_key(VK_OEM_COMMA, SHIFT, false), None);
    for d in 0u8..=9 {
        let ch = (b'0' + d) as char;
        assert_eq!(map_key(key(ch), NONE, false), Some(Command::SeekPercent(d)));
        let num = VIRTUAL_KEY(VK_NUMPAD0.0 + u16::from(d));
        assert_eq!(map_key(num, NONE, false), Some(Command::SeekPercent(d)));
    }
    assert_eq!(
        map_key(VK_NUMPAD0, NONE, false),
        Some(Command::SeekPercent(0))
    );
    assert_eq!(
        map_key(VK_NUMPAD9, NONE, false),
        Some(Command::SeekPercent(9))
    );
    assert_eq!(tooltip_key(Command::ToggleFullscreen).as_deref(), Some("f"));
    assert_eq!(tooltip_key(Command::TogglePause).as_deref(), Some("k"));
    assert_eq!(tooltip_key(Command::ToggleSubtitles).as_deref(), Some("c"));
}

#[test]
fn the_wheel_zooms_a_360_video_except_over_the_volume_controls() {
    assert_eq!(wheel_target(true, false, false), WheelTarget::Zoom);
    assert_eq!(wheel_target(true, true, false), WheelTarget::Zoom);
    assert_eq!(wheel_target(true, false, true), WheelTarget::Volume);
    assert_eq!(wheel_target(true, true, true), WheelTarget::Zoom);
}

#[test]
fn the_wheel_is_the_volume_on_flat_video() {
    for ctrl in [false, true] {
        for over in [false, true] {
            assert_eq!(wheel_target(false, ctrl, over), WheelTarget::Volume);
        }
    }
}
