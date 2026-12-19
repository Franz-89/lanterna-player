use super::super::device::tests::lg;
use super::super::media::{AudioStream, Container, SubCodec, SubtitleStream, VideoStream};
use super::super::plan::{CastMode, CastPrefs, Quality, Reason, decide};
use super::*;

fn video(codec: VideoCodec, w: u32, h: u32, depth: u8, hdr: Hdr) -> VideoStream {
    VideoStream {
        ff_index: Some(0),
        codec,
        profile: None,
        bit_depth: depth,
        width: w,
        height: h,
        fps: Some(24.0),
        hdr,
    }
}
fn audio(id: i64, ff: i64, codec: AudioCodec, channels: u8, default: bool) -> AudioStream {
    AudioStream {
        id,
        ff_index: Some(ff),
        codec,
        channels,
        default,
    }
}
fn sub(id: i64, ff: Option<i64>, codec: SubCodec, path: Option<&str>) -> SubtitleStream {
    SubtitleStream {
        id,
        ff_index: ff,
        codec,
        external: path.is_some(),
        external_path: path.map(PathBuf::from),
        default: false,
    }
}
pub(super) fn media(v: VideoStream, a: Vec<AudioStream>, s: Vec<SubtitleStream>) -> CastMedia {
    CastMedia {
        container: Container::Matroska,
        duration: Some(100.0),
        video: Some(v),
        audio: a,
        subtitles: s,
    }
}
fn plan_of(video: VideoAction, audio: AudioAction, subtitles: SubAction) -> CastPlan {
    CastPlan {
        mode: if video == VideoAction::Copy {
            CastMode::Remux
        } else {
            CastMode::Convert
        },
        video,
        audio,
        subtitles,
        container: Container::MpegTs,
        reasons: vec![],
    }
}
fn encode(codec: OutVideo, w: u32, h: u32, depth: u8, hdr_out: Hdr, tonemap: bool) -> VideoAction {
    VideoAction::Encode {
        codec,
        width: w,
        height: h,
        bit_depth: depth,
        hdr_out,
        tonemap,
    }
}
const AMF: EncoderCaps = EncoderCaps::new(HwSupport::FULL, HwSupport::NONE, HwSupport::NONE);
const NVENC: EncoderCaps = EncoderCaps::new(HwSupport::NONE, HwSupport::FULL, HwSupport::NONE);
const MF: EncoderCaps = EncoderCaps::new(HwSupport::NONE, HwSupport::NONE, HwSupport::H264_ONLY);

/// The command line `ffmpeg.exe` gets on Windows.
fn build(plan: &CastPlan, m: &CastMedia, start: f64, caps: &EncoderCaps) -> Vec<String> {
    build_on(Host::Windows, plan, m, start, caps)
}

fn build_on(
    host: Host,
    plan: &CastPlan,
    m: &CastMedia,
    start: f64,
    caps: &EncoderCaps,
) -> Vec<String> {
    let pipeline = FfmpegArgs::preferred_pipeline_on(host, plan, m, caps);
    FfmpegArgs::build_on(
        host,
        plan,
        m,
        Path::new("C:\\films\\a b.mkv"),
        start,
        caps,
        pipeline,
    )
    .unwrap()
}
fn pos(a: &[String], s: &str) -> usize {
    a.iter()
        .position(|x| x == s)
        .unwrap_or_else(|| panic!("{s} missing in {a:?}"))
}
fn after<'a>(a: &'a [String], s: &str) -> &'a str {
    &a[pos(a, s) + 1]
}
fn has_seq(a: &[String], seq: &[&str]) -> bool {
    a.windows(seq.len())
        .any(|w| w.iter().zip(seq).all(|(x, y)| x == y))
}

fn h264_media() -> CastMedia {
    media(
        video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr),
        vec![
            audio(1, 1, AudioCodec::Dts, 6, true),
            audio(2, 2, AudioCodec::Aac, 2, false),
        ],
        vec![],
    )
}
fn hevc_hdr_media() -> CastMedia {
    media(
        video(VideoCodec::Hevc, 3840, 2160, 10, Hdr::Hdr10),
        vec![audio(1, 1, AudioCodec::Eac3, 6, true)],
        vec![],
    )
}

// ---- remux ----------------------------------------------------------------------------

#[test]
fn remux_copy_video_and_aac_audio() {
    let plan = plan_of(
        VideoAction::Copy,
        AudioAction::Encode {
            track_id: 1,
            codec: OutAudio::Aac,
            channels: 2,
        },
        SubAction::None,
    );
    let a = build(&plan, &h264_media(), 0.0, &AMF);
    assert_eq!(&a[..4], ["-hide_banner", "-nostdin", "-v", "error"]);
    assert!(!a.contains(&"-ss".to_string()), "no -ss at the start");
    assert!(
        !a.contains(&"-hwaccel".to_string()),
        "a remux decodes nothing"
    );
    assert_eq!(after(&a, "-i"), "C:\\films\\a b.mkv");
    assert!(has_seq(&a, &["-map", "0:0", "-c:v", "copy"]));
    assert!(has_seq(
        &a,
        &["-map", "0:1", "-c:a", "aac", "-b:a", "192k", "-ac", "2"]
    ));
    assert!(a.contains(&"-sn".to_string()) && a.contains(&"-dn".to_string()));
    assert!(has_seq(
        &a,
        &[
            "-copyts",
            "-muxdelay",
            "0",
            "-muxpreload",
            "0",
            "-f",
            "mpegts",
            "pipe:1"
        ]
    ));
    assert_eq!(a.last().unwrap(), "pipe:1");
    // ffmpeg adds the Annex B conversion itself for MPEG-TS: no -bsf is passed.
    assert!(!a.contains(&"-bsf:v".to_string()));
}

