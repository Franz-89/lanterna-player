//! Integration tests of the live MPEG-TS source with the real `ffmpeg.exe` (skipped when it or the samples
//! are missing). The conversion tests need an H.264 encoder (a hardware one, or on Linux libx264/libopenh264)
//! and are skipped without one.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lanterna_core::cast::{
    AudioAction, AudioCodec, AudioStream, CastMedia, CastMode, CastPlan, CastPrefs, Container,
    DeviceProfile, EncoderCaps, FfmpegSource, Hdr, OutAudio, SubAction, SubCodec, SubtitleStream,
    VideoAction, VideoCodec, VideoStream, decide, estimate_len,
};
use lanterna_core::cast::{HwEncoder, LiveSource, Reason};

mod common;
use common::assert_ts_sync;
use common::paths::sample;

fn ffmpeg() -> PathBuf {
    #[cfg(windows)]
    {
        common::paths::repo_root()
            .join("vendor")
            .join("libmpv")
            .join("ffmpeg.exe")
    }
    // On Linux there is no bundled ffmpeg: use the one on PATH. On a Mac these tests skip themselves:
    // the app ships its own ffmpeg and Homebrew's differs in the subtitle and HDR output they check.
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        std::env::var_os("PATH")
            .and_then(|p| {
                std::env::split_paths(&p)
                    .map(|d| d.join("ffmpeg"))
                    .find(|c| c.is_file())
            })
            .unwrap_or_else(|| PathBuf::from("ffmpeg"))
    }
    #[cfg(target_os = "macos")]
    {
        PathBuf::from("ffmpeg-not-used-on-macos")
    }
}

/// The tools and the sample, or a message saying why the test is skipped.
fn needs(sample_name: &str) -> Option<PathBuf> {
    let file = sample(sample_name, false);
    if !ffmpeg().is_file() || !file.is_file() {
        eprintln!(
            "SKIPPED: {} or {} is missing",
            ffmpeg().display(),
            file.display()
        );
        return None;
    }
    Some(file)
}

fn caps_or_skip() -> Option<EncoderCaps> {
    let caps = EncoderCaps::probe(&ffmpeg());
    if !caps.h264 {
        eprintln!("SKIPPED: no H.264 encoder on this PC ({caps:?})");
        return None;
    }
    Some(caps)
}

fn h264_media() -> CastMedia {
    CastMedia {
        container: Container::Mp4,
        duration: Some(30.0),
        video: Some(VideoStream {
            ff_index: Some(0),
            codec: VideoCodec::H264,
            profile: None,
            bit_depth: 8,
            width: 1920,
            height: 1080,
            fps: Some(30.0),
            hdr: Hdr::Sdr,
        }),
        audio: vec![AudioStream {
            id: 1,
            ff_index: Some(1),
            codec: AudioCodec::Aac,
            channels: 1,
            default: true,
        }],
        subtitles: vec![],
    }
}

fn hevc_media() -> CastMedia {
    CastMedia {
        container: Container::Mp4,
        duration: Some(15.0),
        video: Some(VideoStream {
            ff_index: Some(0),
            codec: VideoCodec::Hevc,
            profile: None,
            bit_depth: 10,
            width: 3840,
            height: 2160,
            fps: Some(24.0),
            hdr: Hdr::Hdr10,
        }),
        audio: vec![],
        subtitles: vec![],
    }
}

fn remux_plan() -> CastPlan {
    CastPlan {
        mode: CastMode::Remux,
        video: VideoAction::Copy,
        audio: AudioAction::Encode {
            track_id: 1,
            codec: OutAudio::Aac,
            channels: 2,
        },
        subtitles: SubAction::None,
        container: Container::MpegTs,
        reasons: vec![],
    }
}

/// A TV that takes MP4 H.264 only: HEVC 4K HDR has to be converted.
fn convert_plan(media: &CastMedia, caps: &EncoderCaps, prefs: &CastPrefs) -> CastPlan {
    let device = DeviceProfile::from_protocol_info("http-get:*:video/mp4:*,http-get:*:audio/mp4:*");
    let plan = decide(media, &device, prefs, caps).expect("a plan");
    assert_eq!(plan.mode, CastMode::Convert, "{plan:?}");
    plan
}

