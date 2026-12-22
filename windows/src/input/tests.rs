use super::*;
use crate::strings;
use lanterna_core::{MediaKind, MediaProfile};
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
const TIMED: KeyScope = KeyScope::Timed;
const IMAGE: KeyScope = KeyScope::Image;
const MODEL: KeyScope = KeyScope::Model;

#[test]
fn follows_the_specification_table() {
    assert_eq!(
        map_key(VK_SPACE, NONE, false, TIMED),
        Some(Command::TogglePause)
    );
    assert_eq!(
        map_key(key('K'), NONE, false, TIMED),
        Some(Command::TogglePause)
    );
    assert_eq!(
        map_key(key('F'), NONE, false, TIMED),
        Some(Command::ToggleFullscreen)
    );
    assert_eq!(
        map_key(VK_RETURN, NONE, false, TIMED),
        Some(Command::ToggleFullscreen)
    );
    assert_eq!(
        map_key(VK_ESCAPE, NONE, false, TIMED),
        Some(Command::LeaveFullscreen)
    );
    assert_eq!(
        map_key(VK_LEFT, NONE, false, TIMED),
        Some(Command::SeekStep(-1))
    );
    assert_eq!(
        map_key(VK_RIGHT, NONE, false, TIMED),
        Some(Command::SeekStep(1))
    );
    assert_eq!(
        map_key(VK_LEFT, SHIFT, false, TIMED),
        Some(Command::FrameOrMinute(-1))
    );
    assert_eq!(
        map_key(VK_RIGHT, SHIFT, false, TIMED),
        Some(Command::FrameOrMinute(1))
    );
    assert_eq!(
        map_key(key('J'), NONE, false, TIMED),
        Some(Command::SeekSecs(-10.0))
    );
    assert_eq!(
        map_key(key('L'), NONE, false, TIMED),
        Some(Command::SeekSecs(10.0))
    );
    assert_eq!(
        map_key(VK_UP, NONE, false, TIMED),
        Some(Command::VolumeStep(1))
    );
    assert_eq!(
        map_key(VK_DOWN, NONE, false, TIMED),
        Some(Command::VolumeStep(-1))
    );
    assert_eq!(
        map_key(key('M'), NONE, false, TIMED),
        Some(Command::ToggleMute)
    );
    assert_eq!(
        map_key(VK_BACK, NONE, false, TIMED),
        Some(Command::SpeedReset)
    );
    assert_eq!(
        map_key(VK_PRIOR, NONE, false, TIMED),
        Some(Command::PreviousChapter)
    );
    assert_eq!(
        map_key(VK_NEXT, NONE, false, TIMED),
        Some(Command::NextChapter)
    );
    assert_eq!(
        map_key(key('N'), NONE, false, TIMED),
        Some(Command::NextFile)
    );
    assert_eq!(
        map_key(key('P'), NONE, false, TIMED),
        Some(Command::PreviousFile)
    );
    assert_eq!(
        map_key(key('S'), NONE, false, TIMED),
        Some(Command::CycleSubtitles)
    );
    assert_eq!(
        map_key(key('A'), NONE, false, TIMED),
        Some(Command::CycleAudio)
    );
    assert_eq!(
        map_key(key('O'), CTRL, false, TIMED),
        Some(Command::OpenFile)
    );
    assert_eq!(
        map_key(key('L'), CTRL, false, TIMED),
        Some(Command::OpenAddress)
    );
    assert_eq!(
        map_key(key('I'), CTRL, false, TIMED),
        Some(Command::ShowStatistics)
    );
    assert_eq!(
        map_key(key('V'), CTRL, false, TIMED),
        Some(Command::PasteAddress)
    );
    assert_eq!(
        map_key(key('S'), CTRL, false, TIMED),
        Some(Command::Screenshot)
    );
    assert_eq!(
        map_key(VK_SNAPSHOT, NONE, false, TIMED),
        Some(Command::Screenshot)
    );
    assert_eq!(map_key(key('Q'), NONE, false, TIMED), Some(Command::Quit));
    assert_eq!(map_key(key('W'), CTRL, false, TIMED), Some(Command::Quit));
    assert_eq!(
        map_key(key('I'), NONE, false, TIMED),
        Some(Command::TogglePip)
    );
    assert_eq!(
        map_key(VK_OEM_COMMA, CTRL, false, TIMED),
        Some(Command::OpenSettings)
    );
    assert_eq!(
        map_key(VK_APPS, NONE, false, TIMED),
        Some(Command::ShowMenu)
    );
    assert_eq!(
        map_key(VK_F10, SHIFT, false, TIMED),
        Some(Command::ShowMenu)
    );
}

