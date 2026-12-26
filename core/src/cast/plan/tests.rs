use super::super::device::VideoCap;
use super::super::device::tests::{LG_SINK, lg};
use super::super::media::{SubCodec, SubtitleStream};
use super::*;
use std::path::PathBuf;

const ALL: EncoderCaps = EncoderCaps::new(HwSupport::FULL, HwSupport::NONE, HwSupport::NONE);
const H264_ONLY: EncoderCaps =
    EncoderCaps::new(HwSupport::H264_ONLY, HwSupport::NONE, HwSupport::NONE);

fn video(codec: VideoCodec, w: u32, h: u32, depth: u8, hdr: Hdr) -> VideoStream {
    VideoStream {
        ff_index: None,
        codec,
        profile: None,
        bit_depth: depth,
        width: w,
        height: h,
        fps: Some(24.0),
        hdr,
    }
}
fn audio(id: i64, codec: AudioCodec, channels: u8, default: bool) -> AudioStream {
    AudioStream {
        id,
        ff_index: None,
        codec,
        channels,
        default,
    }
}
fn sub(id: i64, codec: SubCodec, external: bool, default: bool) -> SubtitleStream {
    let external_path = external.then(|| PathBuf::from("movie.ass"));
    SubtitleStream {
        id,
        ff_index: None,
        codec,
        external,
        external_path,
        default,
    }
}
fn media(
    container: Container,
    v: VideoStream,
    a: Vec<AudioStream>,
    s: Vec<SubtitleStream>,
) -> CastMedia {
    CastMedia {
        container,
        duration: Some(100.0),
        video: Some(v),
        audio: a,
        subtitles: s,
    }
}
fn generic() -> DeviceProfile {
    DeviceProfile::from_protocol_info(LG_SINK)
}
fn h264_mp4() -> CastMedia {
    media(
        Container::Mp4,
        video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr),
        vec![audio(1, AudioCodec::Aac, 2, true)],
        vec![],
    )
}
fn hevc_hdr() -> CastMedia {
    media(
        Container::Mp4,
        video(VideoCodec::Hevc, 3840, 2160, 10, Hdr::Hdr10),
        vec![audio(1, AudioCodec::Eac3, 6, true)],
        vec![],
    )
}

#[test]
fn h264_aac_mp4_is_direct() {
    let p = decide(&h264_mp4(), &lg(), &CastPrefs::default(), &ALL).unwrap();
    assert_eq!(
        (p.mode, p.video, p.audio, p.subtitles, p.container),
        (
            CastMode::Direct,
            VideoAction::Copy,
            AudioAction::Copy { track_id: 1 },
            SubAction::None,
            Container::Mp4
        )
    );
    assert!(p.reasons.is_empty());
}

#[test]
fn a_file_without_audio_can_be_direct() {
    let m = media(
        Container::Mp4,
        video(VideoCodec::Hevc, 3840, 2160, 10, Hdr::Hdr10),
        vec![],
        vec![],
    );
    let p = decide(&m, &lg(), &CastPrefs::default(), &ALL).unwrap();
    assert_eq!((p.mode, p.audio), (CastMode::Direct, AudioAction::None));
}

#[test]
fn h264_dts_mkv_direct_on_lg_remux_on_generic() {
    let m = media(
        Container::Matroska,
        video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr),
        vec![audio(1, AudioCodec::Dts, 6, true)],
        vec![],
    );
    assert_eq!(
        decide(&m, &lg(), &CastPrefs::default(), &ALL).unwrap().mode,
        CastMode::Direct
    );
    let p = decide(&m, &generic(), &CastPrefs::default(), &H264_ONLY).unwrap();
    assert_eq!(
        (p.mode, p.video, p.container),
        (CastMode::Remux, VideoAction::Copy, Container::MpegTs)
    );
    assert_eq!(
        p.audio,
        AudioAction::Encode {
            track_id: 1,
            codec: OutAudio::Ac3,
            channels: 6
        }
    );
    assert!(
        p.reasons
            .contains(&Reason::AudioCodecUnsupported(AudioCodec::Dts))
    );
    // Stereo DTS goes to AAC.
    let stereo = media(
        Container::Matroska,
        video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr),
        vec![audio(1, AudioCodec::Dts, 2, true)],
        vec![],
    );
    let p = decide(&stereo, &generic(), &CastPrefs::default(), &H264_ONLY).unwrap();
    assert_eq!(
        p.audio,
        AudioAction::Encode {
            track_id: 1,
            codec: OutAudio::Aac,
            channels: 2
        }
    );
}