#[test]
fn remux_keeps_five_one_as_ac3_or_copies_the_audio() {
    let ac3 = plan_of(
        VideoAction::Copy,
        AudioAction::Encode {
            track_id: 1,
            codec: OutAudio::Ac3,
            channels: 6,
        },
        SubAction::None,
    );
    let a = build(&ac3, &h264_media(), 0.0, &AMF);
    assert!(
        has_seq(
            &a,
            &["-map", "0:1", "-c:a", "ac3", "-b:a", "448k", "-ac", "6"]
        ),
        "{a:?}"
    );
    // The second audio track is mapped by its own stream index.
    let copy = plan_of(
        VideoAction::Copy,
        AudioAction::Copy { track_id: 2 },
        SubAction::None,
    );
    let a = build(&copy, &h264_media(), 0.0, &AMF);
    assert!(has_seq(&a, &["-map", "0:2", "-c:a", "copy"]), "{a:?}");
    // Without audio.
    let none = plan_of(VideoAction::Copy, AudioAction::None, SubAction::None);
    assert!(build(&none, &h264_media(), 0.0, &AMF).contains(&"-an".to_string()));
}

#[test]
fn start_goes_before_the_input() {
    let plan = plan_of(
        VideoAction::Copy,
        AudioAction::Copy { track_id: 1 },
        SubAction::None,
    );
    let a = build(&plan, &h264_media(), 1234.5678, &AMF);
    assert_eq!(after(&a, "-ss"), "1234.568");
    assert!(pos(&a, "-ss") < pos(&a, "-i"), "-ss is an input option");
    assert!(pos(&a, "-i") < pos(&a, "-copyts"));
    // A conversion keeps the order: hwaccel, then -ss, then -i.
    let conv = plan_of(
        encode(OutVideo::H264, 1920, 1080, 8, Hdr::Sdr, false),
        AudioAction::Copy { track_id: 1 },
        SubAction::None,
    );
    let a = build(&conv, &hevc_hdr_media(), 60.0, &AMF);
    assert!(
        pos(&a, "-hwaccel") < pos(&a, "-ss") && pos(&a, "-ss") < pos(&a, "-i"),
        "{a:?}"
    );
}

#[test]
fn audio_only_goes_out_as_adts() {
    let m = CastMedia {
        container: Container::Ogg,
        duration: Some(10.0),
        video: None,
        audio: vec![audio(1, 0, AudioCodec::Opus, 2, true)],
        subtitles: vec![],
    };
    let plan = plan_of(
        VideoAction::Copy,
        AudioAction::Encode {
            track_id: 1,
            codec: OutAudio::Aac,
            channels: 2,
        },
        SubAction::None,
    );
    let a = build(&plan, &m, 5.0, &AMF);
    assert!(a.contains(&"-vn".to_string()));
    assert!(has_seq(&a, &["-f", "adts", "pipe:1"]));
    assert!(!a.contains(&"-copyts".to_string()));
    assert!(has_seq(&a, &["-map", "0:0", "-c:a", "aac"]));
    // Copying only AAC into ADTS; anything else is encoded.
    let copy = plan_of(
        VideoAction::Copy,
        AudioAction::Copy { track_id: 1 },
        SubAction::None,
    );
    assert!(has_seq(
        &build(&copy, &m, 0.0, &AMF),
        &["-c:a", "aac", "-b:a", "192k"]
    ));
    let mut aac = m.clone();
    aac.audio[0].codec = AudioCodec::Aac;
    assert!(has_seq(&build(&copy, &aac, 0.0, &AMF), &["-c:a", "copy"]));
    assert_eq!(live_mime(&m), "audio/vnd.dlna.adts");
    assert_eq!(live_mime(&h264_media()), "video/mpeg");
}

// ---- convert --------------------------------------------------------------------------

#[test]
fn convert_amf_1080_uses_the_gpu_pipeline() {
    let plan = plan_of(
        encode(OutVideo::H264, 1920, 1080, 8, Hdr::Sdr, false),
        AudioAction::Encode {
            track_id: 1,
            codec: OutAudio::Aac,
            channels: 2,
        },
        SubAction::None,
    );
    let m = media(
        video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr),
        vec![audio(1, 1, AudioCodec::Dts, 6, true)],
        vec![],
    );
    assert_eq!(
        FfmpegArgs::preferred_pipeline_on(Host::Windows, &plan, &m, &AMF),
        Pipeline::Gpu
    );
    let a = build(&plan, &m, 0.0, &AMF);
    assert!(has_seq(
        &a,
        &["-hwaccel", HWACCEL, "-hwaccel_output_format", "d3d11"]
    ));
    assert_eq!(
        after(&a, "-vf"),
        "vpp_amf=w=1920:h=1080:format=nv12:scale_type=bicubic"
    );
    assert!(
        has_seq(
            &a,
            &[
                "-c:v",
                "h264_amf",
                "-usage",
                "lowlatency",
                "-quality",
                "speed",
                "-rc",
                "cbr",
                "-b:v",
                "8000k",
                "-maxrate",
                "8000k",
                "-bufsize",
                "16000k",
                "-g",
                "48",
                "-bf",
                "0"
            ]
        ),
        "{a:?}"
    );
    assert!(
        !a.contains(&"-color_trc".to_string()),
        "an SDR picture keeps its own tags"
    );
}

#[test]
fn convert_amf_720_bitrate_and_size() {
    let plan = plan_of(
        encode(OutVideo::H264, 1280, 720, 8, Hdr::Sdr, false),
        AudioAction::None,
        SubAction::None,
    );
    let m = media(
        video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr),
        vec![],
        vec![],
    );
    let a = build(&plan, &m, 0.0, &AMF);
    assert!(after(&a, "-vf").starts_with("vpp_amf=w=1280:h=720:"));
    assert_eq!(after(&a, "-b:v"), "4500k");
    assert_eq!(after(&a, "-bufsize"), "9000k");
    assert!(a.contains(&"-an".to_string()));
}