#[test]
fn ignores_unmapped_and_modified_keys() {
    assert_eq!(map_key(key('Y'), NONE, false, TIMED), None);
    assert_eq!(map_key(key('F'), CTRL, false, TIMED), None);
    assert_eq!(map_key(key('K'), CTRL, false, TIMED), None);
    assert_eq!(map_key(VK_PRIOR, CTRL, false, TIMED), None);
    assert_eq!(
        map_key(key('R'), Mods { alt: true, ..NONE }, false, TIMED),
        None
    );
    assert_eq!(
        map_key(VK_RETURN, Mods { alt: true, ..NONE }, false, TIMED),
        Some(Command::ToggleFullscreen)
    );
    assert_eq!(
        map_key(key('F'), Mods { alt: true, ..NONE }, false, TIMED),
        None
    );
}

#[test]
fn view_keys_for_360_video() {
    assert_eq!(
        map_key(VK_LEFT, CTRL, false, TIMED),
        Some(Command::LookStep { yaw: -1, pitch: 0 })
    );
    assert_eq!(
        map_key(VK_RIGHT, CTRL, false, TIMED),
        Some(Command::LookStep { yaw: 1, pitch: 0 })
    );
    assert_eq!(
        map_key(VK_UP, CTRL, false, TIMED),
        Some(Command::LookStep { yaw: 0, pitch: 1 })
    );
    assert_eq!(
        map_key(VK_DOWN, CTRL, false, TIMED),
        Some(Command::LookStep { yaw: 0, pitch: -1 })
    );
    assert_eq!(
        map_key(VK_OEM_PLUS, CTRL, false, TIMED),
        Some(Command::ZoomView(1))
    );
    assert_eq!(
        map_key(VK_OEM_MINUS, CTRL, false, TIMED),
        Some(Command::ZoomView(-1))
    );
    assert_eq!(
        map_key(VK_ADD, CTRL, false, TIMED),
        Some(Command::ZoomView(1))
    );
    assert_eq!(
        map_key(VK_SUBTRACT, CTRL, false, TIMED),
        Some(Command::ZoomView(-1))
    );
    assert_eq!(
        map_key(key('R'), NONE, false, TIMED),
        Some(Command::ResetView)
    );
    // the plain arrows keep seeking and the volume
    assert_eq!(
        map_key(VK_LEFT, NONE, false, TIMED),
        Some(Command::SeekStep(-1))
    );
    assert_eq!(
        map_key(VK_UP, NONE, false, TIMED),
        Some(Command::VolumeStep(1))
    );
}

