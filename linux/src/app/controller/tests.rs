use super::commands::preview_to_ask_about;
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
    bridge.push(Raw::Loaded(Box::new(info("/clips/next.mp4", false))));
    bridge.push(Raw::State(at(1.0)));
    controller.drain();
    assert_eq!(controller.state().speed, 1.0);
}

#[test]
fn every_request_for_a_file_voids_the_answers_still_on_their_way() {
    let controller = Controller::new(
        Bridge::new(),
        |_| None,
        Settings::default(),
        std::env::temp_dir(),
        false,
        false,
    );
    let asked = controller.bump_open_serial();
    assert_eq!(controller.open_serial(), asked);
    // An open (a drop, a recent row, the picker, another paste) moves the count.
    controller.open(PathBuf::from("/clips/a.mp4"));
    assert_ne!(controller.open_serial(), asked);
    let again = controller.bump_open_serial();
    assert_ne!(again, asked);
}

fn split_recording(dir: &Path) -> (PathBuf, PathBuf) {
    let preview = dir.join("LRV_20220625_140410_11_008.lrv");
    let original = dir.join("VID_20220625_140410_00_008.insv");
    std::fs::write(&preview, []).unwrap();
    std::fs::write(&original, []).unwrap();
    std::fs::write(dir.join("VID_20220625_140410_10_008.insv"), []).unwrap();
    (preview, original)
}

#[test]
fn a_preview_with_its_original_beside_it_is_asked_about() {
    let dir = tempfile::tempdir().unwrap();
    let (preview, original) = split_recording(dir.path());
    assert_eq!(
        preview_to_ask_about(std::slice::from_ref(&preview)),
        Some((0, original.clone()))
    );
    // A list is asked about the file it starts with, the first media file.
    let other = dir.path().join("clip.mp4");
    std::fs::write(&other, []).unwrap();
    assert_eq!(
        preview_to_ask_about(&[PathBuf::from("/x/notes.txt"), preview.clone()]),
        Some((1, original))
    );
    // Only the entry that plays first is eligible.
    assert_eq!(preview_to_ask_about(&[other, preview]), None);
}

#[test]
fn nothing_is_asked_without_a_complete_original_or_for_other_files() {
    let dir = tempfile::tempdir().unwrap();
    let (preview, original) = split_recording(dir.path());
    assert_eq!(preview_to_ask_about(std::slice::from_ref(&original)), None);
    std::fs::remove_file(dir.path().join("VID_20220625_140410_10_008.insv")).unwrap();
    assert_eq!(preview_to_ask_about(std::slice::from_ref(&preview)), None);
    std::fs::remove_file(&original).unwrap();
    assert_eq!(preview_to_ask_about(&[preview]), None);
    assert_eq!(preview_to_ask_about(&[]), None);
}
