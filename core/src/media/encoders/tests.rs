use std::collections::HashSet;
use std::path::Path;
use std::sync::Barrier;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use super::probe::*;
use super::*;

fn has_seq(a: &[String], seq: &[&str]) -> bool {
    a.windows(seq.len())
        .any(|w| w.iter().zip(seq).all(|(x, y)| x == y))
}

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
    // h264: amf, nvenc, mf; hevc: amf, also in 10-bit, and mf; no hevc_nvenc in this list.
    assert_eq!(cases.len(), 3 + 2 + 1);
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
fn the_probe_of_media_foundation_asks_for_the_card() {
    for codec in [OutVideo::H264, OutVideo::Hevc] {
        let args = probe_args(ProbeCase {
            encoder: HwEncoder::MediaFoundation,
            codec,
            ten_bit: false,
        });
        assert!(has_seq(&args, &["-hw_encoding", "1", "-f"]), "{args:?}");
    }
    let amf = probe_args(ProbeCase {
        encoder: HwEncoder::Amf,
        codec: OutVideo::H264,
        ten_bit: false,
    });
    assert!(!amf.contains(&"-hw_encoding".to_string()));
}

#[test]
fn media_foundation_is_never_probed_for_10_bit() {
    // `hevc_mf` takes 8-bit pictures only, so that its probe of 10 bit passes by converting them.
    let cases = probe_cases(&parse_encoder_list(ENCODERS));
    let mf: Vec<&ProbeCase> = cases
        .iter()
        .filter(|case| case.encoder == HwEncoder::MediaFoundation)
        .collect();
    assert_eq!(mf.len(), 2, "h264 and hevc: {mf:?}");
    let all_pass: Vec<(ProbeCase, bool)> = cases.iter().map(|case| (*case, true)).collect();
    let caps = caps_from_results(&all_pass);
    assert!(caps.mf.hevc && !caps.mf.hevc_10bit, "{:?}", caps.mf);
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

#[test]
fn callers_at_the_same_time_share_one_probe_of_each_ffmpeg() {
    let cache = CapsCache::new();
    let probes = AtomicUsize::new(0);
    let start = Barrier::new(4);
    let slow = |_: &Path| {
        probes.fetch_add(1, Ordering::SeqCst);
        thread::sleep(Duration::from_millis(100));
        EncoderCaps::default().with(HwEncoder::Nvenc, HwSupport::FULL)
    };
    let found: Vec<&EncoderCaps> = thread::scope(|scope| {
        let callers: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    start.wait();
                    cache.get(Path::new("a/ffmpeg"), slow)
                })
            })
            .collect();
        callers.into_iter().map(|c| c.join().unwrap()).collect()
    });
    assert_eq!(probes.load(Ordering::SeqCst), 1);
    assert!(found.iter().all(|c| std::ptr::eq(*c, found[0])));
    assert_eq!(
        found[0].nvenc,
        HwSupport::FULL,
        "the callers that waited too"
    );
    assert_eq!(*cache.get(Path::new("b/ffmpeg"), slow), *found[0]);
    assert_eq!(probes.load(Ordering::SeqCst), 2, "another ffmpeg");
}

#[test]
fn a_probe_under_way_does_not_hold_back_another_ffmpeg() {
    let cache = CapsCache::new();
    let known = cache.get(Path::new("known"), |_| EncoderCaps::default());
    cache.get(Path::new("slow"), |_| {
        // Both would deadlock here if a probe kept the list of results locked.
        assert!(std::ptr::eq(
            cache.get(Path::new("known"), |_| -> EncoderCaps { unreachable!() }),
            known
        ));
        cache.get(Path::new("other"), |_| EncoderCaps::default());
        EncoderCaps::default()
    });
}

