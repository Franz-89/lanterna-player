use super::super::media::{AudioStream, Hdr, SubtitleStream, VideoCodec, VideoStream};
use super::*;
use std::sync::atomic::AtomicUsize;

fn video_media(container: Container) -> CastMedia {
    CastMedia {
        container,
        duration: Some(60.0),
        video: Some(VideoStream {
            ff_index: Some(0),
            codec: VideoCodec::H264,
            profile: None,
            bit_depth: 8,
            width: 1920,
            height: 1080,
            fps: Some(25.0),
            hdr: Hdr::Sdr,
        }),
        audio: vec![AudioStream {
            id: 1,
            ff_index: Some(1),
            codec: AudioCodec::Aac,
            channels: 2,
            default: true,
        }],
        subtitles: Vec::new(),
    }
}

fn audio_media(codec: AudioCodec) -> CastMedia {
    CastMedia {
        container: Container::Other("x".into()),
        duration: Some(10.0),
        video: None,
        audio: vec![AudioStream {
            id: 1,
            ff_index: Some(0),
            codec,
            channels: 2,
            default: true,
        }],
        subtitles: Vec::new(),
    }
}

fn sub(
    id: i64,
    codec: SubCodec,
    external_path: Option<&str>,
    ff_index: Option<i64>,
) -> SubtitleStream {
    SubtitleStream {
        id,
        ff_index,
        codec,
        external: external_path.is_some(),
        external_path: external_path.map(PathBuf::from),
        default: false,
    }
}

#[test]
fn mime_of_video_containers() {
    let p = Path::new("a.bin");
    for (c, mime) in [
        (Container::Mp4, "video/mp4"),
        (Container::Matroska, "video/x-matroska"),
        (Container::WebM, "video/webm"),
        (Container::Avi, "video/x-msvideo"),
        (Container::MpegTs, "video/mp2t"),
        (Container::Asf, "video/x-ms-wmv"),
        (Container::Mpeg, "video/mpeg"),
    ] {
        assert_eq!(mime_for(&video_media(c.clone()), p), mime, "{c:?}");
    }
    // Unknown container: the extension decides, MP4 is the last resort.
    let other = video_media(Container::Other("x".into()));
    assert_eq!(mime_for(&other, Path::new("clip.M2TS")), "video/mp2t");
    assert_eq!(mime_for(&other, Path::new("clip.vob")), "video/mpeg");
    assert_eq!(mime_for(&other, Path::new("clip")), "video/mp4");
}

#[test]
fn mime_of_audio_files_follows_the_codec_then_the_extension() {
    for (codec, mime) in [
        (AudioCodec::Mp3, "audio/mpeg"),
        (AudioCodec::Flac, "audio/x-flac"),
        (AudioCodec::Aac, "audio/mp4"),
        (AudioCodec::Pcm, "audio/wav"),
        (AudioCodec::Vorbis, "audio/x-ogg"),
        (AudioCodec::Opus, "audio/x-ogg"),
        (AudioCodec::Wma, "audio/x-ms-wma"),
    ] {
        assert_eq!(
            mime_for(&audio_media(codec.clone()), Path::new("t.bin")),
            mime,
            "{codec:?}"
        );
    }
    // The container wins when it is an audio one.
    let mut m = audio_media(AudioCodec::Aac);
    for (c, mime) in [
        (Container::Mp3, "audio/mpeg"),
        (Container::Flac, "audio/x-flac"),
        (Container::Wav, "audio/wav"),
        (Container::Aac, "audio/vnd.dlna.adts"),
        (Container::Mp4, "audio/mp4"),
        (Container::Ogg, "audio/x-ogg"),
        (Container::Asf, "audio/x-ms-wma"),
    ] {
        m.container = c.clone();
        assert_eq!(mime_for(&m, Path::new("t.bin")), mime, "{c:?}");
    }
    let unknown = audio_media(AudioCodec::Other("alac".into()));
    assert_eq!(mime_for(&unknown, Path::new("t.m4a")), "audio/mp4");
    assert_eq!(mime_for(&unknown, Path::new("t.wav")), "audio/wav");
    assert_eq!(
        mime_for(&unknown, Path::new("t.aac")),
        "audio/vnd.dlna.adts"
    );
    assert_eq!(mime_for(&unknown, Path::new("t.xyz")), "audio/mpeg");
}

#[test]
fn subtitle_source_selection() {
    let mut m = video_media(Container::Matroska);
    m.subtitles = vec![
        sub(1, SubCodec::Ass, None, Some(3)),
        sub(2, SubCodec::Srt, Some("C:/m/a.srt"), None),
        sub(3, SubCodec::Ass, Some("C:/m/a.ass"), None),
        sub(4, SubCodec::Srt, None, None),
    ];
    let side = |id| SubAction::Sidecar {
        track_id: id,
        convert_to_srt: true,
    };
    assert_eq!(subtitle_source(&m, &SubAction::None), Ok(None));
    assert_eq!(
        subtitle_source(&m, &SubAction::Embedded { track_id: 1 }),
        Ok(None)
    );
    assert_eq!(
        subtitle_source(&m, &side(1)),
        Ok(Some(SubSource::Embedded { ff_index: 3 }))
    );
    assert_eq!(
        subtitle_source(&m, &side(2)),
        Ok(Some(SubSource::ExternalSrt(PathBuf::from("C:/m/a.srt"))))
    );
    assert_eq!(
        subtitle_source(&m, &side(3)),
        Ok(Some(SubSource::ExternalConvert(PathBuf::from(
            "C:/m/a.ass"
        ))))
    );
    assert!(
        subtitle_source(&m, &side(4)).is_err(),
        "embedded track without ff-index"
    );
    assert!(subtitle_source(&m, &side(9)).is_err(), "unknown track");
    assert!(subtitle_source(&m, &SubAction::BurnIn { track_id: 1 }).is_err());
}

