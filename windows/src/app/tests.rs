use super::*;

#[test]
fn end_session_flags_decide_the_action() {
    assert_eq!(end_session_action(0), EndSessionAction::Save);
    assert_eq!(end_session_action(0x8000_0000), EndSessionAction::Save);
    assert_eq!(end_session_action(ENDSESSION_CLOSEAPP), EndSessionAction::SaveAndClose);
    assert_eq!(end_session_action(ENDSESSION_CLOSEAPP | 0x8000_0000), EndSessionAction::SaveAndClose);
}

#[test]
fn insta360_notices_are_warnings_and_the_missing_twin_comes_first() {
    let mut info = MediaInfo {
        path: String::new(), duration: 0.0, title: None, kind: MediaKind::Video, artist: None, album: None,
        video_width: 0, video_height: 0, video_rotation: 0, tracks: Vec::new(), chapters: Vec::new(),
        resume_position: None, projection: Projection::flat(), insta360_missing_twin: false,
        insta360_missing_lens: false, insta360_preview: false, loaded_at: Instant::now(),
    };
    assert!(insta360_notice(&info).is_none());
    info.insta360_missing_lens = true;
    let lens = insta360_notice(&info).unwrap();
    assert_eq!(lens.severity(), lanterna_kit::notice::Severity::Warning);
    assert_eq!(lens.text(), strings::text(Key::OsdInsta360MissingLens));
    info.insta360_preview = true;
    assert_eq!(insta360_notice(&info).unwrap().text(), strings::text(Key::OsdInsta360Preview));
}

#[test]
fn file_names_are_sanitised() {
    assert_eq!(sanitize_file_name("a:b/c*d?"), "a_b_c_d_");
    assert_eq!(sanitize_file_name("  film.  "), "film");
    assert_eq!(sanitize_file_name(&"x".repeat(100)).len(), 60);
    assert_eq!(sanitize_file_name(""), "");
}

#[test]
fn device_loss_codes_are_recognised() {
    assert!(is_device_lost(windows::core::HRESULT(0x887A0005u32 as i32)));
    assert!(is_device_lost(windows::core::HRESULT(0x8899000Cu32 as i32)));
    assert!(!is_device_lost(windows::core::HRESULT(0x80004005u32 as i32)));
}