/// PTS (seconds) of the first video PES packet.
fn first_video_pts(data: &[u8]) -> Option<f64> {
    for p in data.as_chunks::<188>().0 {
        let payload_start = p[1] & 0x40 != 0;
        let afc = (p[3] >> 4) & 3;
        if !payload_start || afc & 1 == 0 {
            continue;
        }
        let at = if afc & 2 != 0 { 5 + p[4] as usize } else { 4 };
        let pes = p.get(at..)?;
        if pes.len() < 14
            || pes[..3] != [0, 0, 1]
            || !(0xE0..=0xEF).contains(&pes[3])
            || pes[7] & 0x80 == 0
        {
            continue;
        }
        let b = &pes[9..14];
        let pts = (u64::from(b[0] >> 1) & 7) << 30
            | u64::from(b[1]) << 22
            | u64::from(b[2] >> 1) << 15
            | u64::from(b[3]) << 7
            | u64::from(b[4] >> 1);
        return Some(pts as f64 / 90_000.0);
    }
    None
}

struct Run {
    data: Vec<u8>,
    first_byte: Duration,
    total: Duration,
}

/// Opens the source at `start` and reads it to the end (at most `limit` bytes).
fn run(source: &FfmpegSource, start: f64, limit: usize) -> Run {
    let t = Instant::now();
    let mut reader = source.open(start).expect("open");
    let first_byte = t.elapsed();
    let mut data = Vec::new();
    let mut buf = vec![0u8; 256 * 1024];
    while data.len() < limit {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => data.extend_from_slice(&buf[..n]),
            Err(e) => panic!("read failed: {e}"),
        }
    }
    Run {
        data,
        first_byte,
        total: t.elapsed(),
    }
}

#[cfg(windows)]
fn process_alive(pid: u32) -> bool {
    let out = std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
        .output()
        .expect("tasklist");
    String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
}

fn source(plan: &CastPlan, media: &CastMedia, file: &Path, caps: EncoderCaps) -> FfmpegSource {
    FfmpegSource::new(ffmpeg(), file, plan.clone(), media.clone(), caps)
}

#[test]
fn remux_h264_from_the_start_and_from_the_middle() {
    let Some(file) = needs("h264-1080p.mp4") else {
        return;
    };
    let (plan, media) = (remux_plan(), h264_media());
    let src = source(&plan, &media, &file, EncoderCaps::default());
    let estimate = estimate_len(&plan, &media, std::fs::metadata(&file).unwrap().len());

    let whole = run(&src, 0.0, usize::MAX);
    assert_ts_sync(&whole.data, 1);
    assert!(
        whole.data.len() as u64 <= estimate,
        "{} bytes of stream, {estimate} announced",
        whole.data.len()
    );
    let pts = first_video_pts(&whole.data).expect("a video PES packet");
    assert!(pts < 2.5, "starts near 0, not at {pts}");
    println!(
        "remux 0 s: first byte {:?}, {} s of video in {:?} ({:.0}x), {} bytes of {estimate} announced ({:.1}%)",
        whole.first_byte,
        30,
        whole.total,
        30.0 / whole.total.as_secs_f64(),
        whole.data.len(),
        100.0 * whole.data.len() as f64 / estimate as f64
    );

    let mid = run(&src, 15.0, usize::MAX);
    assert_ts_sync(&mid.data, 1);
    assert!(mid.data.len() as u64 <= estimate);
    assert!(
        mid.data.len() < whole.data.len() * 3 / 4,
        "about half of the stream"
    );
    let pts = first_video_pts(&mid.data).expect("a video PES packet");
    // Copied video restarts on the keyframe at or before the requested time (this sample has one every 8.3 s),
    // with the original timestamps: the TV shows that time, not the requested one.
    assert!(
        (5.0..=15.5).contains(&pts),
        "-ss 15 -copyts: first video PTS {pts}"
    );
    println!(
        "remux 15 s: first byte {:?}, first PTS {pts:.2}",
        mid.first_byte
    );
}