#[test]
fn plan_for_direct_files_maps_to_actions() {
    use super::super::device::DeviceProfile;
    let profile =
        DeviceProfile::from_protocol_info("http-get:*:video/mp4:*,http-get:*:audio/mp4:*");
    let mut m = video_media(Container::Mp4);
    m.subtitles = vec![
        sub(1, SubCodec::Srt, Some("C:/m/a.srt"), None),
        sub(2, SubCodec::Ass, None, Some(2)),
    ];
    let plan = decide(&m, &profile, &CastPrefs::default(), &EncoderCaps::default()).unwrap();
    assert_eq!(plan.mode, CastMode::Direct);
    assert_eq!(plan.subtitles, SubAction::None);
    // External SRT: served as it is. Embedded text track: extracted to SRT.
    let p = decide(
        &m,
        &profile,
        &CastPrefs {
            sub_track: Some(1),
            ..Default::default()
        },
        &EncoderCaps::default(),
    )
    .unwrap();
    assert_eq!(
        (p.mode, &p.subtitles),
        (
            CastMode::Direct,
            &SubAction::Sidecar {
                track_id: 1,
                convert_to_srt: false
            }
        )
    );
    assert_eq!(
        subtitle_source(&m, &p.subtitles),
        Ok(Some(SubSource::ExternalSrt(PathBuf::from("C:/m/a.srt"))))
    );
    let p = decide(
        &m,
        &profile,
        &CastPrefs {
            sub_track: Some(2),
            ..Default::default()
        },
        &EncoderCaps::default(),
    )
    .unwrap();
    assert_eq!(p.mode, CastMode::Direct);
    assert_eq!(
        subtitle_source(&m, &p.subtitles),
        Ok(Some(SubSource::Embedded { ff_index: 2 }))
    );
}

#[test]
fn embedded_extraction_args_and_cache_key() {
    let args: Vec<String> = extract_srt_args(Path::new("C:/m/a.mkv"), 3)
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        args,
        [
            "-nostdin",
            "-v",
            "error",
            "-i",
            "C:/m/a.mkv",
            "-map",
            "0:3",
            "-c:s",
            "srt",
            "-f",
            "srt",
            "pipe:1"
        ]
    );
    let dir = std::env::temp_dir().join(format!("lanterna-subkey-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("a.bin");
    std::fs::write(&f, b"one").unwrap();
    let k = SubCacheKey::new(&f, 3).unwrap();
    assert_eq!(Some(&k), SubCacheKey::new(&f, 3).as_ref());
    assert_ne!(k, SubCacheKey::new(&f, 4).unwrap(), "another track");
    std::fs::write(&f, b"longer").unwrap();
    assert_ne!(k, SubCacheKey::new(&f, 3).unwrap(), "changed file");
    assert!(SubCacheKey::new(&dir.join("missing"), 3).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn watchdog_fires_only_without_requests() {
    let (poll, timeout) = (Duration::from_millis(5), Duration::from_millis(80));
    // No request at all: fires after the timeout.
    let t = Instant::now();
    assert!(watch_for_request(|| 7, 7, timeout, poll, || false));
    assert!(t.elapsed() >= timeout);
    // A request that arrived before the baseline does not count; one after does, at once.
    let t = Instant::now();
    assert!(!watch_for_request(
        || 8,
        7,
        Duration::from_secs(5),
        poll,
        || false
    ));
    assert!(t.elapsed() < Duration::from_secs(1));
    // A request that arrives while waiting.
    let polls = AtomicUsize::new(0);
    assert!(!watch_for_request(
        || 7 + (polls.fetch_add(1, Ordering::SeqCst) >= 3) as u64,
        7,
        Duration::from_secs(5),
        poll,
        || false
    ));
    // Cancelled: does not fire.
    assert!(!watch_for_request(
        || 7,
        7,
        Duration::from_secs(5),
        poll,
        || true
    ));
}

#[test]
fn tv_address_from_the_description_url() {
    assert_eq!(
        tv_address("http://192.168.1.20:1234/desc.xml").unwrap(),
        "192.168.1.20".parse::<IpAddr>().unwrap()
    );
    assert_eq!(
        tv_address("http://[::1]:80/d").unwrap(),
        "::1".parse::<IpAddr>().unwrap()
    );
    assert!(matches!(
        tv_address("ftp://x"),
        Err(CastError::BadRenderer(_))
    ));
}