#[test]
fn image_scope_maps_every_image_binding_and_silences_timed_only_keys() {
    // Arrows step files on images and seek on video.
    assert_eq!(
        map_key(VK_LEFT, NONE, false, IMAGE),
        Some(Command::PreviousFile)
    );
    assert_eq!(
        map_key(VK_RIGHT, NONE, false, IMAGE),
        Some(Command::NextFile)
    );
    assert_eq!(
        map_key(VK_LEFT, NONE, false, TIMED),
        Some(Command::SeekStep(-1))
    );
    assert_eq!(
        map_key(VK_RIGHT, NONE, false, TIMED),
        Some(Command::SeekStep(1))
    );

    // Space toggles slideshow when unfocused, activates when focused.
    assert_eq!(
        map_key(VK_SPACE, NONE, false, IMAGE),
        Some(Command::ToggleSlideshow)
    );
    assert_eq!(
        map_key(VK_SPACE, NONE, true, IMAGE),
        Some(Command::ActivateFocused)
    );

    // Z toggles fit / actual size; Ctrl+0 / Ctrl+Numpad0 resets to fit.
    assert_eq!(
        map_key(key('Z'), NONE, false, IMAGE),
        Some(Command::ImageToggleActualSize)
    );
    assert_eq!(
        map_key(key('0'), CTRL, false, IMAGE),
        Some(Command::ImageResetView)
    );
    assert_eq!(
        map_key(VK_NUMPAD0, CTRL, false, IMAGE),
        Some(Command::ImageResetView)
    );

    // Plus / Minus (plain and Ctrl, main and numpad) zoom in / out.
    for mods in [NONE, SHIFT, CTRL] {
        assert_eq!(
            map_key(VK_OEM_PLUS, mods, false, IMAGE),
            Some(Command::ImageZoom(1))
        );
        assert_eq!(
            map_key(VK_ADD, mods, false, IMAGE),
            Some(Command::ImageZoom(1))
        );
        assert_eq!(
            map_key(VK_OEM_MINUS, mods, false, IMAGE),
            Some(Command::ImageZoom(-1))
        );
        assert_eq!(
            map_key(VK_SUBTRACT, mods, false, IMAGE),
            Some(Command::ImageZoom(-1))
        );
    }

    // R rotates clockwise, Shift+R counterclockwise.
    assert_eq!(
        map_key(key('R'), NONE, false, IMAGE),
        Some(Command::RotateStep(1))
    );
    assert_eq!(
        map_key(key('R'), SHIFT, false, IMAGE),
        Some(Command::RotateStep(-1))
    );

    // K keeps play/pause and , . / Shift+arrows keep frame stepping for animations.
    assert_eq!(
        map_key(key('K'), NONE, false, IMAGE),
        Some(Command::TogglePause)
    );
    assert_eq!(map_char(',', IMAGE), Some(Command::FrameStep(-1)));
    assert_eq!(map_char('.', IMAGE), Some(Command::FrameStep(1)));
    assert_eq!(
        map_key(VK_LEFT, SHIFT, false, IMAGE),
        Some(Command::FrameOrMinute(-1))
    );
    assert_eq!(
        map_key(VK_RIGHT, SHIFT, false, IMAGE),
        Some(Command::FrameOrMinute(1))
    );

    // Keys that make no sense on images do not match in Image scope.
    for (vk, mods) in [
        (VK_UP, NONE),
        (VK_DOWN, NONE),
        (key('M'), NONE),
        (key('A'), NONE),
        (key('C'), NONE),
        (key('S'), NONE),
        (key('G'), NONE),
        (key('H'), NONE),
        (key('G'), SHIFT),
        (key('H'), SHIFT),
        (key('B'), NONE),
        (key('D'), NONE),
        (VK_BACK, NONE),
        (VK_PRIOR, NONE),
        (VK_NEXT, NONE),
    ] {
        assert_eq!(
            map_key(vk, mods, false, IMAGE),
            None,
            "{vk:?} {mods:?} should not bind in Image scope"
        );
    }
    for ch in ['[', ']', '<', '>'] {
        assert_eq!(map_char(ch, IMAGE), None);
    }

    // No file open -> Timed scope active; a picture is in the Image scope.
    assert_eq!(
        KeyScope::for_state(false, MediaProfile::for_kind(MediaKind::Image)),
        TIMED
    );
    assert_eq!(
        KeyScope::for_state(true, MediaProfile::for_kind(MediaKind::Image)),
        IMAGE
    );
}

#[test]
fn focus_changes_what_space_and_enter_do() {
    assert_eq!(
        map_key(VK_SPACE, NONE, true, TIMED),
        Some(Command::ActivateFocused)
    );
    assert_eq!(
        map_key(VK_RETURN, NONE, true, TIMED),
        Some(Command::ActivateFocused)
    );
    assert_eq!(
        map_key(VK_TAB, NONE, false, TIMED),
        Some(Command::MoveFocus { backwards: false })
    );
    assert_eq!(
        map_key(VK_TAB, SHIFT, false, TIMED),
        Some(Command::MoveFocus { backwards: true })
    );
}