#[test]
fn dropping_the_reader_kills_ffmpeg() {
    let Some(file) = needs("h264-1080p.mp4") else {
        return;
    };
    let (plan, media) = (remux_plan(), h264_media());
    let src = source(&plan, &media, &file, EncoderCaps::default());
    let mut reader = src.open(0.0).unwrap();
    let pid = src.last_pid();
    assert!(pid != 0);
    // Read a little and stop: ffmpeg is now blocked writing into a full pipe.
    let mut buf = [0u8; 4096];
    reader.read_exact(&mut buf).unwrap();
    #[cfg(windows)]
    assert!(
        process_alive(pid),
        "ffmpeg should be running while the reader is open"
    );
    let t = Instant::now();
    drop(reader);
    #[cfg(windows)]
    {
        assert!(
            !process_alive(pid),
            "ffmpeg is still running after the reader was dropped"
        );
    }
    assert!(
        t.elapsed() < Duration::from_secs(2),
        "dropping must not wait for the stream"
    );
}

#[test]
fn convert_hevc_hdr_4k_to_1080p_from_the_start_and_from_the_middle() {
    let Some(file) = needs("hevc10-hdr10-2160p.mp4") else {
        return;
    };
    let Some(caps) = caps_or_skip() else { return };
    let media = hevc_media();
    let plan = convert_plan(&media, &caps, &CastPrefs::default());
    println!("plan: {plan:?}");
    assert!(
        plan.reasons
            .iter()
            .any(|r| matches!(r, Reason::HdrToneMapClipped(_) | Reason::HdrToneMapFlat(_))),
        "{:?}",
        plan.reasons
    );
    let estimate = estimate_len(&plan, &media, std::fs::metadata(&file).unwrap().len());
    let opened = Arc::new(Mutex::new(Vec::new()));
    let seen = opened.clone();
    let src = source(&plan, &media, &file, caps)
        .on_open(move |info| seen.lock().unwrap().push(info.clone()));

    let whole = run(&src, 0.0, usize::MAX);
    assert_ts_sync(&whole.data, 1);
    assert!(
        whole.data.len() as u64 <= estimate,
        "{} bytes of stream, {estimate} announced",
        whole.data.len()
    );
    let pts = first_video_pts(&whole.data).expect("a video PES packet");
    assert!(pts < 2.5, "{pts}");
    println!(
        "convert 0 s ({:?}): first byte {:?}, 15 s of video in {:?} ({:.1}x), {} bytes of {estimate} announced ({:.1}%)",
        opened.lock().unwrap()[0].pipeline,
        whole.first_byte,
        whole.total,
        15.0 / whole.total.as_secs_f64(),
        whole.data.len(),
        100.0 * whole.data.len() as f64 / estimate as f64
    );

    let mid = run(&src, 7.0, usize::MAX);
    assert_ts_sync(&mid.data, 1);
    assert!(mid.data.len() as u64 <= estimate);
    let pts = first_video_pts(&mid.data).expect("a video PES packet");
    assert!(
        (6.5..=8.5).contains(&pts),
        "-ss 7 -copyts: first video PTS {pts}"
    );
    assert!(mid.data.len() < whole.data.len() * 3 / 4);
    println!(
        "convert 7 s: first byte {:?}, first PTS {pts:.2}",
        mid.first_byte
    );
    let log = opened.lock().unwrap();
    for info in log.iter() {
        println!(
            "opened {:?} at {}: {}",
            info.pipeline, info.start, info.command_line
        );
    }
    assert!(
        log.iter()
            .any(|i| i.start == 7.0 && i.command_line.contains("-ss 7.000"))
    );
}