#[test]
fn convert_nvenc_and_mf_use_cpu_filters() {
    let m = media(
        video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr),
        vec![audio(1, 1, AudioCodec::Aac, 2, true)],
        vec![],
    );
    for (caps, name, enc_args) in [
        (
            NVENC,
            "h264_nvenc",
            vec![
                "-preset", "p2", "-tune", "ll", "-rc", "cbr", "-b:v", "8000k", "-maxrate", "8000k",
                "-bufsize", "16000k",
            ],
        ),
        (MF, "h264_mf", vec!["-rate_control", "cbr", "-b:v", "8000k"]),
    ] {
        let plan = plan_of(
            encode(OutVideo::H264, 1920, 1080, 8, Hdr::Sdr, false),
            AudioAction::Copy { track_id: 1 },
            SubAction::None,
        );
        assert_eq!(
            FfmpegArgs::preferred_pipeline_on(Host::Windows, &plan, &m, &caps),
            Pipeline::Safe
        );
        let a = build(&plan, &m, 0.0, &caps);
        assert!(
            has_seq(&a, &["-hwaccel", HWACCEL])
                && !a.contains(&"-hwaccel_output_format".to_string())
        );
        assert_eq!(after(&a, "-vf"), "scale=1920:1080,format=nv12");
        assert_eq!(after(&a, "-c:v"), name);
        assert!(has_seq(&a, &enc_args), "{name}: {a:?}");
    }
    let mf720 = plan_of(
        encode(OutVideo::H264, 1280, 720, 8, Hdr::Sdr, false),
        AudioAction::None,
        SubAction::None,
    );
    let a = build(&mf720, &m, 0.0, &MF);
    assert_eq!(after(&a, "-vf"), "scale=1280:720,format=nv12");
    assert_eq!(after(&a, "-b:v"), "4500k");
    assert_eq!(after(&a, "-g"), "48");
}

#[test]
fn ten_bit_sources_go_to_nv12_for_h264() {
    let m = media(
        video(VideoCodec::Hevc, 1920, 1080, 10, Hdr::Sdr),
        vec![],
        vec![],
    );
    let plan = plan_of(
        encode(OutVideo::H264, 1920, 1080, 8, Hdr::Sdr, false),
        AudioAction::None,
        SubAction::None,
    );
    assert!(after(&build(&plan, &m, 0.0, &AMF), "-vf").contains("format=nv12"));
    assert!(after(&build(&plan, &m, 0.0, &NVENC), "-vf").ends_with("format=nv12"));
    assert!(
        !build(&plan, &m, 0.0, &AMF)
            .iter()
            .any(|a| a.contains("p010"))
    );
}

#[test]
fn no_usable_encoder_is_an_error() {
    let plan = plan_of(
        encode(OutVideo::H264, 1920, 1080, 8, Hdr::Sdr, false),
        AudioAction::None,
        SubAction::None,
    );
    let m = h264_media();
    assert_eq!(
        FfmpegArgs::build(&plan, &m, Path::new("a.mkv"), 0.0, &EncoderCaps::default()),
        Err(CastError::NoEncoder)
    );
    // HEVC 10-bit needs an encoder that can do it (MF has no HEVC here).
    let hdr = plan_of(
        encode(OutVideo::Hevc, 1920, 1080, 10, Hdr::Hdr10, false),
        AudioAction::None,
        SubAction::None,
    );
    assert_eq!(
        FfmpegArgs::build(&hdr, &hevc_hdr_media(), Path::new("a.mkv"), 0.0, &MF),
        Err(CastError::NoEncoder)
    );
}

#[test]
fn hdr_is_kept_as_hevc_main10() {
    let m = hevc_hdr_media();
    let plan = plan_of(
        encode(OutVideo::Hevc, 1920, 1080, 10, Hdr::Hdr10, false),
        AudioAction::Copy { track_id: 1 },
        SubAction::None,
    );
    let a = build(&plan, &m, 0.0, &AMF);
    assert_eq!(
        after(&a, "-vf"),
        "vpp_amf=w=1920:h=1080:format=p010le:scale_type=bicubic"
    );
    assert!(has_seq(&a, &["-c:v", "hevc_amf"]) && has_seq(&a, &["-profile:v", "main10"]));
    assert_eq!(after(&a, "-b:v"), "4800k", "HEVC takes 60 % of 8 Mb/s");
    assert!(
        !a.contains(&"-color_trc".to_string()),
        "the GPU frames keep their own tags"
    );
    // AMF on the safe pipeline sets the tags explicitly; the mastering display and content light level SEI
    // come from the frame side data, which survives `scale`/`format` (checked with the real encoder in
    // `core/tests/cast_transcode.rs`), so no option is needed for them.
    let safe =
        FfmpegArgs::build_with(&plan, &m, Path::new("a.mkv"), 0.0, &AMF, Pipeline::Safe).unwrap();
    assert!(
        has_seq(&safe, &["-c:v", "hevc_amf"])
            && has_seq(
                &safe,
                &["-color_primaries", "bt2020", "-color_trc", "smpte2084"]
            )
    );
    // CPU filters and NVENC: p010 as well, tags set explicitly.
    let a = build(&plan, &m, 0.0, &NVENC);
    assert!(has_seq(
        &a,
        &[
            "-color_primaries",
            "bt2020",
            "-color_trc",
            "smpte2084",
            "-colorspace",
            "bt2020nc",
            "-color_range",
            "tv"
        ]
    ));
    assert_eq!(after(&a, "-vf"), "scale=1920:1080,format=p010le");
    assert!(has_seq(&a, &["-c:v", "hevc_nvenc"]) && has_seq(&a, &["-profile:v", "main10"]));
    // HLG keeps its curve.
    let hlg = plan_of(
        encode(OutVideo::Hevc, 1920, 1080, 10, Hdr::Hlg, false),
        AudioAction::None,
        SubAction::None,
    );
    assert!(has_seq(
        &build(&hlg, &m, 0.0, &NVENC),
        &["-color_trc", "arib-std-b67"]
    ));
}

