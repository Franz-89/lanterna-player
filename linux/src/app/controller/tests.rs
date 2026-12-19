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
