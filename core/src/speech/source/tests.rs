use super::*;

fn stream(codec: SubCodec, external_path: Option<&str>, ff_index: Option<i64>) -> SubtitleStream {
    SubtitleStream {
        id: 1,
        ff_index,
        codec,
        external: external_path.is_some(),
        external_path: external_path.map(PathBuf::from),
        default: false,
    }
}

#[test]
fn the_source_follows_the_kind_of_track() {
    assert_eq!(
        track_source(&stream(SubCodec::Srt, Some("a.srt"), None)),
        Ok(TrackSource::Srt("a.srt".into()))
    );
    assert_eq!(
        track_source(&stream(SubCodec::Ass, Some("a.ass"), None)),
        Ok(TrackSource::Convert("a.ass".into()))
    );
    assert_eq!(
        track_source(&stream(SubCodec::WebVtt, None, Some(3))),
        Ok(TrackSource::Embedded { ff_index: 3 })
    );
    assert!(track_source(&stream(SubCodec::Pgs, None, Some(3))).is_err());
    assert!(track_source(&stream(SubCodec::Srt, None, None)).is_err());
}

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

fn track(id: i64, kind: TrackKind, external: bool) -> Track {
    Track {
        id,
        kind,
        title: None,
        lang: None,
        codec: None,
        default: false,
        forced: false,
        external,
        albumart: false,
        image: false,
    }
}

#[test]
fn a_quick_second_switch_follows_the_stream_the_run_moved_to() {
    // Italian (0) shown, the run moved to 1 and has shown nothing yet: leaving 1 follows.
    let (stream, language) = generated_source(Some(1), Some(0), Some("it"));
    assert_eq!((stream, language.as_deref()), (Some(1), None));
    assert!(follows_audio(
        true,
        stream,
        language.as_deref(),
        1,
        Some("deu")
    ));
    // Once the run's own text shows, the entry shown is the source again.
    let (stream, language) = generated_source(Some(1), Some(1), Some("en"));
    assert_eq!((stream, language.as_deref()), (Some(1), Some("en")));
    assert_eq!(
        generated_source(None, Some(0), Some("it")),
        (Some(0), Some("it".to_string()))
    );
}

#[test]
fn a_cached_entry_shows_while_nothing_else_shows_that_audio() {
    assert!(shows_cached(None, Some(0), 1), "nothing generates");
    assert!(
        shows_cached(Some(1), Some(0), 1),
        "the run moved to this audio and has shown nothing yet"
    );
    assert!(
        !shows_cached(Some(1), Some(1), 1),
        "the run shows its own text"
    );
    assert!(!shows_cached(Some(2), Some(0), 1), "a run on another audio");
}

#[test]
fn generated_subtitles_of_the_audio_left_follow_the_new_audio() {
    // Italian audio with its own generated subtitles shown: they move to the new audio.
    assert!(follows_audio(true, Some(0), Some("it"), 0, Some("ita")));
    assert!(
        follows_audio(true, Some(0), None, 0, None),
        "the same stream needs no language"
    );
    // Another stream in the same language (a commentary in Italian, say).
    assert!(follows_audio(true, Some(2), Some("it"), 0, Some("ita")));
    // Italian audio with English generated subtitles: switching to German keeps them English.
    assert!(!follows_audio(true, Some(1), Some("en"), 0, Some("ita")));
    assert!(
        !follows_audio(true, Some(1), None, 0, Some("ita")),
        "an unknown language does not follow"
    );
    // Other subtitles shown (a translation, a track of the file, none): the generation goes on.
    assert!(!follows_audio(false, Some(0), Some("it"), 0, Some("ita")));
    assert!(!follows_audio(true, None, None, 0, None));
}

#[test]
fn the_audio_index_counts_the_files_own_audio_streams() {
    let tracks = vec![
        track(1, TrackKind::Video, false),
        track(1, TrackKind::Audio, false),
        track(2, TrackKind::Audio, false),
        track(3, TrackKind::Audio, true),
        track(1, TrackKind::Subtitle, false),
    ];
    assert_eq!(audio_stream_index(&tracks, Some(1)), Some(0));
    assert_eq!(audio_stream_index(&tracks, Some(2)), Some(1));
    assert_eq!(
        audio_stream_index(&tracks, Some(3)),
        None,
        "an external audio file is not in the media file"
    );
    assert_eq!(audio_stream_index(&tracks, Some(9)), None);
    assert_eq!(audio_stream_index(&tracks, None), None);
    // mpv ids need not start at 1 or be contiguous.
    let odd = vec![
        track(5, TrackKind::Audio, false),
        track(9, TrackKind::Audio, false),
    ];
    assert_eq!(audio_stream_index(&odd, Some(9)), Some(1));
    assert!(
        has_audio(&tracks)
            && !has_audio(&[
                track(3, TrackKind::Audio, true),
                track(1, TrackKind::Video, false)
            ])
    );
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

fn sub(codec: &str, lang: Option<&str>) -> Track {
    Track {
        id: 1,
        kind: TrackKind::Subtitle,
        title: None,
        lang: lang.map(Into::into),
        codec: Some(codec.into()),
        default: false,
        forced: false,
        external: false,
        albumart: false,
        image: false,
    }
}

#[test]
fn translating_is_offered_for_text_in_another_language() {
    assert_eq!(
        translate_avail(None, None, "it"),
        TranslateAvail::NoSubtitle
    );
    assert_eq!(
        translate_avail(
            Some(&sub("hdmv_pgs_subtitle", Some("eng"))),
            Some("eng"),
            "it"
        ),
        TranslateAvail::Pictures
    );
    assert_eq!(
        translate_avail(Some(&sub("subrip", Some("ita"))), Some("ita"), "it"),
        TranslateAvail::SameLanguage
    );
    assert_eq!(
        translate_avail(Some(&sub("subrip", Some("eng"))), Some("eng"), "it"),
        TranslateAvail::Ready
    );
    assert_eq!(
        translate_avail(Some(&sub("ass", None)), None, "it"),
        TranslateAvail::Ready,
        "an unknown language is tried"
    );
    assert!(
        is_image_codec(Some("dvd_subtitle"))
            && !is_image_codec(Some("ass"))
            && !is_image_codec(None)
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