#[test]
fn hdr_to_sdr_uses_vpp_amf_on_amd_and_a_flat_conversion_elsewhere() {
    let m = hevc_hdr_media();
    let plan = plan_of(
        encode(OutVideo::H264, 1920, 1080, 8, Hdr::Sdr, true),
        AudioAction::None,
        SubAction::None,
    );
    let a = build(&plan, &m, 0.0, &AMF);
    assert_eq!(
        after(&a, "-vf"),
        "vpp_amf=w=1920:h=1080:format=nv12:scale_type=bicubic:color_profile=bt709:out_trc=bt709:out_primaries=bt709"
    );
    assert!(
        !a.contains(&"-color_trc".to_string()),
        "vpp_amf tags the frames BT.709 itself"
    );
    let a = build(&plan, &m, 0.0, &NVENC);
    assert_eq!(
        after(&a, "-vf"),
        "scale=1920:1080:out_color_matrix=bt709,format=nv12"
    );
    assert!(has_seq(&a, &["-color_trc", "bt709"]));
    // The plan tells the UI which of the two it is.
    let generic = super::super::device::DeviceProfile::from_protocol_info(
        super::super::device::tests::LG_SINK,
    );
    let p = decide(
        &m,
        &generic,
        &CastPrefs {
            quality: Quality::P1080,
            ..Default::default()
        },
        &AMF,
    )
    .unwrap();
    assert!(
        p.reasons.contains(&Reason::HdrToneMapClipped(Hdr::Hdr10)),
        "{:?}",
        p.reasons
    );
    let p = decide(&m, &generic, &CastPrefs::default(), &NVENC).unwrap();
    assert!(
        p.reasons.contains(&Reason::HdrToneMapFlat(Hdr::Hdr10)),
        "{:?}",
        p.reasons
    );
    let _ = lg();
}

// ---- burn-in --------------------------------------------------------------------------

#[test]
fn burn_in_embedded_text_subtitles_use_the_subtitle_stream_number() {
    let m = media(
        video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr),
        vec![audio(1, 1, AudioCodec::Aac, 2, true)],
        vec![
            sub(1, Some(2), SubCodec::Srt, None),
            sub(2, Some(3), SubCodec::Ass, None),
            sub(3, None, SubCodec::Srt, Some("C:\\m\\x.srt")),
        ],
    );
    let plan = plan_of(
        encode(OutVideo::H264, 1280, 720, 8, Hdr::Sdr, false),
        AudioAction::Copy { track_id: 1 },
        SubAction::BurnIn { track_id: 2 },
    );
    // Burn-in cannot use the GPU filters.
    assert_eq!(
        FfmpegArgs::preferred_pipeline_on(Host::Windows, &plan, &m, &AMF),
        Pipeline::Safe
    );
    let a = build(&plan, &m, 0.0, &AMF);
    // si is the number among the subtitle streams of the file (the second one), not its stream index.
    assert_eq!(
        after(&a, "-vf"),
        "scale=1280:720,subtitles=C\\\\:/films/a b.mkv:si=1,format=nv12"
    );
    assert_eq!(after(&a, "-c:v"), "h264_amf");
}

#[test]
fn keeping_the_style_of_embedded_ass_burns_it_in_with_the_files_own_fonts() {
    let m = media(
        video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr),
        vec![audio(1, 1, AudioCodec::Aac, 2, true)],
        vec![sub(1, Some(2), SubCodec::Ass, None)],
    );
    let prefs = CastPrefs {
        sub_track: Some(1),
        keep_sub_style: true,
        ..Default::default()
    };
    let plan = decide(&m, &lg(), &prefs, &AMF).unwrap();
    assert_eq!(
        (plan.mode, &plan.subtitles),
        (CastMode::Convert, &SubAction::BurnIn { track_id: 1 })
    );
    // The filter opens the media file itself, so libass picks up the font attachments of the MKV.
    let a = build(&plan, &m, 12.5, &AMF);
    assert_eq!(
        after(&a, "-vf"),
        "scale=1920:1080,subtitles=C\\\\:/films/a b.mkv:si=0,format=nv12"
    );
    assert_eq!(after(&a, "-c:v"), "h264_amf");
    assert!(pos(&a, "-ss") < pos(&a, "-i") && a.contains(&"-copyts".to_string()));
}

#[test]
fn burn_in_external_file_escapes_the_windows_path() {
    let m = media(
        video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr),
        vec![],
        vec![sub(
            1,
            None,
            SubCodec::Ass,
            Some("D:\\Sub titles\\it's [1], 2;x.ass"),
        )],
    );
    let plan = plan_of(
        encode(OutVideo::H264, 1920, 1080, 8, Hdr::Sdr, false),
        AudioAction::None,
        SubAction::BurnIn { track_id: 1 },
    );
    let a = build(&plan, &m, 30.0, &NVENC);
    assert_eq!(
        after(&a, "-vf"),
        "scale=1920:1080,subtitles=D\\\\:/Sub titles/it\\\\\\'s \\[1\\]\\, 2\\;x.ass,format=nv12"
    );
    // -ss before -i keeps the original timestamps (-copyts), so the subtitles stay in sync.
    assert!(pos(&a, "-ss") < pos(&a, "-i") && a.contains(&"-copyts".to_string()));
}

#[test]
fn escaping_of_filter_paths() {
    assert_eq!(
        escape_filter_path(Path::new("C:\\a\\b.ass")),
        "C\\\\:/a/b.ass"
    );
    assert_eq!(escape_filter_path(Path::new("/tmp/x.srt")), "/tmp/x.srt");
    assert_eq!(escape_filter_path(Path::new("a,b")), "a\\,b");
}

#[test]
fn burn_in_picture_subtitles_are_overlaid() {
    let m = media(
        video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr),
        vec![audio(1, 1, AudioCodec::Aac, 2, true)],
        vec![sub(1, Some(5), SubCodec::Pgs, None)],
    );
    let plan = plan_of(
        encode(OutVideo::H264, 1920, 1080, 8, Hdr::Sdr, false),
        AudioAction::Copy { track_id: 1 },
        SubAction::BurnIn { track_id: 1 },
    );
    let a = build(&plan, &m, 0.0, &AMF);
    assert!(!a.contains(&"-vf".to_string()));
    let fc = after(&a, "-filter_complex");
    assert_eq!(
        fc,
        "[0:0]scale=1920:1080[v0];[0:5][v0]scale2ref[s0][v1];[v1][s0]overlay=eof_action=pass,format=nv12[vout]"
    );
    assert!(has_seq(&a, &["-filter_complex", fc, "-map", "[vout]"]));
    assert!(has_seq(&a, &["-map", "0:1", "-c:a", "copy"]));
}

