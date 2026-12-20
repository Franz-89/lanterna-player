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
fn srt_decoding() {
    assert_eq!(decode_srt(b"plain"), b"plain");
    assert_eq!(
        decode_srt(b"\xEF\xBB\xBFcaff\xC3\xA8"),
        "caff\u{e8}".as_bytes()
    );
    // Latin-1: 0xE8 is e-grave, 0xFC is u-umlaut.
    assert_eq!(decode_srt(b"caff\xE8 \xFC"), "caff\u{e8} \u{fc}".as_bytes());
    // A BOM followed by Latin-1 text still works.
    assert_eq!(decode_srt(b"\xEF\xBB\xBF\xE8"), "\u{e8}".as_bytes());
}

#[test]
fn srt_decoding_of_utf16_and_old_code_pages() {
    let utf16 = |text: &str, big: bool| -> Vec<u8> {
        let mut out = if big {
            vec![0xFE, 0xFF]
        } else {
            vec![0xFF, 0xFE]
        };
        for u in text.encode_utf16() {
            out.extend(if big {
                u.to_be_bytes()
            } else {
                u.to_le_bytes()
            });
        }
        out
    };
    assert_eq!(
        decode_srt(&utf16(
            "1\n00:00:01,000 --> 00:00:02,000\ncaff\u{e8} \u{43f}\u{440}\n",
            false
        )),
        "1\n00:00:01,000 --> 00:00:02,000\ncaff\u{e8} \u{43f}\u{440}\n".as_bytes()
    );
    assert_eq!(
        decode_srt(&utf16("caff\u{e8}", true)),
        "caff\u{e8}".as_bytes()
    );
    // Windows-1251: "Привет, мир!" and the 0x93/0x94 quotes shared with Windows-1252.
    let russian = b"\xCF\xF0\xE8\xE2\xE5\xF2, \xEC\xE8\xF0! \x93\xE4\xE0\x94";
    assert_eq!(
        String::from_utf8(decode_srt(russian)).unwrap(),
        "\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442}, \u{43c}\u{438}\u{440}! \u{201c}\u{434}\u{430}\u{201d}"
    );
    // Windows-1252 keeps its punctuation, and an Italian sentence with accents stays Latin.
    assert_eq!(
        String::from_utf8(decode_srt(
            b"E' cos\xEC, perch\xE9 \x93s\xEC\x94 \x96 \xE0 \xF2"
        ))
        .unwrap(),
        "E' cos\u{ec}, perch\u{e9} \u{201c}s\u{ec}\u{201d} \u{2013} \u{e0} \u{f2}"
    );
    // Valid UTF-8 is never touched.
    assert_eq!(
        decode_srt("\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442}".as_bytes()),
        "\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442}".as_bytes()
    );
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

#[test]
fn run_capture_reports_a_missing_program() {
    let missing = run_capture(
        Path::new("Z:/no/such/ffmpeg.exe"),
        &[],
        Duration::from_secs(1),
    );
    assert!(missing.unwrap_err().contains("cannot run"));
}

#[test]
fn the_probe_keeps_stream_lines_after_large_metadata_and_still_drains_stderr() {
    use super::process::{PROBE_STDERR_LIMIT, STDERR_LIMIT, read_stderr};

    let stream = b"\nStream #0:1(eng): Audio: aac\n";
    let mut bytes = vec![b'x'; STDERR_LIMIT as usize + 1];
    bytes.extend(stream);
    bytes.resize(PROBE_STDERR_LIMIT as usize + 1, b'x');
    let mut input = std::io::Cursor::new(bytes);
    let stderr = read_stderr(&mut input, PROBE_STDERR_LIMIT);
    assert_eq!(stderr.len() as u64, PROBE_STDERR_LIMIT);
    assert!(stderr.contains(std::str::from_utf8(stream).unwrap()));
    assert_eq!(input.position(), PROBE_STDERR_LIMIT + 1);
}

#[cfg(windows)]
#[test]
fn run_capture_cancellable_stops_a_running_process_when_the_flag_is_set() {
    let ping = Path::new(&std::env::var_os("SystemRoot").unwrap_or_else(|| "C:/Windows".into()))
        .join("System32")
        .join("PING.EXE");
    let args: Vec<OsString> = ["-n", "30", "127.0.0.1"].map(OsString::from).to_vec();
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let flag = std::sync::Arc::clone(&cancel);
    let stopper = thread::spawn(move || {
        thread::sleep(Duration::from_millis(200));
        flag.store(true, Ordering::SeqCst);
    });
    let t = Instant::now();
    assert_eq!(
        run_capture_cancellable(&ping, &args, Duration::from_secs(60), &cancel),
        Err(CANCELLED.to_string())
    );
    assert!(t.elapsed() < Duration::from_secs(5));
    stopper.join().unwrap();
    // A flag that is already set kills it before it can finish.
    assert_eq!(
        run_capture_cancellable(
            &ping,
            &args,
            Duration::from_secs(60),
            &AtomicBool::new(true)
        ),
        Err(CANCELLED.to_string())
    );
}

#[test]
fn run_capture_kills_a_slow_process_and_returns_output_of_a_fast_one() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let ffmpeg = if cfg!(windows) {
        root.join("vendor/libmpv/ffmpeg.exe")
    } else {
        std::env::var_os("PATH")
            .and_then(|p| {
                std::env::split_paths(&p)
                    .map(|d| d.join("ffmpeg"))
                    .find(|c| c.is_file())
            })
            .unwrap_or_default()
    };
    let sample = root.join("samples/h264-1080p.mp4");
    if !ffmpeg.is_file() || !sample.is_file() {
        eprintln!("SKIPPED: ffmpeg or the sample is missing");
        return;
    }
    let args = |re: bool| -> Vec<OsString> {
        let mut a: Vec<OsString> = ["-nostdin", "-v", "error"].map(OsString::from).to_vec();
        if re {
            a.push("-re".into());
        }
        a.extend(["-i".into(), sample.clone().into_os_string()]);
        a.extend(["-t", "2", "-c", "copy", "-f", "mpegts", "pipe:1"].map(OsString::from));
        a
    };
    // At the input's own pace the 2 s of video take 2 s: the timeout wins.
    let t = Instant::now();
    let err = run_capture(&ffmpeg, &args(true), Duration::from_millis(300)).unwrap_err();
    assert!(err.contains("timed out"), "{err}");
    assert!(t.elapsed() < Duration::from_secs(2));
    // At full speed it finishes well within the timeout and the bytes come back.
    let out = run_capture(&ffmpeg, &args(false), Duration::from_secs(20)).unwrap();
    assert!(
        out.len() > 1000 && out[0] == 0x47,
        "MPEG-TS starts with the sync byte"
    );
    // Setting the flag ends the run at once instead of waiting for the timeout.
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let flag = std::sync::Arc::clone(&cancel);
    let stopper = thread::spawn(move || {
        thread::sleep(Duration::from_millis(200));
        flag.store(true, Ordering::SeqCst);
    });
    let t = Instant::now();
    assert_eq!(
        run_capture_cancellable(&ffmpeg, &args(true), Duration::from_secs(30), &cancel),
        Err(CANCELLED.to_string())
    );
    assert!(t.elapsed() < Duration::from_secs(3));
    stopper.join().unwrap();
}

#[test]
fn srt_file_over_the_limit_is_refused_and_a_normal_one_is_read() {
    let dir = std::env::temp_dir().join(format!("lanterna-srt-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let small = dir.join("small.srt");
    std::fs::write(&small, b"1\n00:00:01,000 --> 00:00:02,000\nhi\n").unwrap();
    assert_eq!(read_srt_file(&small).unwrap().len(), 35);
    let big = dir.join("big.srt");
    std::fs::write(&big, vec![b'x'; MAX_SRT_BYTES as usize + 1]).unwrap();
    assert!(read_srt_file(&big).unwrap_err().contains("too large"));
    assert!(read_srt_file(&dir.join("missing.srt")).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