#[test]
fn a_cancel_does_not_wait_for_the_probe() {
    let cache: &'static CapsCache = Box::leak(Box::new(CapsCache::new()));
    let ffmpeg = Path::new("slow/ffmpeg");
    let probes: &'static AtomicUsize = Box::leak(Box::default());
    let slow = |_: &Path| {
        probes.fetch_add(1, Ordering::SeqCst);
        thread::sleep(Duration::from_millis(1500));
        EncoderCaps::default().with(HwEncoder::Amf, HwSupport::FULL)
    };
    let cancel = AtomicBool::new(false);
    let start = Instant::now();
    let found = thread::scope(|scope| {
        scope.spawn(|| {
            thread::sleep(Duration::from_millis(100));
            cancel.store(true, Ordering::SeqCst);
        });
        cache.get_unless(ffmpeg, &cancel, slow)
    });
    assert_eq!(found, None);
    assert!(start.elapsed() < Duration::from_millis(900));
    // The probe went on, for who asks next, also after a cancel.
    let found = cache.get_unless(ffmpeg, &AtomicBool::new(false), slow);
    assert_eq!(found.map(|caps| caps.amf), Some(HwSupport::FULL));
    assert_eq!(probes.load(Ordering::SeqCst), 1);
    assert_eq!(cache.get_unless(ffmpeg, &cancel, slow), None);
}

#[test]
fn the_shared_caps_of_an_ffmpeg_that_cannot_run_are_empty() {
    let missing = Path::new("/nonexistent/ffmpeg-for-shared-caps");
    assert_eq!(*shared_caps(missing), EncoderCaps::default());
    assert!(std::ptr::eq(shared_caps(missing), shared_caps(missing)));
}

#[test]
fn a_list_that_cannot_be_had_is_asked_for_again() {
    let cache = CapsCache::new();
    let ffmpeg = Path::new("busy/ffmpeg");
    assert_eq!(*cache.get(ffmpeg, |_| None), EncoderCaps::default());
    let amf = EncoderCaps::default().with(HwEncoder::Amf, HwSupport::FULL);
    assert_eq!(*cache.get(ffmpeg, |_| Some(amf)), amf);
    assert_eq!(*cache.get(ffmpeg, |_| None), amf);
}

#[test]
fn a_card_is_an_encoder_that_is_not_the_processor() {
    assert!(!EncoderCaps::default().has_card());
    for encoder in HwEncoder::PREFERRED {
        let caps = EncoderCaps::default().with(encoder, HwSupport::H264_ONLY);
        assert_eq!(caps.has_card(), !encoder.is_software(), "{encoder:?}");
    }
}

#[test]
fn an_answer_that_took_too_long_stands_for_a_while_only() {
    let ffmpeg = Path::new("busy/ffmpeg");
    let amf = EncoderCaps::default().with(HwEncoder::Amf, HwSupport::FULL);
    let partly = |_: &Path| Answer::Partly(EncoderCaps::default());
    let cache = CapsCache::new();
    assert_eq!(*cache.get(ffmpeg, partly), EncoderCaps::default());
    // A card that hangs costs its ten seconds once in a while, not for each file.
    assert_eq!(*cache.get(ffmpeg, |_| amf), EncoderCaps::default());
    let cache = CapsCache {
        partly_for: Duration::ZERO,
        ..CapsCache::new()
    };
    assert_eq!(*cache.get(ffmpeg, partly), EncoderCaps::default());
    assert_eq!(*cache.get(ffmpeg, |_| amf), amf);
    assert_eq!(*cache.get(ffmpeg, partly), amf);
}

#[test]
fn an_encoder_that_does_not_answer_in_time_makes_the_answer_partial() {
    let case = |encoder| ProbeCase {
        encoder,
        codec: OutVideo::H264,
        ten_bit: false,
    };
    let (amf, mf) = (case(HwEncoder::Amf), case(HwEncoder::MediaFoundation));
    let caps = EncoderCaps::default().with(HwEncoder::Amf, HwSupport::H264_ONLY);
    for (error, expected) in [
        (
            "ffmpeg failed (exit code: 1): no such encoder",
            Answer::Whole(caps),
        ),
        ("timed out after 10 s", Answer::Partly(caps)),
    ] {
        let found = [(amf, Ok(())), (mf, Err(error.to_string()))];
        assert_eq!(answer(&found), expected, "{error}");
    }
}
