use super::*;

#[test]
fn an_external_srt_is_read_with_its_encoding_fixed() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.srt");
    std::fs::write(
        &file,
        b"\xEF\xBB\xBF1\n00:00:01,000 --> 00:00:02,500\nCiao\n\n",
    )
    .unwrap();
    let cues = load_cues(
        Path::new("no-ffmpeg"),
        Path::new("x.mkv"),
        &TrackSource::Srt(file.clone()),
        Duration::from_secs(1),
    )
    .unwrap();
    assert_eq!(
        (cues.len(), cues[0].text.as_str(), cues[0].end),
        (1, "Ciao", 2.5)
    );
    std::fs::write(&file, b"  \n").unwrap();
    assert!(
        load_cues(
            Path::new("no-ffmpeg"),
            Path::new("x.mkv"),
            &TrackSource::Srt(file),
            Duration::from_secs(1)
        )
        .is_err()
    );
    let missing = load_cues(
        Path::new("Z:/no/ffmpeg.exe"),
        Path::new("x.mkv"),
        &TrackSource::Embedded { ff_index: 2 },
        Duration::from_secs(1),
    );
    assert!(missing.unwrap_err().contains("cannot run"));
}

#[test]
fn the_cache_tag_tells_a_forced_language_from_detection() {
    assert_eq!(spoken_tag(None), "auto");
    assert_eq!(spoken_tag(Some("")), "auto");
    assert_eq!(spoken_tag(Some("IT")), "src-it");
}

#[test]
fn the_target_is_the_preferred_subtitle_language_or_the_interface_language() {
    let langs = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(translation_target(&langs(&["it", "en"]), "en"), "it");
    assert_eq!(translation_target(&langs(&[]), "de"), "de");
    assert_eq!(
        translation_target(&langs(&["", "xx"]), "fr"),
        "fr",
        "an unknown language falls back"
    );
}

#[test]
fn an_absolute_path_is_local_and_a_stream_is_not() {
    assert!(!is_local_file("https://example.com/a.mkv"));
    assert!(!is_local_file("rtsp://host/stream"));
    assert!(!is_local_file("file:///home/a.mkv"));
    assert!(!is_local_file("a.mkv") && !is_local_file("") && !is_local_file("dvd://1"));
    assert!(is_local_file("/home/me/Films/a.mkv") && is_local_file("/mnt/nas/a b.mkv"));
}

#[cfg(windows)]
#[test]
fn the_tag_of_a_subtitle_file_ignores_the_case_and_the_separators_of_its_path() {
    assert_eq!(
        external_file_tag(Path::new("C:/a.srt")),
        external_file_tag(Path::new("c:\\A.srt"))
    );
}
