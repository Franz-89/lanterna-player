use super::*;

fn stream(codec: SubCodec, external_path: Option<&str>, ff_index: Option<i64>) -> SubtitleStream {
    SubtitleStream { id: 1, ff_index, codec, external: external_path.is_some(), external_path: external_path.map(PathBuf::from), default: false }
}

#[test]
fn the_source_follows_the_kind_of_track() {
    assert_eq!(track_source(&stream(SubCodec::Srt, Some("a.srt"), None)), Ok(TrackSource::Srt("a.srt".into())));
    assert_eq!(track_source(&stream(SubCodec::Ass, Some("a.ass"), None)), Ok(TrackSource::Convert("a.ass".into())));
    assert_eq!(track_source(&stream(SubCodec::WebVtt, None, Some(3))), Ok(TrackSource::Embedded { ff_index: 3 }));
    assert!(track_source(&stream(SubCodec::Pgs, None, Some(3))).is_err());
    assert!(track_source(&stream(SubCodec::Srt, None, None)).is_err());
}

#[test]
fn an_external_srt_is_read_with_its_encoding_fixed() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.srt");
    std::fs::write(&file, b"\xEF\xBB\xBF1\n00:00:01,000 --> 00:00:02,500\nCiao\n\n").unwrap();
    let cues = load_cues(Path::new("no-ffmpeg"), Path::new("x.mkv"), &TrackSource::Srt(file.clone()), Duration::from_secs(1)).unwrap();
    assert_eq!((cues.len(), cues[0].text.as_str(), cues[0].end), (1, "Ciao", 2.5));
    std::fs::write(&file, b"  \n").unwrap();
    assert!(load_cues(Path::new("no-ffmpeg"), Path::new("x.mkv"), &TrackSource::Srt(file), Duration::from_secs(1)).is_err());
    let missing = load_cues(Path::new("Z:/no/ffmpeg.exe"), Path::new("x.mkv"), &TrackSource::Embedded { ff_index: 2 }, Duration::from_secs(1));
    assert!(missing.unwrap_err().contains("cannot run"));
}
