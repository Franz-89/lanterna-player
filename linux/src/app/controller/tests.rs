use super::*;
use crate::platform::test_support::media_info;

fn info(path: &str, preview: bool) -> MediaInfo {
    MediaInfo {
        insta360_preview: preview,
        ..media_info(path)
    }
}

#[test]
fn only_the_preview_of_the_open_file_keeps_the_session() {
    let original = info("/clips/VID_1_00_001.insv", false);
    let preview = info("/clips/VID_1_00_001.insv", true);
    assert!(is_preview_switch(Some(&original), &preview));
    // Another file, nothing open, or the original itself: a new file.
    assert!(!is_preview_switch(
        Some(&info("/clips/other.mp4", false)),
        &preview
    ));
    assert!(!is_preview_switch(None, &preview));
    assert!(!is_preview_switch(Some(&original), &original));
}

#[test]
fn a_speed_chosen_just_before_a_new_file_does_not_hide_the_speed_that_file_starts_with() {
    let bridge = Bridge::new();
    let controller = Controller::new(
        bridge.clone(),
        Some,
        Settings::default(),
        std::env::temp_dir(),
        false,
        false,
    );
    let at = |speed: f64| PlaybackState {
        speed,
        ..PlaybackState::default()
    };
    controller.set_speed(2.0);
    // Within the override window the interface keeps the user's choice over a stale report.
    bridge.push(Raw::State(at(1.0)));
    controller.drain();
    assert_eq!(controller.state().speed, 2.0);
    // A new file loads and starts at 1x: that is what is shown.
    bridge.push(Raw::Loaded(info("/clips/next.mp4", false)));
    bridge.push(Raw::State(at(1.0)));
    controller.drain();
    assert_eq!(controller.state().speed, 1.0);
}
