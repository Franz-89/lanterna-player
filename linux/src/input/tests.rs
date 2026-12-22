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

/// The key table of videos, audio and the empty window.
fn map_key(key: Key, m: Mods, focus_active: bool) -> Option<Command> {
    super::map_key(key, m, focus_active, KeyScope::Timed)
}

/// The key table of pictures.
fn map_image_key(key: Key, m: Mods, focus_active: bool) -> Option<Command> {
    super::map_key(key, m, focus_active, KeyScope::Image)
}

/// The key table of 3D models.
fn map_model_key(key: Key, m: Mods, focus_active: bool) -> Option<Command> {
    super::map_key(key, m, focus_active, KeyScope::Model)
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
        Some(Command::ShowStatistics)
    );
}

#[test]
fn i_opens_the_picture_information_only_in_the_picture_scope() {
    assert_eq!(
        map_image_key(c('i'), NONE, false),
        Some(Command::ShowImageInfo)
    );
    // The other scopes keep I for picture-in-picture; Ctrl+I stays the statistics in both.
    assert_eq!(map_key(c('i'), NONE, false), Some(Command::TogglePip));
    for map in [map_key, map_image_key] {
        assert_eq!(map(c('i'), CTRL, false), Some(Command::ShowStatistics));
    }
}

#[test]
fn l_plays_the_motion_of_a_picture_and_keeps_its_other_meanings() {
    assert_eq!(
        map_image_key(c('l'), NONE, false),
        Some(Command::ToggleMotion)
    );
    // Shift does not change it: Plain rows ignore Shift.
    assert_eq!(
        map_image_key(c('l'), SHIFT, false),
        Some(Command::ToggleMotion)
    );
    assert_eq!(map_key(c('l'), NONE, false), Some(Command::SeekSecs(10.0)));
    assert_eq!(
        map_image_key(c('l'), CTRL, false),
        Some(Command::OpenAddress)
    );
    // It needs a file, and a picture with a clip.
    assert!(!works_without_media(Command::ToggleMotion));
    assert!(!repeats(Command::ToggleMotion));
}

#[test]
fn the_shortcuts_list_the_motion_of_a_photo_under_images() {
    i18n::set_language(i18n::Lang::En);
    let row = BINDINGS
        .iter()
        .find(|b| b.command == Command::ToggleMotion)
        .expect("a binding");
    assert_eq!(row.topic, Topic::Images);
    assert_eq!(row.scope, KeyScope::Image);
    assert_eq!(i18n::text(row.text), "Play / stop the motion of a photo");
}