#[test]
fn non_default_audio_forces_remux() {
    let m = media(
        Container::Matroska,
        video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr),
        vec![
            audio(1, AudioCodec::Aac, 2, true),
            audio(2, AudioCodec::Ac3, 6, false),
        ],
        vec![],
    );
    let prefs = CastPrefs {
        audio_track: Some(2),
        ..Default::default()
    };
    let p = decide(&m, &lg(), &prefs, &ALL).unwrap();
    assert_eq!(
        (p.mode, p.audio, p.container),
        (
            CastMode::Remux,
            AudioAction::Copy { track_id: 2 },
            Container::MpegTs
        )
    );
    assert!(p.reasons.contains(&Reason::AudioTrackNotDefault));
    // Selecting the default track explicitly stays direct.
    let prefs = CastPrefs {
        audio_track: Some(1),
        ..Default::default()
    };
    assert_eq!(
        decide(&m, &lg(), &prefs, &ALL).unwrap().mode,
        CastMode::Direct
    );
}

#[test]
fn hevc_hdr10_4k() {
    assert_eq!(
        decide(&hevc_hdr(), &lg(), &CastPrefs::default(), &ALL)
            .unwrap()
            .mode,
        CastMode::Direct
    );
    let p = decide(&hevc_hdr(), &generic(), &CastPrefs::default(), &ALL).unwrap();
    assert_eq!(p.mode, CastMode::Convert);
    assert_eq!(
        p.video,
        VideoAction::Encode {
            codec: OutVideo::H264,
            width: 1920,
            height: 1080,
            bit_depth: 8,
            hdr_out: Hdr::Sdr,
            tonemap: true
        }
    );
    assert_eq!(p.container, Container::MpegTs);
    // A device that can show HEVC HDR10 keeps the HDR when the encoder allows it.
    let mut dev = generic();
    dev.video.push(VideoCap {
        codec: VideoCodec::Hevc,
        max_width: 1920,
        max_height: 1080,
        max_bit_depth: 10,
        hdr: [Hdr::Sdr, Hdr::Hdr10].into_iter().collect(),
    });
    let p = decide(&hevc_hdr(), &dev, &CastPrefs::default(), &ALL).unwrap();
    assert_eq!(
        p.video,
        VideoAction::Encode {
            codec: OutVideo::Hevc,
            width: 1920,
            height: 1080,
            bit_depth: 10,
            hdr_out: Hdr::Hdr10,
            tonemap: false
        }
    );
    // Without a 10-bit encoder it falls back to tone-mapped H.264.
    let p = decide(&hevc_hdr(), &dev, &CastPrefs::default(), &H264_ONLY).unwrap();
    assert!(matches!(
        p.video,
        VideoAction::Encode {
            codec: OutVideo::H264,
            tonemap: true,
            ..
        }
    ));
}

#[test]
fn vp9_cannot_go_into_ts() {
    let m = media(
        Container::WebM,
        video(VideoCodec::Vp9, 1920, 1080, 8, Hdr::Sdr),
        vec![audio(1, AudioCodec::Opus, 2, true)],
        vec![],
    );
    let p = decide(&m, &lg(), &CastPrefs::default(), &ALL).unwrap();
    assert_eq!(p.mode, CastMode::Convert);
    assert!(p.reasons.contains(&Reason::CannotRemux(VideoCodec::Vp9)));
    assert!(matches!(
        p.video,
        VideoAction::Encode {
            codec: OutVideo::H264,
            ..
        }
    ));
    assert_eq!(
        p.audio,
        AudioAction::Encode {
            track_id: 1,
            codec: OutAudio::Aac,
            channels: 2
        }
    );
}