#[test]
fn a_failing_ffmpeg_gives_a_clean_error_after_trying_both_pipelines() {
    // A wrong stream index makes ffmpeg fail at once, with the GPU pipeline and then with the safe one: the
    // source reports the ffmpeg message (no hang, no leftover process) instead of serving nothing silently.
    let Some(file) = needs("h264-1080p.mp4") else {
        return;
    };
    let Some(caps) = caps_or_skip() else { return };
    let mut media = h264_media();
    media.video.as_mut().unwrap().ff_index = Some(7); // no such stream
    let plan = CastPlan {
        mode: CastMode::Convert,
        video: VideoAction::Encode {
            codec: lanterna_core::cast::OutVideo::H264,
            width: 1280,
            height: 720,
            bit_depth: 8,
            hdr_out: Hdr::Sdr,
            tonemap: false,
        },
        audio: AudioAction::None,
        subtitles: SubAction::None,
        container: Container::MpegTs,
        reasons: vec![],
    };
    let src = source(&plan, &media, &file, caps);
    let err = match src.open(0.0) {
        Ok(_) => panic!("a wrong stream index cannot produce a stream"),
        Err(e) => e,
    };
    assert!(err.to_string().contains("ffmpeg"), "{err}");
}

#[test]
fn burn_in_text_subtitles_embedded_and_external_with_a_difficult_path() {
    let Some(file) = needs("multi-audio-subs.mkv") else {
        return;
    };
    let Some(caps) = caps_or_skip() else { return };
    let ass = sample("subs.ass", false);
    if !ass.is_file() {
        eprintln!("SKIPPED: {} missing", ass.display());
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    // Space, comma, apostrophe, brackets and semicolon: all special for the filter parser.
    let odd = dir.path().join("a b, it's [1]; x.ass");
    std::fs::write(&odd, std::fs::read(&ass).unwrap()).unwrap();
    let media = |sub: SubtitleStream| CastMedia {
        container: Container::Matroska,
        duration: Some(20.0),
        video: Some(VideoStream {
            ff_index: Some(0),
            codec: VideoCodec::H264,
            profile: None,
            bit_depth: 8,
            width: 1280,
            height: 720,
            fps: Some(25.0),
            hdr: Hdr::Sdr,
        }),
        audio: vec![AudioStream {
            id: 1,
            ff_index: Some(1),
            codec: AudioCodec::Aac,
            channels: 1,
            default: true,
        }],
        subtitles: vec![sub],
    };
    let embedded = SubtitleStream {
        id: 1,
        ff_index: Some(3),
        codec: SubCodec::Ass,
        external: false,
        external_path: None,
        default: true,
    };
    let external = SubtitleStream {
        id: 2,
        ff_index: None,
        codec: SubCodec::Ass,
        external: true,
        external_path: Some(odd),
        default: false,
    };
    let device = DeviceProfile::from_protocol_info("http-get:*:video/mp4:*,http-get:*:audio/mp4:*");
    for (name, sub) in [("embedded", embedded), ("external", external)] {
        let m = media(sub.clone());
        let prefs = CastPrefs {
            sub_track: Some(sub.id),
            ..Default::default()
        };
        // A TV with no subtitle route at all: they are burnt in.
        let mut dev = device.clone();
        dev.external_srt = false;
        dev.embedded_text_subs = false;
        let plan = decide(&m, &dev, &prefs, &caps).unwrap();
        assert_eq!(
            plan.subtitles,
            SubAction::BurnIn { track_id: sub.id },
            "{name}"
        );
        let src = source(&plan, &m, &file, caps);
        let r = run(&src, 6.5, 3_000_000);
        assert_ts_sync(&r.data, 1);
        let pts = first_video_pts(&r.data).expect("video");
        assert!((6.0..=7.5).contains(&pts), "{name}: first PTS {pts}");
        println!(
            "burn-in {name}: {} bytes, first byte {:?}, first PTS {pts:.2}",
            r.data.len(),
            r.first_byte
        );
    }
}

#[test]
fn keeping_the_subtitle_style_burns_embedded_ass_in_for_a_tv_that_would_get_srt() {
    let Some(file) = needs("multi-audio-subs.mkv") else {
        return;
    };
    let Some(caps) = caps_or_skip() else { return };
    let media = CastMedia {
        container: Container::Matroska,
        duration: Some(20.0),
        video: Some(VideoStream {
            ff_index: Some(0),
            codec: VideoCodec::H264,
            profile: None,
            bit_depth: 8,
            width: 1280,
            height: 720,
            fps: Some(25.0),
            hdr: Hdr::Sdr,
        }),
        audio: vec![AudioStream {
            id: 1,
            ff_index: Some(1),
            codec: AudioCodec::Aac,
            channels: 1,
            default: true,
        }],
        subtitles: vec![SubtitleStream {
            id: 1,
            ff_index: Some(3),
            codec: SubCodec::Ass,
            external: false,
            external_path: None,
            default: true,
        }],
    };
    // A TV that takes an SRT sidecar: without the choice the subtitles are extracted, with it they are burnt in.
    let device = DeviceProfile::from_protocol_info("http-get:*:video/mp4:*,http-get:*:audio/mp4:*");
    let plain = decide(
        &media,
        &device,
        &CastPrefs {
            sub_track: Some(1),
            ..Default::default()
        },
        &caps,
    )
    .unwrap();
    assert!(
        matches!(plain.subtitles, SubAction::Sidecar { .. }),
        "{:?}",
        plain.subtitles
    );
    let plan = decide(
        &media,
        &device,
        &CastPrefs {
            sub_track: Some(1),
            keep_sub_style: true,
            ..Default::default()
        },
        &caps,
    )
    .unwrap();
    assert_eq!(
        (plan.mode, &plan.subtitles),
        (CastMode::Convert, &SubAction::BurnIn { track_id: 1 })
    );
    assert!(plan.reasons.contains(&Reason::SubtitleStyleKept));
    let src = source(&plan, &media, &file, caps);
    let r = run(&src, 2.0, 2_000_000);
    assert_ts_sync(&r.data, 1);
    println!(
        "keep-style: {} bytes, first PTS {:?}",
        r.data.len(),
        first_video_pts(&r.data)
    );
}

#[test]
fn audio_only_remux_is_adts() {
    let file = sample("audio/no-cover.opus", false);
    if !ffmpeg().is_file() || !file.is_file() {
        eprintln!("SKIPPED: ffmpeg or {} missing", file.display());
        return;
    }
    let media = CastMedia {
        container: Container::Ogg,
        duration: Some(10.0),
        video: None,
        audio: vec![AudioStream {
            id: 1,
            ff_index: Some(0),
            codec: AudioCodec::Opus,
            channels: 2,
            default: true,
        }],
        subtitles: vec![],
    };
    let plan = CastPlan {
        mode: CastMode::Remux,
        video: VideoAction::Copy,
        audio: AudioAction::Encode {
            track_id: 1,
            codec: OutAudio::Aac,
            channels: 2,
        },
        subtitles: SubAction::None,
        container: Container::MpegTs,
        reasons: vec![],
    };
    let src = source(&plan, &media, &file, EncoderCaps::default());
    let estimate = estimate_len(&plan, &media, std::fs::metadata(&file).unwrap().len());
    let r = run(&src, 0.0, usize::MAX);
    assert!(
        r.data.len() > 1000 && r.data[0] == 0xFF && r.data[1] & 0xF0 == 0xF0,
        "ADTS sync word"
    );
    assert!(
        r.data.len() as u64 <= estimate,
        "{} of {estimate}",
        r.data.len()
    );
    let from_2 = run(&src, 2.0, usize::MAX);
    assert!(from_2.data.len() < r.data.len() && from_2.data[0] == 0xFF);
}

#[test]
fn encoder_probe_finds_this_pcs_encoders() {
    if !ffmpeg().is_file() {
        eprintln!("SKIPPED: ffmpeg missing");
        return;
    }
    let t = Instant::now();
    let caps = EncoderCaps::probe(&ffmpeg());
    println!("probe took {:?}: {caps:?}", t.elapsed());
    // Several short ffmpeg runs: a loaded machine takes longer, a hang takes far longer still.
    assert!(t.elapsed() < Duration::from_secs(60));
    assert_eq!(
        caps.h264,
        HwEncoder::PREFERRED.iter().any(|e| caps.support(*e).h264)
    );
    // A program that is not there finds nothing and does not panic.
    assert_eq!(
        EncoderCaps::probe(Path::new("Z:/no/ffmpeg.exe")),
        EncoderCaps::default()
    );
}

/// The headers of the first video access unit of `file`, as the bundled ffmpeg traces them (the SEI and VUI
/// as they are in the bitstream; no `ffprobe` ships with the app).
fn first_frame_headers(file: &Path, scratch: &Path) -> String {
    let out = std::process::Command::new(ffmpeg())
        .args(["-hide_banner", "-v", "trace", "-i"])
        .arg(file)
        .args([
            "-frames:v",
            "1",
            "-c:v",
            "copy",
            "-bsf:v",
            "trace_headers",
            "-f",
            "mpegts",
            "-y",
        ])
        .arg(scratch)
        .output()
        .expect("ffmpeg");
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// Kept HDR10 must reach the TV with its mastering display and content light level (SEI) and the BT.2020 / PQ
/// tags, on both pipelines. Needs a 10-bit HEVC hardware encoder.
#[test]
fn kept_hdr10_carries_mastering_metadata_and_colour_tags_on_both_pipelines() {
    let Some(file) = needs("hevc10-hdr10-2160p.mp4") else {
        return;
    };
    let caps = EncoderCaps::probe(&ffmpeg());
    if !caps.hevc_10bit {
        eprintln!("SKIPPED: no 10-bit HEVC hardware encoder on this PC ({caps:?})");
        return;
    }
    let media = hevc_media();
    let plan = CastPlan {
        mode: CastMode::Convert,
        video: VideoAction::Encode {
            codec: lanterna_core::cast::OutVideo::Hevc,
            width: 1920,
            height: 1080,
            bit_depth: 10,
            hdr_out: Hdr::Hdr10,
            tonemap: false,
        },
        audio: AudioAction::None,
        subtitles: SubAction::None,
        container: Container::MpegTs,
        reasons: vec![],
    };
    let dir = tempfile::tempdir().unwrap();
    for pipeline in [
        lanterna_core::cast::Pipeline::Gpu,
        lanterna_core::cast::Pipeline::Safe,
    ] {
        let mut args =
            lanterna_core::cast::FfmpegArgs::build_with(&plan, &media, &file, 0.0, &caps, pipeline)
                .unwrap();
        let out = dir.path().join(format!("{pipeline:?}.ts"));
        args.pop(); // "pipe:1"
        args.extend(["-t", "2", "-y"].map(String::from));
        args.push(out.to_string_lossy().into_owned());
        let status = std::process::Command::new(ffmpeg())
            .args(&args)
            .stdin(std::process::Stdio::null())
            .status()
            .expect("ffmpeg");
        assert!(status.success(), "{pipeline:?}: {args:?}");
        let info = first_frame_headers(&out, &dir.path().join("probe.ts"));
        assert!(
            info.contains("Mastering Display Colour Volume"),
            "{pipeline:?}: no mastering display SEI"
        );
        assert!(
            info.contains("Content Light Level Information"),
            "{pipeline:?}: no content light level SEI"
        );
        for tag in [
            "colour_primaries",
            "transfer_characteristics",
            "matrix_coefficients",
        ] {
            let want = if tag == "transfer_characteristics" {
                "= 16"
            } else {
                "= 9"
            }; // BT.2020, PQ, BT.2020 non-constant
            assert!(
                info.lines()
                    .any(|l| l.contains(tag) && l.trim_end().ends_with(want)),
                "{pipeline:?}: {tag} is not {want}"
            );
        }
    }
}