#[test]
fn the_shortcuts_list_the_picture_information_under_images() {
    i18n::set_language(i18n::Lang::En);
    let row = BINDINGS
        .iter()
        .find(|b| b.command == Command::ShowImageInfo && b.scope == KeyScope::Image)
        .expect("a binding");
    assert_eq!(row.topic, Topic::Images);
    assert_eq!(i18n::text(row.text), "Image information");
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
        let map = match b.scope {
            KeyScope::Image => map_image_key,
            KeyScope::Model => map_model_key,
            _ => map_key,
        };
        assert_eq!(
            map(b.key, mods_of(b.modifier), b.when == When::Focused),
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
                !(same_keys && a.when.overlaps(b.when) && a.scope.overlaps(b.scope)),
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
    i18n::set_language(i18n::Lang::En);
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

#[test]
fn empty_state_keeps_plain_up_and_down() {
    use gtk::gdk;
    let none = gdk::ModifierType::empty();
    assert!(commands::empty_state_owns_arrows(gdk::Key::Up, none));
    assert!(commands::empty_state_owns_arrows(gdk::Key::KP_Down, none));
    assert!(!commands::empty_state_owns_arrows(
        gdk::Key::Up,
        gdk::ModifierType::CONTROL_MASK
    ));
    assert!(!commands::empty_state_owns_arrows(gdk::Key::Left, none));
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
fn the_wheel_is_the_volume_on_flat_video() {
    for ctrl in [false, true] {
        for over in [false, true] {
            assert_eq!(
                wheel_target(false, false, false, ctrl, over),
                WheelTarget::Volume
            );
        }
    }
}

#[test]
fn youtube_keys_map_without_conflicts() {
    assert_eq!(map_key(c('c'), NONE, false), Some(Command::ToggleSubtitles));
    assert_eq!(map_key(c('s'), NONE, false), Some(Command::CycleSubtitles));
    assert_eq!(map_key(c(','), NONE, false), Some(Command::FrameStep(-1)));
    assert_eq!(map_key(c('.'), NONE, false), Some(Command::FrameStep(1)));
    // `<` and `>` need Shift on most layouts: the character is what counts.
    assert_eq!(map_key(c('<'), SHIFT, false), Some(Command::SpeedStep(-1)));
    assert_eq!(map_key(c('>'), SHIFT, false), Some(Command::SpeedStep(1)));
    assert_eq!(map_key(c('['), NONE, false), Some(Command::SpeedStep(-1)));
    for d in 0u8..=9 {
        let ch = (b'0' + d) as char;
        assert_eq!(map_key(c(ch), NONE, false), Some(Command::SeekPercent(d)));
        // On layouts where the digits need Shift the character still counts.
        assert_eq!(map_key(c(ch), SHIFT, false), Some(Command::SeekPercent(d)));
    }
    // What was already there keeps its meaning.
    assert_eq!(map_key(c(','), CTRL, false), Some(Command::OpenSettings));
    assert_eq!(map_key(c('s'), CTRL, false), Some(Command::Screenshot));
}

#[test]
fn shift_x_marks_the_intro_and_plain_x_still_skips() {
    assert_eq!(map_key(c('x'), SHIFT, false), Some(Command::MarkIntro));
    assert_eq!(map_key(c('x'), NONE, false), Some(Command::SkipIntro));
    assert!(BINDINGS.iter().any(|b| b.command == Command::MarkIntro));
}

#[test]
fn the_youtube_keys_are_in_the_shortcuts_panel_and_repeat_where_it_makes_sense() {
    let find = |command| BINDINGS.iter().find(|b| b.command == command).unwrap();
    assert_eq!(caps(find(Command::ToggleSubtitles), false), ["C"]);
    assert_eq!(caps(find(Command::FrameStep(1)), false), ["."]);
    assert!(
        BINDINGS
            .iter()
            .filter(|b| matches!(b.command, Command::SeekPercent(_)))
            .count()
            >= 10
    );
    assert!(repeats(Command::FrameStep(1)));
    assert!(!repeats(Command::SeekPercent(5)));
    assert!(!repeats(Command::ToggleSubtitles));
}

#[test]
fn ctrl_l_asks_for_an_address_and_ctrl_v_opens_the_copied_one_even_with_nothing_open() {
    assert_eq!(map_key(c('l'), CTRL, false), Some(Command::OpenAddress));
    assert_eq!(map_key(c('v'), CTRL, false), Some(Command::PasteAddress));
    // Plain L still seeks: only the Ctrl chords are ours.
    assert_eq!(map_key(c('l'), NONE, false), Some(Command::SeekSecs(10.0)));
    assert!(works_without_media(Command::OpenAddress));
    assert!(works_without_media(Command::PasteAddress));
    // The statistics are of the open file.
    assert!(!works_without_media(Command::ShowStatistics));
}

#[test]
fn the_wheel_zooms_a_flat_picture_with_or_without_ctrl_even_over_the_volume() {
    for ctrl in [false, true] {
        for over in [false, true] {
            assert_eq!(
                wheel_target(false, false, true, ctrl, over),
                WheelTarget::ImageZoom
            );
        }
    }
    // A 360 view comes first.
    assert_eq!(
        wheel_target(false, true, true, false, false),
        WheelTarget::Zoom
    );
}

#[test]
fn picture_keys_map_in_the_picture_scope() {
    assert_eq!(
        map_image_key(Key::Left, NONE, false),
        Some(Command::PreviousFile)
    );
    assert_eq!(
        map_image_key(Key::Right, NONE, false),
        Some(Command::NextFile)
    );
    assert_eq!(
        map_image_key(Key::Space, NONE, false),
        Some(Command::ToggleSlideshow)
    );
    // With the focus ring on a control, Space presses it.
    assert_eq!(
        map_image_key(Key::Space, NONE, true),
        Some(Command::ActivateFocused)
    );
    assert_eq!(
        map_image_key(c('z'), NONE, false),
        Some(Command::ImageToggleActualSize)
    );
    for ch in ['+', '='] {
        assert_eq!(
            map_image_key(c(ch), NONE, false),
            Some(Command::ImageZoom(1))
        );
        assert_eq!(
            map_image_key(c(ch), CTRL, false),
            Some(Command::ImageZoom(1))
        );
    }
    for ch in ['-', '_'] {
        assert_eq!(
            map_image_key(c(ch), NONE, false),
            Some(Command::ImageZoom(-1))
        );
        assert_eq!(
            map_image_key(c(ch), CTRL, false),
            Some(Command::ImageZoom(-1))
        );
    }
    assert_eq!(
        map_image_key(c('0'), CTRL, false),
        Some(Command::ImageResetView)
    );
    assert_eq!(
        map_image_key(c('r'), NONE, false),
        Some(Command::RotateStep(1))
    );
    assert_eq!(
        map_image_key(c('r'), SHIFT, false),
        Some(Command::RotateStep(-1))
    );
    // The keys of every scope stay.
    assert_eq!(
        map_image_key(c('k'), NONE, false),
        Some(Command::TogglePause)
    );
    assert_eq!(
        map_image_key(c(','), NONE, false),
        Some(Command::FrameStep(-1))
    );
    assert_eq!(
        map_image_key(c('.'), NONE, false),
        Some(Command::FrameStep(1))
    );
    assert_eq!(
        map_image_key(Key::Left, SHIFT, false),
        Some(Command::FrameOrMinute(-1))
    );
    assert_eq!(
        map_image_key(c('f'), NONE, false),
        Some(Command::ToggleFullscreen)
    );
}

#[test]
fn keys_that_mean_nothing_for_a_picture_map_to_nothing() {
    for key in [
        c('j'),
        c('m'),
        c('a'),
        c('c'),
        c('s'),
        c('b'),
        c('x'),
        c('t'),
        c('['),
        c('1'),
        Key::Up,
        Key::Down,
        Key::PageUp,
        Key::Backspace,
    ] {
        assert_eq!(map_image_key(key, NONE, false), None, "{key:?}");
    }
}

#[test]
fn video_keys_keep_their_meaning_outside_the_picture_scope() {
    assert_eq!(map_key(Key::Right, NONE, false), Some(Command::SeekStep(1)));
    assert_eq!(map_key(c('r'), NONE, false), Some(Command::ResetView));
    assert_eq!(
        map_key(c('z'), NONE, false),
        Some(Command::ToggleFillScreen)
    );
    assert_eq!(map_key(c('+'), CTRL, false), Some(Command::ZoomView(1)));
    // The picture keys do nothing there.
    assert_eq!(map_key(c('+'), NONE, false), None);
    assert_eq!(map_key(c('0'), CTRL, false), None);
    assert_eq!(map_key(c('r'), SHIFT, false), Some(Command::ResetView));
}

#[test]
fn the_scope_follows_the_open_file() {
    use lanterna_core::{MediaKind, MediaProfile};
    let image = MediaProfile::for_kind(MediaKind::Image);
    let video = MediaProfile::for_kind(MediaKind::Video);
    assert_eq!(KeyScope::for_state(true, image), KeyScope::Image);
    let model = MediaProfile::for_kind(MediaKind::Model);
    assert_eq!(KeyScope::for_state(true, model), KeyScope::Model);
    assert_eq!(KeyScope::for_state(true, video), KeyScope::Timed);
    assert_eq!(KeyScope::for_state(false, image), KeyScope::Timed);
}

#[test]
fn a_picture_shown_as_a_sphere_keeps_its_keys_and_turns_the_view() {
    // The look keys work in the scope of a picture as in that of a video.
    for scope in [KeyScope::Timed, KeyScope::Image] {
        assert_eq!(
            super::map_key(Key::Left, CTRL, false, scope),
            Some(Command::LookStep { yaw: -1, pitch: 0 })
        );
        assert_eq!(
            super::map_key(Key::Up, CTRL, false, scope),
            Some(Command::LookStep { yaw: 0, pitch: 1 })
        );
    }
    // Ctrl +/- are the zoom of the scope; a picture's one zooms the view when it is a sphere.
    assert_eq!(
        map_image_key(c('+'), CTRL, false),
        Some(Command::ImageZoom(1))
    );
    assert_eq!(
        view_instead(Command::ImageZoom(-1)),
        Some(ViewInstead::Zoom(-1))
    );
    // Fit, Actual size and the turns go back to the first view.
    assert_eq!(
        map_image_key(c('z'), NONE, false),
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
    // The keys that are not about the view stay what they are, and so does every video key.
    for cmd in [
        Command::PreviousFile,
        Command::NextFile,
        Command::ToggleSlideshow,
        Command::ShowImageInfo,
        Command::ResetView,
        Command::ZoomView(1),
    ] {
        assert_eq!(view_instead(cmd), None, "{cmd:?}");
    }
    assert_eq!(
        map_image_key(c('i'), NONE, false),
        Some(Command::ShowImageInfo)
    );
}

#[test]
fn tooltips_name_the_key_of_the_scope() {
    i18n::set_language(i18n::Lang::En);
    assert_eq!(
        tooltip_key(Command::PreviousFile, KeyScope::Image).as_deref(),
        Some("\u{2190}")
    );
    assert_eq!(
        tooltip_key(Command::ToggleSlideshow, KeyScope::Image).as_deref(),
        Some("Space")
    );
    assert_eq!(
        tooltip_key(Command::ImageToggleActualSize, KeyScope::Image).as_deref(),
        Some("z")
    );
    assert_eq!(
        tooltip_key(Command::RotateStep(1), KeyScope::Image).as_deref(),
        Some("r")
    );
    assert_eq!(
        tooltip_key(Command::ShowImageInfo, KeyScope::Image).as_deref(),
        Some("i")
    );
    assert_eq!(
        tooltip_key(Command::ToggleMotion, KeyScope::Image).as_deref(),
        Some("l")
    );
    // A picture-only command has no key in the video scope.
    assert_eq!(tooltip_key(Command::ToggleSlideshow, KeyScope::Timed), None);
    assert_eq!(tooltip_key(Command::ToggleMotion, KeyScope::Timed), None);
}

#[test]
fn model_keys_map_in_the_model_scope() {
    assert_eq!(
        map_model_key(Key::Left, NONE, false),
        Some(Command::PreviousFile)
    );
    assert_eq!(
        map_model_key(Key::Right, NONE, false),
        Some(Command::NextFile)
    );
    assert_eq!(
        map_model_key(Key::Space, NONE, false),
        Some(Command::ModelToggleAutoRotate)
    );
    // With the focus ring on a control, Space presses it.
    assert_eq!(
        map_model_key(Key::Space, NONE, true),
        Some(Command::ActivateFocused)
    );
    assert_eq!(
        map_model_key(c('w'), NONE, false),
        Some(Command::ModelToggleWireframe)
    );
    assert_eq!(
        map_model_key(c('i'), NONE, false),
        Some(Command::ShowImageInfo)
    );
    for ch in ['+', '='] {
        for m in [NONE, CTRL] {
            assert_eq!(map_model_key(c(ch), m, false), Some(Command::ModelZoom(1)));
        }
    }
    for ch in ['-', '_'] {
        for m in [NONE, CTRL] {
            assert_eq!(map_model_key(c(ch), m, false), Some(Command::ModelZoom(-1)));
        }
    }
    assert_eq!(
        map_model_key(c('0'), CTRL, false),
        Some(Command::ModelResetView)
    );
    // The keys of every scope stay: full screen and turning the model with Ctrl and the arrows.
    assert_eq!(
        map_model_key(c('f'), NONE, false),
        Some(Command::ToggleFullscreen)
    );
    assert_eq!(
        map_model_key(Key::Left, CTRL, false),
        Some(Command::LookStep { yaw: -1, pitch: 0 })
    );
    assert_eq!(
        map_model_key(Key::Up, CTRL, false),
        Some(Command::LookStep { yaw: 0, pitch: 1 })
    );
}

#[test]
fn keys_that_mean_nothing_for_a_model_map_to_nothing() {
    for key in [
        c('j'),
        c('m'),
        c('a'),
        c('c'),
        c('s'),
        c('b'),
        c('x'),
        c('t'),
        c('l'),
        c('r'),
        c('z'),
        c('['),
        c('1'),
        Key::Up,
        Key::Down,
        Key::PageUp,
        Key::Backspace,
    ] {
        assert_eq!(map_model_key(key, NONE, false), None, "{key:?}");
    }
}

#[test]
fn the_model_keys_do_nothing_in_the_other_scopes() {
    assert_eq!(map_key(c('w'), NONE, false), None);
    assert_eq!(map_image_key(c('w'), NONE, false), None);
    assert_eq!(map_key(c('0'), CTRL, false), None);
    assert_eq!(
        map_image_key(c('+'), NONE, false),
        Some(Command::ImageZoom(1))
    );
    assert_eq!(map_key(Key::Space, NONE, false), Some(Command::TogglePause));
}

#[test]
fn i_opens_the_information_in_the_model_scope_under_its_own_topic() {
    i18n::set_language(i18n::Lang::En);
    assert_eq!(
        map_model_key(c('i'), NONE, false),
        Some(Command::ShowImageInfo)
    );
    let row = BINDINGS
        .iter()
        .find(|b| b.command == Command::ShowImageInfo && b.scope == KeyScope::Model)
        .expect("a binding");
    assert_eq!(row.topic, Topic::Model);
    assert_eq!(i18n::text(row.text), "Information");
    assert_eq!(
        tooltip_key(Command::ShowImageInfo, KeyScope::Model).as_deref(),
        Some("i")
    );
    // The video scope keeps I for picture-in-picture.
    assert_eq!(map_key(c('i'), NONE, false), Some(Command::TogglePip));
}

#[test]
fn the_model_keys_are_listed_under_their_own_topic() {
    for b in BINDINGS.iter().filter(|b| b.scope == KeyScope::Model) {
        assert_eq!(b.topic, Topic::Model, "{b:?}");
    }
    assert!(
        BINDINGS
            .iter()
            .any(|b| b.topic == Topic::Model && b.command == Command::ModelResetView)
    );
}

#[test]
fn the_tooltips_of_the_model_buttons_name_the_key_of_the_scope() {
    i18n::set_language(i18n::Lang::En);
    let key = |cmd| tooltip_key(cmd, KeyScope::Model);
    assert_eq!(key(Command::PreviousFile).as_deref(), Some("\u{2190}"));
    assert_eq!(
        key(Command::ModelToggleAutoRotate).as_deref(),
        Some("Space")
    );
    assert_eq!(key(Command::ModelToggleWireframe).as_deref(), Some("w"));
    assert_eq!(key(Command::ModelResetView).as_deref(), Some("Ctrl+0"));
    // A model command has no key in the other scopes.
    assert_eq!(
        tooltip_key(Command::ModelToggleWireframe, KeyScope::Timed),
        None
    );
}

#[test]
fn the_wheel_zooms_a_model_even_over_the_volume_controls() {
    for ctrl in [false, true] {
        for over in [false, true] {
            assert_eq!(
                wheel_target(true, false, false, ctrl, over),
                WheelTarget::Model
            );
        }
    }
    // The model comes before a 360 view or a picture, which a model never is.
    assert_eq!(
        wheel_target(true, true, true, false, false),
        WheelTarget::Model
    );
    assert_eq!(
        wheel_target(false, true, true, false, false),
        WheelTarget::Zoom
    );
}

#[test]
fn only_the_model_zoom_repeats_of_the_model_commands() {
    assert!(repeats(Command::ModelZoom(1)));
    assert!(!repeats(Command::ModelToggleAutoRotate));
    assert!(!repeats(Command::ModelToggleWireframe));
    assert!(!repeats(Command::ModelResetView));
}
