use super::*;

#[test]
fn a_drive_or_a_share_is_local_and_a_stream_is_not() {
    assert!(!is_local_file("https://example.com/a.mkv"));
    assert!(!is_local_file("rtsp://host/stream"));
    assert!(!is_local_file("file:///C:/a.mkv"));
    assert!(
        !is_local_file("a.mkv")
            && !is_local_file("")
            && !is_local_file("C:")
            && !is_local_file("C:a.mkv")
    );
    assert!(!is_local_file("\\\\server") && !is_local_file("\\\\?\\pipe\\x"));
    assert!(is_local_file("C:\\Films\\a.mkv") && is_local_file("d:/films/a.mkv"));
    assert!(is_local_file("\\\\nas\\share\\a.mkv"));
}

#[test]
fn a_first_open_looks_for_saved_subtitles_before_an_audio_track_is_selected() {
    use lanterna_core::media::tracks::{Track, TrackKind};
    let audio = |external| Track {
        id: 1,
        kind: TrackKind::Audio,
        title: None,
        lang: None,
        codec: None,
        default: false,
        forced: false,
        external,
        albumart: false,
        image: false,
    };
    assert!(cache_lookup_possible(&[audio(false)], true));
    assert!(!cache_lookup_possible(&[audio(true)], true));
    assert!(!cache_lookup_possible(&[audio(false)], false));
    assert!(!cache_lookup_possible(&[], true));
}