#[test]
fn brackets_adjust_speed() {
    assert_eq!(map_char('[', TIMED), Some(Command::SpeedStep(-1)));
    assert_eq!(map_char(']', TIMED), Some(Command::SpeedStep(1)));
    assert_eq!(map_char('x', TIMED), None);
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
fn a_picture_shown_as_a_sphere_keeps_its_keys_and_turns_the_view() {
    use super::commands::{ViewInstead, view_instead};
    // The look keys work in the scope of a picture as in that of a video.
    for scope in [TIMED, IMAGE] {
        assert_eq!(
            map_key(VK_LEFT, CTRL, false, scope),
            Some(Command::LookStep { yaw: -1, pitch: 0 })
        );
        assert_eq!(
            map_key(VK_UP, CTRL, false, scope),
            Some(Command::LookStep { yaw: 0, pitch: 1 })
        );
    }
    // Ctrl +/- are the zoom of the scope; the picture's one zooms the view when it is a sphere.
    assert_eq!(
        map_key(VK_OEM_PLUS, CTRL, false, IMAGE),
        Some(Command::ImageZoom(1))
    );
    assert_eq!(
        view_instead(Command::ImageZoom(-1)),
        Some(ViewInstead::Zoom(-1))
    );
    // Fit, Actual size and the turns go back to the first view.
    assert_eq!(
        map_key(key('Z'), NONE, false, IMAGE),
        Some(Command::ImageToggleActualSize)
    );
    for cmd in [
        Command::ImageToggleActualSize,
        Command::ImageResetView,
        Command::RotateStep(1),
        Command::RotateStep(-1),
    ] {
        assert_eq!(view_instead(cmd), Some(ViewInstead::Reset), "{cmd:?}");
    }
    // The keys of a picture that are not about the view stay what they are.
    for cmd in [
        Command::PreviousFile,
        Command::NextFile,
        Command::ToggleSlideshow,
        Command::ShowImageInfo,
        Command::TogglePip,
    ] {
        assert_eq!(view_instead(cmd), None, "{cmd:?}");
    }
    assert_eq!(
        map_key(key('I'), NONE, false, IMAGE),
        Some(Command::ShowImageInfo)
    );
}

#[test]
fn every_table_row_maps_back_to_its_command() {
    for b in BINDINGS {
        let scopes: &[KeyScope] = match b.scope {
            KeyScope::Any => &[TIMED, IMAGE, MODEL],
            KeyScope::Timed => &[TIMED],
            KeyScope::Image => &[IMAGE],
            KeyScope::Model => &[MODEL],
        };
        for &scope in scopes {
            let got = match b.key {
                KeyCode::Vk(vk) => map_key(vk, mods_of(b.modifier), b.when == When::Focused, scope),
                KeyCode::Char(c) => map_char(c, scope),
            };
            assert_eq!(got, Some(b.command), "{b:?} in {scope:?}");
        }
    }
}

#[test]
fn no_two_rows_conflict() {
    for (i, a) in BINDINGS.iter().enumerate() {
        for b in &BINDINGS[i + 1..] {
            let same_keys = a.key == b.key && a.modifier == b.modifier;
            assert!(
                !(same_keys && a.when.overlaps(b.when) && a.scope.overlaps(b.scope)),
                "{a:?} conflicts with {b:?}"
            );
        }
    }
}

#[test]
fn f1_toggles_the_shortcuts_panel() {
    assert_eq!(
        map_key(VK_F1, NONE, false, TIMED),
        Some(Command::ShowShortcuts)
    );
    assert_eq!(
        map_key(VK_F1, NONE, true, TIMED),
        Some(Command::ShowShortcuts)
    );
    assert_eq!(
        map_key(VK_F1, NONE, false, IMAGE),
        Some(Command::ShowShortcuts)
    );
    assert_eq!(map_key(VK_F1, CTRL, false, TIMED), None);
}

#[test]
fn playback_preference_shortcuts_use_the_expected_modifiers() {
    for (letter, sub, audio) in [('G', -100, -50), ('H', 100, 50)] {
        assert_eq!(
            map_key(key(letter), NONE, false, TIMED),
            Some(Command::SubtitleDelay(sub))
        );
        assert_eq!(
            map_key(key(letter), SHIFT, false, TIMED),
            Some(Command::AudioDelay(audio))
        );
    }
    assert_eq!(
        map_key(key('D'), NONE, false, TIMED),
        Some(Command::ToggleClearerDialogue)
    );
    assert_eq!(
        map_key(key('R'), CTRL, false, TIMED),
        Some(Command::CycleRepeat)
    );
    assert_eq!(
        map_key(key('R'), NONE, false, TIMED),
        Some(Command::ResetView)
    );
    assert_eq!(
        map_key(key('B'), NONE, false, TIMED),
        Some(Command::RepeatAb)
    );
    assert_eq!(
        map_key(key('P'), CTRL, false, TIMED),
        Some(Command::ShowPlaylist)
    );
    assert_eq!(
        map_key(key('P'), NONE, false, TIMED),
        Some(Command::PreviousFile)
    );
    assert_eq!(
        map_key(key('Z'), NONE, false, TIMED),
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
        map_key(key('C'), NONE, false, TIMED),
        Some(Command::ToggleSubtitles)
    );
    assert_eq!(map_char(',', TIMED), Some(Command::FrameStep(-1)));
    assert_eq!(map_char('.', TIMED), Some(Command::FrameStep(1)));
    assert_eq!(map_char('<', TIMED), Some(Command::SpeedStep(-1)));
    assert_eq!(map_char('>', TIMED), Some(Command::SpeedStep(1)));
    // Bound by character so layout differences (e.g. Shift+< on Italian) still match `<` and `>`.
    assert_eq!(map_key(VK_OEM_COMMA, NONE, false, TIMED), None);
    assert_eq!(map_key(VK_OEM_COMMA, SHIFT, false, TIMED), None);
    for d in 0u8..=9 {
        let ch = (b'0' + d) as char;
        assert_eq!(
            map_key(key(ch), NONE, false, TIMED),
            Some(Command::SeekPercent(d))
        );
        let num = VIRTUAL_KEY(VK_NUMPAD0.0 + u16::from(d));
        assert_eq!(
            map_key(num, NONE, false, TIMED),
            Some(Command::SeekPercent(d))
        );
    }
    assert_eq!(
        map_key(VK_NUMPAD0, NONE, false, TIMED),
        Some(Command::SeekPercent(0))
    );
    assert_eq!(
        map_key(VK_NUMPAD9, NONE, false, TIMED),
        Some(Command::SeekPercent(9))
    );
    assert_eq!(
        tooltip_key(Command::ToggleFullscreen, TIMED).as_deref(),
        Some("f")
    );
    assert_eq!(
        tooltip_key(Command::TogglePause, TIMED).as_deref(),
        Some("k")
    );
    assert_eq!(
        tooltip_key(Command::ToggleSubtitles, TIMED).as_deref(),
        Some("c")
    );
    assert_eq!(
        tooltip_key(Command::PreviousFile, TIMED).as_deref(),
        Some("p")
    );
    assert_eq!(
        tooltip_key(Command::PreviousFile, IMAGE).as_deref(),
        Some("\u{2190}")
    );
    assert_eq!(
        tooltip_key(Command::ImageToggleActualSize, IMAGE).as_deref(),
        Some("z")
    );
    assert_eq!(
        tooltip_key(Command::RotateStep(1), IMAGE).as_deref(),
        Some("r")
    );
}

#[test]
fn the_wheel_zooms_a_360_video_except_over_the_volume_controls() {
    assert_eq!(
        wheel_target(false, true, false, false, false),
        WheelTarget::Zoom
    );
    assert_eq!(
        wheel_target(false, true, false, true, false),
        WheelTarget::Zoom
    );
    assert_eq!(
        wheel_target(false, true, false, false, true),
        WheelTarget::Volume
    );
    assert_eq!(
        wheel_target(false, true, false, true, true),
        WheelTarget::Zoom
    );
}

#[test]
fn the_wheel_zooms_a_flat_image_for_both_plain_and_ctrl_and_is_volume_on_flat_video() {
    for ctrl in [false, true] {
        for over in [false, true] {
            assert_eq!(
                wheel_target(false, false, true, ctrl, over),
                WheelTarget::ImageZoom
            );
            assert_eq!(
                wheel_target(false, false, false, ctrl, over),
                WheelTarget::Volume
            );
        }
    }
}

#[test]
fn the_wheel_always_zooms_a_model_at_the_pointer() {
    for is_360 in [false, true] {
        for ctrl in [false, true] {
            for over in [false, true] {
                assert_eq!(
                    wheel_target(true, is_360, false, ctrl, over),
                    WheelTarget::Model
                );
            }
        }
    }
}

#[test]
fn i_opens_the_picture_information_only_in_the_image_scope() {
    assert_eq!(
        map_key(key('I'), NONE, false, IMAGE),
        Some(Command::ShowImageInfo)
    );
    // The video scope keeps I for picture-in-picture; Ctrl+I stays statistics in both.
    assert_eq!(
        map_key(key('I'), NONE, false, TIMED),
        Some(Command::TogglePip)
    );
    for scope in [TIMED, IMAGE] {
        assert_eq!(
            map_key(key('I'), CTRL, false, scope),
            Some(Command::ShowStatistics)
        );
    }
}

#[test]
fn the_shortcuts_panel_lists_the_picture_information_under_images() {
    strings::set_language(strings::Lang::En);
    let row = BINDINGS
        .iter()
        .find(|b| b.command == Command::ShowImageInfo)
        .expect("a binding");
    assert_eq!(row.topic, Topic::Images);
    assert_eq!(strings::text(row.text), "Image information");
}

#[test]
fn i_opens_the_information_of_a_model_under_its_own_topic() {
    strings::set_language(strings::Lang::En);
    assert_eq!(
        map_key(key('I'), NONE, false, MODEL),
        Some(Command::ShowImageInfo)
    );
    let row = BINDINGS
        .iter()
        .find(|b| b.command == Command::ShowImageInfo && b.scope == MODEL)
        .expect("a model binding");
    assert_eq!(row.topic, Topic::Models);
    assert_eq!(strings::text(row.text), "Information");
}

#[test]
fn l_plays_the_motion_of_a_picture_and_keeps_its_other_meanings() {
    assert_eq!(
        map_key(key('L'), NONE, false, IMAGE),
        Some(Command::ToggleMotion)
    );
    assert_eq!(
        map_key(key('L'), NONE, false, TIMED),
        Some(Command::SeekSecs(10.0))
    );
    assert_eq!(
        map_key(key('L'), CTRL, false, IMAGE),
        Some(Command::OpenAddress)
    );
}