// ---- estimate -------------------------------------------------------------------------

#[test]
fn video_bitrates_by_height() {
    assert_eq!(video_bitrate(OutVideo::H264, 720), 4_500_000);
    assert_eq!(video_bitrate(OutVideo::H264, 1080), 8_000_000);
    assert_eq!(video_bitrate(OutVideo::H264, 2160), 20_000_000);
    assert_eq!(video_bitrate(OutVideo::H264, 480), 3_000_000);
    assert_eq!(video_bitrate(OutVideo::Hevc, 2160), 12_000_000);
    assert_eq!(video_bitrate(OutVideo::Hevc, 1080), 4_800_000);
}

#[test]
fn estimates_are_above_the_real_stream() {
    // Convert 1080p H.264: 8 Mb/s video + 192 kb/s audio is 1.024 MB/s of payload for 100 s; with the
    // measured 5 % of encoder overshoot and 8 % of TS packaging the stream stays under the estimate.
    let m = h264_media();
    let conv = plan_of(
        encode(OutVideo::H264, 1920, 1080, 8, Hdr::Sdr, false),
        AudioAction::Encode {
            track_id: 1,
            codec: OutAudio::Aac,
            channels: 2,
        },
        SubAction::None,
    );
    let est = estimate_len(&conv, &m, 5_000_000_000);
    let payload = 100.0 * (8_000_000.0 + 192_000.0) / 8.0;
    assert!(est as f64 >= payload * 1.05 * 1.08, "{est}");
    assert!(est as f64 <= payload * 1.2, "not absurdly high: {est}");
    // The estimate does not depend on the file size when the video is re-encoded.
    assert_eq!(est, estimate_len(&conv, &m, 1));
    // Remux: the file size plus the re-encoded audio, plus 8 %.
    let remux = plan_of(
        VideoAction::Copy,
        AudioAction::Encode {
            track_id: 1,
            codec: OutAudio::Aac,
            channels: 2,
        },
        SubAction::None,
    );
    let est = estimate_len(&remux, &m, 100_000_000);
    assert_eq!(
        est,
        ((100_000_000.0_f64 + 100.0 * 192_000.0 / 8.0) * 1.08).ceil() as u64
    );
    // Copied audio is part of the file size already.
    let copy = plan_of(
        VideoAction::Copy,
        AudioAction::Copy { track_id: 1 },
        SubAction::None,
    );
    assert_eq!(estimate_len(&copy, &m, 100_000_000), 108_000_000);
    // Unknown file size or duration still gives something above any real stream.
    assert!(estimate_len(&copy, &m, 0) >= (100.0 * 25_000_000.0 / 8.0) as u64);
    let mut no_duration = m.clone();
    no_duration.duration = None;
    assert!(estimate_len(&conv, &no_duration, 0) as f64 >= 3.0 * 3600.0 * 1_024_000.0);
    // Audio only.
    let music = CastMedia {
        container: Container::Ogg,
        duration: Some(200.0),
        video: None,
        audio: vec![audio(1, 0, AudioCodec::Opus, 2, true)],
        subtitles: vec![],
    };
    let aac = plan_of(
        VideoAction::Copy,
        AudioAction::Encode {
            track_id: 1,
            codec: OutAudio::Aac,
            channels: 2,
        },
        SubAction::None,
    );
    assert_eq!(
        estimate_len(&aac, &music, 1_000_000),
        (200.0_f64 * 24_000.0 * 1.08).ceil() as u64
    );
}

// ---- probe ----------------------------------------------------------------------------

const ENCODERS: &str = "Encoders:
 V..... = Video
 A..... = Audio
 ------
 V....D h264_amf             AMD AMF H.264 Encoder (codec h264)
 V....D h264_mf              H264 via MediaFoundation (codec h264)
 V....D h264_nvenc           NVIDIA NVENC H.264 encoder (codec h264)
 V....D hevc_amf             AMD AMF HEVC encoder (codec hevc)
 V....D hevc_mf              HEVC via MediaFoundation (codec hevc)
 A....D aac                  AAC (Advanced Audio Coding)
 S..... srt                  SubRip subtitle
";

#[test]
fn encoder_list_parsing() {
    let names = parse_encoder_list(ENCODERS);
    assert_eq!(names.len(), 7, "{names:?}");
    for n in ["h264_amf", "hevc_mf", "aac", "srt"] {
        assert!(names.contains(n), "{n}");
    }
    assert!(!names.contains("Encoders:") && !names.contains("="));
    assert!(parse_encoder_list("").is_empty());
}

#[test]
fn probe_cases_cover_the_encoders_of_the_build() {
    let cases = probe_cases(&parse_encoder_list(ENCODERS));
    // h264: amf, nvenc, mf; hevc: amf and mf, each also in 10-bit; no hevc_nvenc in this list.
    assert_eq!(cases.len(), 3 + 2 * 2);
    assert!(cases.contains(&ProbeCase {
        encoder: HwEncoder::Amf,
        codec: OutVideo::Hevc,
        ten_bit: true
    }));
    assert!(
        !cases
            .iter()
            .any(|c| c.encoder == HwEncoder::Nvenc && c.codec == OutVideo::Hevc)
    );
    assert!(probe_cases(&HashSet::new()).is_empty());
}