#[test]
fn subtitles() {
    let mut m = h264_mp4();
    m.subtitles = vec![
        sub(1, SubCodec::Pgs, false, false),
        sub(2, SubCodec::Ass, true, false),
        sub(3, SubCodec::Srt, false, true),
        sub(4, SubCodec::Srt, true, false),
    ];
    let pick = |id| CastPrefs {
        sub_track: Some(id),
        ..Default::default()
    };
    let p = decide(&m, &lg(), &pick(1), &ALL).unwrap();
    assert_eq!(
        (p.mode, p.subtitles),
        (CastMode::Convert, SubAction::BurnIn { track_id: 1 })
    );
    let p = decide(&m, &lg(), &pick(2), &ALL).unwrap();
    assert_eq!(
        (p.mode, p.subtitles),
        (
            CastMode::Direct,
            SubAction::Sidecar {
                track_id: 2,
                convert_to_srt: true
            }
        )
    );
    assert_eq!(
        decide(&m, &lg(), &pick(4), &ALL).unwrap().subtitles,
        SubAction::Sidecar {
            track_id: 4,
            convert_to_srt: false
        }
    );
    // LG does not show tracks inside the file: an embedded text track goes out as a sidecar, video still Direct.
    let p = decide(&m, &lg(), &pick(3), &ALL).unwrap();
    assert_eq!(
        (p.mode, p.subtitles),
        (
            CastMode::Direct,
            SubAction::Sidecar {
                track_id: 3,
                convert_to_srt: true
            }
        )
    );
    // A device that does show embedded text keeps it in the file.
    let mut shows = lg();
    shows.embedded_text_subs = true;
    assert_eq!(
        decide(&m, &shows, &pick(3), &ALL).unwrap().subtitles,
        SubAction::Embedded { track_id: 3 }
    );
    assert_eq!(
        decide(&m, &lg(), &CastPrefs::default(), &ALL)
            .unwrap()
            .subtitles,
        SubAction::None
    );
    // Embedded text is extracted when the TV cannot show it itself.
    let p = decide(&m, &generic(), &pick(3), &ALL).unwrap();
    assert_eq!(
        (p.mode, p.subtitles),
        (
            CastMode::Direct,
            SubAction::Sidecar {
                track_id: 3,
                convert_to_srt: true
            }
        )
    );
    // Without any text-subtitle route they are burned in.
    let mut dev = lg();
    dev.external_srt = false;
    assert_eq!(
        decide(&m, &dev, &pick(2), &ALL).unwrap().subtitles,
        SubAction::BurnIn { track_id: 2 }
    );
    dev.embedded_text_subs = false;
    assert_eq!(
        decide(&m, &dev, &pick(3), &ALL).unwrap().mode,
        CastMode::Convert
    );
    // Burn-in needs an encoder.
    assert_eq!(
        decide(&m, &lg(), &pick(1), &EncoderCaps::default()),
        Err(CastError::NoEncoder)
    );
}

#[test]
fn keeping_the_subtitle_style_burns_ass_in_but_nothing_else() {
    let mut m = h264_mp4();
    m.subtitles = vec![
        sub(1, SubCodec::Ass, false, true),
        sub(2, SubCodec::Ass, true, false),
        sub(3, SubCodec::Srt, false, false),
    ];
    let keep = |id| CastPrefs {
        sub_track: Some(id),
        keep_sub_style: true,
        ..Default::default()
    };
    // Embedded and external ASS are printed into the video, whatever the TV can show itself.
    for id in [1, 2] {
        let p = decide(&m, &lg(), &keep(id), &ALL).unwrap();
        assert_eq!(
            (p.mode, p.subtitles),
            (CastMode::Convert, SubAction::BurnIn { track_id: id })
        );
        assert!(matches!(
            p.video,
            VideoAction::Encode {
                codec: OutVideo::H264,
                width: 1920,
                height: 1080,
                ..
            }
        ));
        assert!(
            p.reasons.contains(&Reason::SubtitleStyleKept),
            "{:?}",
            p.reasons
        );
    }
    // Off (the default): the usual SRT route, no conversion.
    let p = decide(
        &m,
        &lg(),
        &CastPrefs {
            sub_track: Some(1),
            ..Default::default()
        },
        &ALL,
    )
    .unwrap();
    assert_eq!(
        (p.mode, p.subtitles),
        (
            CastMode::Direct,
            SubAction::Sidecar {
                track_id: 1,
                convert_to_srt: true
            }
        )
    );
    assert!(!p.reasons.contains(&Reason::SubtitleStyleKept));
    // Other text subtitles have no style to keep.
    let p = decide(&m, &lg(), &keep(3), &ALL).unwrap();
    assert_eq!(
        (p.mode, p.subtitles),
        (
            CastMode::Direct,
            SubAction::Sidecar {
                track_id: 3,
                convert_to_srt: true
            }
        )
    );
    // Without a video encoder the usual route stays (no failure).
    let p = decide(&m, &lg(), &keep(1), &EncoderCaps::default()).unwrap();
    assert_eq!(
        (p.mode, p.subtitles),
        (
            CastMode::Direct,
            SubAction::Sidecar {
                track_id: 1,
                convert_to_srt: true
            }
        )
    );
    // A 4K source still goes out at the quality the user chose (1080p on Auto): the usual rules.
    let mut uhd = hevc_hdr();
    uhd.subtitles = vec![sub(1, SubCodec::Ass, false, true)];
    let p = decide(&uhd, &generic(), &keep(1), &ALL).unwrap();
    assert!(
        matches!(p.video, VideoAction::Encode { height: 1080, .. }),
        "{:?}",
        p.video
    );
}

