use super::*;
use lanterna_core::media::formats::MediaKind;

#[test]
fn insta360_notices_are_warnings_and_the_missing_twin_comes_first() {
    let mut info = MediaInfo {
        path: String::new(),
        duration: 0.0,
        title: None,
        kind: MediaKind::Video,
        artist: None,
        album: None,
        video_width: 0,
        video_height: 0,
        video_rotation: 0,
        tracks: Vec::new(),
        chapters: Vec::new(),
        resume_position: None,
        projection: Projection::flat(),
        insta360_missing_twin: false,
        insta360_missing_lens: false,
        insta360_preview: false,
        image: None,
        model: None,
        loaded_at: Instant::now(),
    };
    assert!(insta360_notice(&info).is_none());
    info.insta360_missing_lens = true;
    let lens = insta360_notice(&info).unwrap();
    assert_eq!(
        lens.severity(),
        lanterna_core::controls::notice::Severity::Warning
    );
    assert_eq!(lens.text(), strings::text(Key::OsdInsta360MissingLens));
    info.insta360_preview = true;
    assert_eq!(
        insta360_notice(&info).unwrap().text(),
        strings::text(Key::OsdInsta360Preview)
    );
}