#[test]
fn windows_does_not_probe_the_software_encoders() {
    let list = " V....D libx264              libx264 H.264 (codec h264)
 V....D libopenh264          OpenH264 H.264 (codec h264)
 V....D h264_amf             AMD AMF H.264 Encoder (codec h264)
";
    let available = parse_encoder_list(list);
    assert_eq!(
        probe_cases_on(Host::Windows, &available),
        vec![ProbeCase {
            encoder: HwEncoder::Amf,
            codec: OutVideo::H264,
            ten_bit: false
        }]
    );
    let linux = probe_cases_on(Host::Linux, &available);
    assert!(
        linux.iter().any(|c| c.encoder == HwEncoder::Libx264)
            && linux.iter().any(|c| c.encoder == HwEncoder::OpenH264)
    );
}

#[test]
fn probe_command_lines() {
    let a = probe_args(ProbeCase {
        encoder: HwEncoder::Amf,
        codec: OutVideo::H264,
        ten_bit: false,
    });
    assert!(
        a.iter()
            .any(|x| x == "color=c=black:s=256x144:r=25:d=0.2,format=nv12[v]")
    );
    assert!(has_seq(
        &a,
        &["-map", "[v]", "-c:v", "h264_amf", "-f", "mpegts", "pipe:1"]
    ));
    let b = probe_args(ProbeCase {
        encoder: HwEncoder::Nvenc,
        codec: OutVideo::Hevc,
        ten_bit: true,
    });
    assert!(b.iter().any(|x| x.ends_with("format=p010le[v]")));
    assert!(has_seq(&b, &["-c:v", "hevc_nvenc", "-profile:v", "main10"]));
}

#[test]
fn caps_from_probe_results() {
    let case = |encoder, codec, ten_bit| ProbeCase {
        encoder,
        codec,
        ten_bit,
    };
    let results = [
        (case(HwEncoder::Amf, OutVideo::H264, false), true),
        (case(HwEncoder::Amf, OutVideo::Hevc, false), true),
        (case(HwEncoder::Amf, OutVideo::Hevc, true), true),
        (case(HwEncoder::Nvenc, OutVideo::H264, false), false),
        (
            case(HwEncoder::MediaFoundation, OutVideo::H264, false),
            true,
        ),
        (
            case(HwEncoder::MediaFoundation, OutVideo::Hevc, false),
            false,
        ),
        (case(HwEncoder::MediaFoundation, OutVideo::Hevc, true), true),
    ];
    let caps = caps_from_results(&results);
    assert_eq!(caps.amf, HwSupport::FULL);
    assert_eq!(caps.nvenc, HwSupport::NONE);
    assert_eq!(
        caps.mf,
        HwSupport::H264_ONLY,
        "10-bit without 8-bit HEVC does not count"
    );
    assert!((caps.h264, caps.hevc, caps.hevc_10bit) == (true, true, true));
    assert_eq!(caps.best(OutVideo::H264, false), Some(HwEncoder::Amf));
    assert_eq!(caps.best(OutVideo::Hevc, true), Some(HwEncoder::Amf));
    assert_eq!(caps_from_results(&[]), EncoderCaps::default());
    let nv = caps_from_results(&[
        (case(HwEncoder::Nvenc, OutVideo::H264, false), true),
        (
            case(HwEncoder::MediaFoundation, OutVideo::H264, false),
            true,
        ),
    ]);
    assert_eq!(
        nv.best(OutVideo::H264, false),
        Some(HwEncoder::Nvenc),
        "NVENC before Media Foundation"
    );
    assert_eq!(nv.best(OutVideo::Hevc, false), None);
}

#[test]
fn convert_videotoolbox_uses_cpu_filters_and_its_own_encoder_options() {
    let vt = EncoderCaps::with_videotoolbox(
        HwSupport::NONE,
        HwSupport::NONE,
        HwSupport::NONE,
        HwSupport::FULL,
    );
    let m = media(
        video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr),
        vec![audio(1, 1, AudioCodec::Aac, 2, true)],
        vec![],
    );
    let plan = plan_of(
        encode(OutVideo::H264, 1920, 1080, 8, Hdr::Sdr, false),
        AudioAction::Copy { track_id: 1 },
        SubAction::None,
    );
    assert_eq!(
        FfmpegArgs::preferred_pipeline(&plan, &m, &vt),
        Pipeline::Safe
    );
    let a = build(&plan, &m, 0.0, &vt);
    assert_eq!(after(&a, "-vf"), "scale=1920:1080,format=nv12");
    assert!(
        has_seq(
            &a,
            &[
                "-c:v",
                "h264_videotoolbox",
                "-b:v",
                "8000k",
                "-maxrate",
                "8000k",
                "-bufsize",
                "16000k",
                "-g",
                "48",
                "-bf",
                "0",
                "-realtime",
                "1",
                "-allow_sw",
                "0"
            ]
        ),
        "{a:?}"
    );
    let hdr = media(
        video(VideoCodec::Hevc, 3840, 2160, 10, Hdr::Hdr10),
        vec![],
        vec![],
    );
    let plan = plan_of(
        encode(OutVideo::Hevc, 1920, 1080, 10, Hdr::Hdr10, false),
        AudioAction::None,
        SubAction::None,
    );
    let a = build(&plan, &hdr, 0.0, &vt);
    assert!(
        has_seq(&a, &["-c:v", "hevc_videotoolbox"]) && has_seq(&a, &["-profile:v", "main10"]),
        "{a:?}"
    );
}

#[test]
fn videotoolbox_is_probed_and_counted_in_the_caps() {
    let list = " V....D h264_videotoolbox    VideoToolbox H.264 Encoder (codec h264)\n V....D hevc_videotoolbox    VideoToolbox H.265 Encoder (codec hevc)\n V....D prores_videotoolbox  ProRes\n";
    let cases = probe_cases(&parse_encoder_list(list));
    assert_eq!(cases.len(), 3, "h264, hevc and hevc 10-bit");
    assert!(cases.iter().all(|c| c.encoder == HwEncoder::VideoToolbox));
    let results: Vec<(ProbeCase, bool)> = cases.iter().map(|c| (*c, true)).collect();
    let caps = caps_from_results(&results);
    assert_eq!(caps.vt, HwSupport::FULL);
    assert_eq!(
        caps.best(OutVideo::Hevc, true),
        Some(HwEncoder::VideoToolbox)
    );
    assert!(caps.h264 && caps.hevc && caps.hevc_10bit);
    assert_eq!(caps.amf, HwSupport::NONE);
}