#[test]
fn quality_720_scales_and_keeps_even_sizes() {
    let m = media(
        Container::Avi,
        video(
            VideoCodec::Other("msmpeg4v3".into()),
            1920,
            1080,
            8,
            Hdr::Sdr,
        ),
        vec![audio(1, AudioCodec::Mp3, 2, true)],
        vec![],
    );
    let prefs = CastPrefs {
        quality: Quality::P720,
        ..Default::default()
    };
    let p = decide(&m, &lg(), &prefs, &ALL).unwrap();
    assert_eq!(
        p.video,
        VideoAction::Encode {
            codec: OutVideo::H264,
            width: 1280,
            height: 720,
            bit_depth: 8,
            hdr_out: Hdr::Sdr,
            tonemap: false
        }
    );
    let odd = media(
        Container::Avi,
        video(VideoCodec::Other("x".into()), 1918, 1078, 8, Hdr::Sdr),
        vec![],
        vec![],
    );
    let p = decide(&odd, &lg(), &prefs, &ALL).unwrap();
    assert!(
        matches!(p.video, VideoAction::Encode { width, height: 720, .. } if width % 2 == 0 && width == 1282 - 2)
    );
    // 4K source goes to 1080p on Auto.
    let p = decide(&hevc_hdr(), &generic(), &CastPrefs::default(), &ALL).unwrap();
    assert!(matches!(
        p.video,
        VideoAction::Encode {
            width: 1920,
            height: 1080,
            ..
        }
    ));
}

#[test]
fn auto_quality_stops_at_720p_with_a_software_encoder() {
    let m = media(
        Container::Avi,
        video(
            VideoCodec::Other("msmpeg4v3".into()),
            1920,
            1080,
            8,
            Hdr::Sdr,
        ),
        vec![audio(1, AudioCodec::Mp3, 2, true)],
        vec![],
    );
    let x264 = EncoderCaps::linux(HwSupport::NONE, HwSupport::H264_ONLY, HwSupport::NONE);
    let p = decide(&m, &lg(), &CastPrefs::default(), &x264).unwrap();
    assert!(
        matches!(
            p.video,
            VideoAction::Encode {
                codec: OutVideo::H264,
                width: 1280,
                height: 720,
                ..
            }
        ),
        "{:?}",
        p.video
    );
    // Asked for explicitly, 1080p stays.
    let prefs = CastPrefs {
        quality: Quality::P1080,
        ..Default::default()
    };
    assert!(matches!(
        decide(&m, &lg(), &prefs, &x264).unwrap().video,
        VideoAction::Encode { height: 1080, .. }
    ));
    // VA-API is a GPU encoder: 1080p on Auto; HDR goes through HEVC Main10 when the TV takes it.
    let vaapi = EncoderCaps::linux(HwSupport::FULL, HwSupport::H264_ONLY, HwSupport::NONE);
    assert!(matches!(
        decide(&m, &lg(), &CastPrefs::default(), &vaapi)
            .unwrap()
            .video,
        VideoAction::Encode { height: 1080, .. }
    ));
}

#[test]
fn the_720p_cap_follows_the_encoder_of_the_chosen_codec() {
    // VA-API makes only HEVC (Main10 too), x264 makes H.264: HDR10 kept on HEVC is a GPU encode.
    let caps = EncoderCaps::linux(
        HwSupport {
            h264: false,
            hevc: true,
            hevc_10bit: true,
        },
        HwSupport::H264_ONLY,
        HwSupport::NONE,
    );
    let mut dev = generic();
    dev.video.push(VideoCap {
        codec: VideoCodec::Hevc,
        max_width: 1920,
        max_height: 1080,
        max_bit_depth: 10,
        hdr: [Hdr::Sdr, Hdr::Hdr10].into_iter().collect(),
    });
    let p = decide(&hevc_hdr(), &dev, &CastPrefs::default(), &caps).unwrap();
    assert_eq!(
        p.video,
        VideoAction::Encode {
            codec: OutVideo::Hevc,
            width: 1920,
            height: 1080,
            bit_depth: 10,
            hdr_out: Hdr::Hdr10,
            tonemap: false
        }
    );
    // A TV without HEVC HDR gets tone-mapped H.264 from x264, so 720p.
    let p = decide(&hevc_hdr(), &generic(), &CastPrefs::default(), &caps).unwrap();
    assert!(
        matches!(
            p.video,
            VideoAction::Encode {
                codec: OutVideo::H264,
                height: 720,
                tonemap: true,
                ..
            }
        ),
        "{:?}",
        p.video
    );
}

