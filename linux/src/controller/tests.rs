use std::time::Instant;

use super::*;

fn info(path: &str, preview: bool) -> MediaInfo {
    MediaInfo {
        path: path.into(),
        duration: 3.0,
        title: None,
        kind: lanterna_core::MediaKind::Video,
        artist: None,
        album: None,
        video_width: 1920,
        video_height: 960,
        video_rotation: 0,
        tracks: Vec::new(),
        chapters: Vec::new(),
        resume_position: None,
        projection: Projection::flat(),
        insta360_missing_twin: false,
        insta360_missing_lens: false,
        insta360_preview: preview,
        loaded_at: Instant::now(),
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