#[test]
fn gop_is_two_seconds() {
    assert_eq!(gop_for(Some(24.0)), 48);
    assert_eq!(gop_for(Some(29.97)), 60);
    assert_eq!(gop_for(Some(60.0)), 120);
    assert_eq!(gop_for(None), 60);
}

// ---- Linux encoders -------------------------------------------------------------------

const VAAPI: EncoderCaps = EncoderCaps::linux(HwSupport::FULL, HwSupport::NONE, HwSupport::NONE);
const X264: EncoderCaps =
    EncoderCaps::linux(HwSupport::NONE, HwSupport::H264_ONLY, HwSupport::NONE);
const OPENH264: EncoderCaps =
    EncoderCaps::linux(HwSupport::NONE, HwSupport::NONE, HwSupport::H264_ONLY);

#[test]
fn vaapi_keeps_decoding_scaling_and_encoding_on_the_gpu() {
    let m = media(
        video(VideoCodec::Hevc, 3840, 2160, 8, Hdr::Sdr),
        vec![audio(1, 1, AudioCodec::Aac, 2, true)],
        vec![],
    );
    let plan = plan_of(
        encode(OutVideo::H264, 1920, 1080, 8, Hdr::Sdr, false),
        AudioAction::Copy { track_id: 1 },
        SubAction::None,
    );
    assert_eq!(
        FfmpegArgs::preferred_pipeline_on(Host::Linux, &plan, &m, &VAAPI),
        Pipeline::Gpu
    );
    let a = build_on(Host::Linux, &plan, &m, 30.0, &VAAPI);
    assert!(
        has_seq(
            &a,
            &[
                "-init_hw_device",
                "vaapi=va",
                "-filter_hw_device",
                "va",
                "-hwaccel",
                "vaapi",
                "-hwaccel_device",
                "va",
                "-hwaccel_output_format",
                "vaapi"
            ]
        ),
        "{a:?}"
    );
    assert!(pos(&a, "-hwaccel") < pos(&a, "-ss") && pos(&a, "-ss") < pos(&a, "-i"));
    assert!(!a.iter().any(|x| x.contains("d3d11")));
    assert_eq!(after(&a, "-vf"), "scale_vaapi=w=1920:h=1080:format=nv12");
    assert!(
        has_seq(
            &a,
            &[
                "-c:v",
                "h264_vaapi",
                "-rc_mode",
                "CBR",
                "-b:v",
                "8000k",
                "-maxrate",
                "8000k",
                "-bufsize",
                "16000k",
                "-g",
                "48",
                "-bf",
                "0"
            ]
        ),
        "{a:?}"
    );
}

#[test]
fn vaapi_safe_pipeline_uploads_the_cpu_frames() {
    let m = media(
        video(VideoCodec::Mpeg2, 1920, 1080, 8, Hdr::Sdr),
        vec![],
        vec![sub(1, None, SubCodec::Srt, Some("/home/u/a.srt"))],
    );
    // MPEG-2 is not decoded on the GPU pipeline; burn-in needs the CPU anyway.
    let plan = plan_of(
        encode(OutVideo::H264, 1920, 1080, 8, Hdr::Sdr, false),
        AudioAction::None,
        SubAction::BurnIn { track_id: 1 },
    );
    assert_eq!(
        FfmpegArgs::preferred_pipeline_on(Host::Linux, &plan, &m, &VAAPI),
        Pipeline::Safe
    );
    let a = build_on(Host::Linux, &plan, &m, 0.0, &VAAPI);
    assert!(
        has_seq(&a, &["-hwaccel", "vaapi", "-hwaccel_device", "va"])
            && !a.contains(&"-hwaccel_output_format".to_string())
    );
    assert_eq!(
        after(&a, "-vf"),
        "scale=1920:1080,subtitles=/home/u/a.srt,format=nv12,hwupload"
    );
    assert_eq!(after(&a, "-c:v"), "h264_vaapi");
}

#[test]
fn vaapi_hdr_tone_maps_on_the_gpu_or_keeps_hevc_main10() {
    let m = media(
        video(VideoCodec::Hevc, 3840, 2160, 10, Hdr::Hdr10),
        vec![],
        vec![],
    );
    let sdr = plan_of(
        encode(OutVideo::H264, 1920, 1080, 8, Hdr::Sdr, true),
        AudioAction::None,
        SubAction::None,
    );
    let a = build_on(Host::Linux, &sdr, &m, 0.0, &VAAPI);
    assert_eq!(
        after(&a, "-vf"),
        "tonemap_vaapi=format=nv12:t=bt709:m=bt709:p=bt709,scale_vaapi=w=1920:h=1080:format=nv12"
    );
    assert!(
        !a.contains(&"-color_trc".to_string()),
        "the GPU frames carry their tags"
    );
    // The safe pipeline (when the driver has no tone mapping) only converts the matrix, then uploads.
    let safe = FfmpegArgs::build_on(
        Host::Linux,
        &sdr,
        &m,
        Path::new("/a.mkv"),
        0.0,
        &VAAPI,
        Pipeline::Safe,
    )
    .unwrap();
    assert_eq!(
        after(&safe, "-vf"),
        "scale=1920:1080:out_color_matrix=bt709,format=nv12,hwupload"
    );
    let hdr = plan_of(
        encode(OutVideo::Hevc, 3840, 2160, 10, Hdr::Hdr10, false),
        AudioAction::None,
        SubAction::None,
    );
    let b = build_on(Host::Linux, &hdr, &m, 0.0, &VAAPI);
    assert_eq!(after(&b, "-vf"), "scale_vaapi=w=3840:h=2160:format=p010le");
    assert!(has_seq(&b, &["-c:v", "hevc_vaapi"]) && has_seq(&b, &["-profile:v", "main10"]));
}