#[test]
fn no_encoder_is_an_error() {
    let none = EncoderCaps::default();
    assert_eq!(
        decide(&hevc_hdr(), &generic(), &CastPrefs::default(), &none),
        Err(CastError::NoEncoder)
    );
    // Direct needs no encoder.
    assert_eq!(
        decide(&h264_mp4(), &lg(), &CastPrefs::default(), &none)
            .unwrap()
            .mode,
        CastMode::Direct
    );
}

#[test]
fn audio_only_file() {
    let m = CastMedia {
        container: Container::Mp4,
        duration: Some(10.0),
        video: None,
        audio: vec![audio(1, AudioCodec::Aac, 2, true)],
        subtitles: vec![],
    };
    let p = decide(&m, &lg(), &CastPrefs::default(), &ALL).unwrap();
    assert_eq!(
        (p.mode, p.audio),
        (CastMode::Direct, AudioAction::Copy { track_id: 1 })
    );
}

#[test]
fn mp3_flac_and_m4a_are_direct_on_the_lg_and_on_a_generic_profile() {
    let generic = DeviceProfile::from_protocol_info(
        "http-get:*:audio/mpeg:*,http-get:*:audio/x-flac:*,http-get:*:audio/mp4:*,http-get:*:audio/vnd.dlna.adts:*",
    );
    for (container, codec) in [
        (Container::Mp3, AudioCodec::Mp3),
        (Container::Flac, AudioCodec::Flac),
        (Container::Mp4, AudioCodec::Aac),
    ] {
        let m = CastMedia {
            container: container.clone(),
            duration: Some(10.0),
            video: None,
            audio: vec![audio(1, codec.clone(), 2, true)],
            subtitles: vec![],
        };
        for (name, device) in [("lg", lg()), ("generic", generic.clone())] {
            let p = decide(&m, &device, &CastPrefs::default(), &ALL).unwrap();
            assert_eq!(
                (p.mode, &p.audio),
                (CastMode::Direct, &AudioAction::Copy { track_id: 1 }),
                "{name} {container:?}"
            );
            assert_eq!(p.container, container);
        }
    }
    // Opus in Ogg is not in the device's audio list: the audio is re-encoded (Remux), not Direct.
    let opus = CastMedia {
        container: Container::Ogg,
        duration: Some(10.0),
        video: None,
        audio: vec![audio(1, AudioCodec::Opus, 2, true)],
        subtitles: vec![],
    };
    let p = decide(&opus, &lg(), &CastPrefs::default(), &ALL).unwrap();
    assert_eq!(p.mode, CastMode::Remux);
    assert!(matches!(
        p.audio,
        AudioAction::Encode {
            codec: OutAudio::Aac,
            ..
        }
    ));
}

/// A real file, so that the name of its subtitles is the one libmpv gives.
#[test]
fn the_webvtt_of_a_webm_file_is_cast_as_text() {
    let file = crate::convert::paths::repo_root().join("core/tests/fixtures/convert/webvtt.webm");
    crate::convert::libmpv::run_mpv(60, move |dll| {
        let lib = crate::engine::mpv::MpvLib::load(&dll).unwrap();
        let media = crate::convert::Reader::new(&lib)
            .unwrap()
            .media(&file, &std::sync::atomic::AtomicBool::new(false))
            .unwrap()
            .media;
        let track = media.subtitles[0].id;
        assert_eq!(media.subtitles[0].codec, SubCodec::WebVtt);
        let prefs = CastPrefs {
            sub_track: Some(track),
            ..CastPrefs::default()
        };
        let plan = decide(&media, &generic(), &prefs, &ALL).unwrap();
        assert!(
            !plan.reasons.contains(&Reason::ImageSubtitles),
            "{:?}",
            plan.reasons
        );
        assert!(
            matches!(plan.subtitles, SubAction::Sidecar { track_id, .. } if track_id == track),
            "{:?}",
            plan.subtitles
        );
    });
}
