use super::*;

#[test]
fn the_left_button_orbits_and_shift_or_the_middle_button_pans() {
    assert_eq!(gesture_for(Button::Left, false), Gesture::Orbit);
    assert_eq!(gesture_for(Button::Left, true), Gesture::Pan);
    assert_eq!(gesture_for(Button::Middle, false), Gesture::Pan);
    assert_eq!(gesture_for(Button::Middle, true), Gesture::Pan);
}

#[test]
fn a_wheel_notch_is_one_step_and_a_fine_wheel_gives_fractions() {
    assert_eq!(wheel_steps(120), 1.0);
    assert_eq!(wheel_steps(-240), -2.0);
    assert!((wheel_steps(30) - 0.25).abs() < 1e-12);
}

#[test]
fn a_pinch_zooms_by_the_ratio_of_the_distances() {
    assert_eq!(pinch_factor(100, 150), Some(1.5));
    assert_eq!(pinch_factor(200, 100), Some(0.5));
    assert_eq!(pinch_factor(0, 100), None);
    assert_eq!(pinch_factor(100, 0), None);
}

#[test]
fn what_means_nothing_for_a_model_is_inert() {
    for cmd in [
        Command::TogglePause,
        Command::FrameStep(1),
        Command::FrameOrMinute(1),
        Command::Screenshot,
        Command::ShowStatistics,
        Command::CycleRepeat,
        Command::SeekStep(1),
        Command::ToggleSubtitles,
    ] {
        assert!(is_inert(cmd), "{cmd:?}");
    }
    for cmd in [
        Command::ModelZoom(1),
        Command::ModelResetView,
        Command::ToggleTurntable,
        Command::ToggleWireframe,
        Command::LookStep { yaw: 1, pitch: 0 },
        Command::NextFile,
        Command::PreviousFile,
        Command::ToggleFullscreen,
        Command::ShowPlaylist,
    ] {
        assert!(!is_inert(cmd), "{cmd:?}");
    }
}