#[test]
fn software_encoders_decode_on_the_cpu_and_take_yuv420p() {
    let m = media(
        video(VideoCodec::Vc1, 1920, 1080, 8, Hdr::Sdr),
        vec![audio(1, 1, AudioCodec::Aac, 2, true)],
        vec![],
    );
    let plan = plan_of(
        encode(OutVideo::H264, 1280, 720, 8, Hdr::Sdr, false),
        AudioAction::Copy { track_id: 1 },
        SubAction::None,
    );
    for (caps, enc_args) in [
        (
            X264,
            vec![
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-tune",
                "zerolatency",
                "-b:v",
                "4500k",
                "-maxrate",
                "4500k",
                "-bufsize",
                "9000k",
                "-g",
                "48",
                "-bf",
                "0",
            ],
        ),
        (
            OPENH264,
            vec![
                "-c:v",
                "libopenh264",
                "-rc_mode",
                "bitrate",
                "-b:v",
                "4500k",
                "-maxrate",
                "4500k",
                "-g",
                "48",
            ],
        ),
    ] {
        assert_eq!(
            FfmpegArgs::preferred_pipeline_on(Host::Linux, &plan, &m, &caps),
            Pipeline::Safe
        );
        let a = build_on(Host::Linux, &plan, &m, 0.0, &caps);
        assert!(!a.contains(&"-hwaccel".to_string()), "{a:?}");
        assert_eq!(after(&a, "-vf"), "scale=1280:720,format=yuv420p");
        assert!(has_seq(&a, &enc_args), "{a:?}");
    }
}

#[test]
fn nvenc_on_linux_decodes_with_whatever_works_and_amf_stays_safe() {
    let m = media(
        video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr),
        vec![],
        vec![],
    );
    let plan = plan_of(
        encode(OutVideo::H264, 1920, 1080, 8, Hdr::Sdr, false),
        AudioAction::None,
        SubAction::None,
    );
    let a = build_on(Host::Linux, &plan, &m, 0.0, &NVENC);
    assert!(has_seq(&a, &["-hwaccel", "auto"]) && !a.iter().any(|x| x.contains("d3d11")));
    assert_eq!(after(&a, "-vf"), "scale=1920:1080,format=nv12");
    assert_eq!(
        FfmpegArgs::preferred_pipeline_on(Host::Linux, &plan, &m, &AMF),
        Pipeline::Safe
    );
    // On Windows a VA-API encoder never exists; were it there, it would not change the D3D11 decoding.
    assert_eq!(
        FfmpegArgs::preferred_pipeline_on(Host::Windows, &plan, &m, &VAAPI),
        Pipeline::Safe
    );
}

#[test]
fn linux_encoders_are_probed_and_preferred_after_the_gpu_ones() {
    let list = " V....D libx264              libx264 H.264 (codec h264)
 V....D libx265              libx265 H.265 / HEVC (codec hevc)
 V....D libopenh264          OpenH264 H.264 (codec h264)
 V....D h264_nvenc           NVIDIA NVENC H.264 encoder (codec h264)
 V....D h264_vaapi           H.264/AVC (VAAPI) (codec h264)
 V....D hevc_vaapi           H.265/HEVC (VAAPI) (codec hevc)
";
    let cases = probe_cases_on(Host::Linux, &parse_encoder_list(list));
    // nvenc h264; vaapi h264, hevc and hevc 10-bit; x264 and openh264 h264 only.
    assert_eq!(cases.len(), 1 + 3 + 2, "{cases:?}");
    assert!(
        !cases
            .iter()
            .any(|c| c.encoder.is_software() && c.codec == OutVideo::Hevc)
    );
    let v = probe_args(ProbeCase {
        encoder: HwEncoder::Vaapi,
        codec: OutVideo::Hevc,
        ten_bit: true,
    });
    assert!(has_seq(
        &v,
        &[
            "-init_hw_device",
            "vaapi=va",
            "-filter_hw_device",
            "va",
            "-filter_complex"
        ]
    ));
    assert!(v.iter().any(|x| x.ends_with("format=p010le,hwupload[v]")));
    assert!(has_seq(&v, &["-c:v", "hevc_vaapi", "-profile:v", "main10"]));
    let x = probe_args(ProbeCase {
        encoder: HwEncoder::Libx264,
        codec: OutVideo::H264,
        ten_bit: false,
    });
    assert!(
        x.iter().any(|a| a.ends_with("format=yuv420p[v]"))
            && !x.contains(&"-init_hw_device".to_string())
    );
    let case = |encoder, codec, ten_bit| {
        (
            ProbeCase {
                encoder,
                codec,
                ten_bit,
            },
            true,
        )
    };
    let caps = caps_from_results(&[
        case(HwEncoder::Libx264, OutVideo::H264, false),
        case(HwEncoder::OpenH264, OutVideo::H264, false),
        case(HwEncoder::Vaapi, OutVideo::H264, false),
    ]);
    assert_eq!(caps.best(OutVideo::H264, false), Some(HwEncoder::Vaapi));
    assert_eq!(
        (caps.vaapi, caps.x264, caps.openh264),
        (
            HwSupport::H264_ONLY,
            HwSupport::H264_ONLY,
            HwSupport::H264_ONLY
        )
    );
    assert!(!caps.hevc);
    let soft = caps_from_results(&[
        case(HwEncoder::Libx264, OutVideo::H264, false),
        case(HwEncoder::OpenH264, OutVideo::H264, false),
    ]);
    assert_eq!(
        soft.best(OutVideo::H264, false),
        Some(HwEncoder::Libx264),
        "x264 before OpenH264"
    );
    assert_eq!(soft.best(OutVideo::Hevc, false), None);
    // The Windows caps are built as before.
    assert_eq!(
        EncoderCaps::new(HwSupport::FULL, HwSupport::NONE, HwSupport::NONE),
        EncoderCaps::default().with(HwEncoder::Amf, HwSupport::FULL)
    );
}
