use std::sync::atomic::AtomicBool;

use super::*;
use crate::cast::media::SubCodec;
use crate::cast::media::{AudioStream, CastMedia, SubtitleStream, VideoStream};
use crate::convert::plan::plan_media;
use crate::convert::read::{
    AudioFacts, Camera, Cover, DolbyVision, Lenses, Lie, Reader, VideoFacts,
};
use crate::convert::{Capabilities, Failure, Quality, Size, libmpv, paths};
use crate::engine::mpv::MpvLib;
use crate::media::encoders::{Host, HwSupport};

pub(super) fn caps() -> Capabilities {
    caps_without("")
}

/// What the bundled ffmpeg has, less the encoder or muxer `left_out`.
fn caps_without(left_out: &str) -> Capabilities {
    let lines = |head: &str, names: &[&str]| {
        names
            .iter()
            .filter(|&&name| name != left_out)
            .map(|name| format!("{head} {name}  description\n"))
            .collect::<String>()
    };
    let mut encoders = lines(" A....D", &["aac", "libopus", "flac", "gif"]);
    encoders.push_str(&lines(" V....D", &["libsvtav1"]));
    let muxers = lines("  E", &["mp4", "matroska", "mov", "webm", "gif"]);
    Capabilities::from_lists(&encoders, &muxers)
}

pub(super) const NONE: EncoderCaps =
    EncoderCaps::new(HwSupport::NONE, HwSupport::NONE, HwSupport::NONE);
pub(super) const AMF: EncoderCaps =
    EncoderCaps::new(HwSupport::FULL, HwSupport::NONE, HwSupport::NONE);
pub(super) const MF: EncoderCaps =
    EncoderCaps::new(HwSupport::NONE, HwSupport::NONE, HwSupport::FULL);

/// Ten seconds of 1080p H.264 at 24 pictures a second with AAC sound, in a transport stream.
pub(super) fn film() -> MediaFacts {
    let mut facts = MediaFacts {
        videos: Vec::new(),
        subtitles: Vec::new(),
        media: CastMedia {
            container: Container::MpegTs,
            duration: Some(10.0),
            video: Some(VideoStream {
                ff_index: Some(0),
                codec: VideoCodec::H264,
                profile: None,
                bit_depth: 8,
                width: 1920,
                height: 1080,
                fps: Some(24.0),
                hdr: Hdr::Sdr,
            }),
            audio: Vec::new(),
            subtitles: Vec::new(),
        },
        audio: Vec::new(),
        cover: None,
        tags: Vec::new(),
        tags_cut: false,
        chapters: Vec::new(),
        bytes: 10_000_000,
        video_facts: VideoFacts {
            bitrate: Some(7_000_000),
            extension: "avi".into(),
            pixel_format: Some("yuv420p".into()),
            ..VideoFacts::default()
        },
    };
    add_sound(&mut facts, AudioCodec::Aac, "aac");
    facts
}

pub(super) fn add_sound(facts: &mut MediaFacts, codec: AudioCodec, codec_name: &str) {
    let ff_index = 1 + facts.audio.len() as i64;
    facts.media.audio.push(AudioStream {
        id: ff_index,
        ff_index: Some(ff_index),
        codec,
        channels: 2,
        default: false,
    });
    facts.audio.push(AudioFacts {
        ff_index,
        codec_name: codec_name.into(),
        sample_rate: 48_000,
        layout: None,
        depth: 16,
        language: None,
        title: None,
        bitrate: Some(192_000),
        delay: std::time::Duration::ZERO,
        over_24_bits: false,
    });
}

pub(super) fn add_subtitles(facts: &mut MediaFacts, codec: SubCodec) {
    let ff_index = 10 + facts.media.subtitles.len() as i64;
    facts.media.subtitles.push(SubtitleStream {
        id: ff_index,
        ff_index: Some(ff_index),
        codec,
        external: false,
        external_path: None,
        default: false,
    });
}

pub(super) fn picture(facts: &mut MediaFacts) -> &mut VideoStream {
    facts.media.video.as_mut().expect("a film has a picture")
}

pub(super) fn of_codec(codec: VideoCodec) -> MediaFacts {
    let mut facts = film();
    picture(&mut facts).codec = codec;
    facts
}

fn of_range(hdr: Hdr) -> MediaFacts {
    let mut facts = of_codec(VideoCodec::Hevc);
    picture(&mut facts).hdr = hdr;
    picture(&mut facts).bit_depth = 10;
    facts
}

fn dolby(profile: u8, has_base: bool) -> MediaFacts {
    let mut facts = of_range(Hdr::DolbyVision);
    facts.video_facts.dolby_vision = Some(DolbyVision {
        profile,
        has_base,
        sdr_base: false,
        compatibility: None,
    });
    facts
}

pub(super) fn of_size(width: u32, height: u32) -> MediaFacts {
    let mut facts = of_codec(VideoCodec::Mpeg2);
    picture(&mut facts).width = width;
    picture(&mut facts).height = height;
    facts
}

fn plan(facts: &MediaFacts, format: Format, quality: Quality, encoders: &EncoderCaps) -> Plan {
    plan_video(
        facts,
        Choice {
            format,
            quality,
            size: Default::default(),
        },
        &caps(),
        encoders,
    )
}

pub(super) fn work(
    facts: &MediaFacts,
    format: Format,
    quality: Quality,
    encoders: &EncoderCaps,
) -> Work {
    match plan(facts, format, quality, encoders) {
        Plan::Work(work) => work,
        other => panic!("{format:?} {quality:?}: no work: {other:?}"),
    }
}

pub(super) fn streams(work: &Work) -> &VideoPlan {
    match &work.task {
        Task::Video(plan) => plan,
        other => panic!("not a video: {other:?}"),
    }
}

/// What becomes of the picture, in a word: `copy`, the encoder with `-10` for ten bits, or why the
/// file is not converted.
pub(super) fn word(plan: &Plan) -> String {
    let work = match plan {
        Plan::Work(work) => work,
        Plan::Skip(_) => return "skip".into(),
        Plan::Refuse(refusal) => return format!("{refusal:?}"),
    };
    let Task::Video(plan) = &work.task else {
        return "not a video".into();
    };
    match &plan.video {
        None => "none".into(),
        Some(VideoAction::Copy { .. }) => "copy".into(),
        Some(VideoAction::Encode(encode)) => {
            let name = match encode.encoder {
                Encoder::Hardware(hardware) => hardware.ffmpeg_name(encode.codec),
                Encoder::SvtAv1 => "svt",
            };
            format!("{name}{}", if encode.ten_bit { "-10" } else { "" })
        }
    }
}

fn words(facts: &MediaFacts, quality: Quality, encoders: &EncoderCaps) -> [String; 4] {
    [Format::Mp4, Format::Mkv, Format::Mov, Format::WebM]
        .map(|format| word(&plan(facts, format, quality, encoders)))
}

#[test]
fn each_codec_is_copied_where_the_table_says_and_else_encoded() {
    use VideoCodec::*;
    const H: &str = "h264_amf";
    const C: &str = "copy";
    const S: &str = "svt";
    // MP4, MKV, MOV, WebM at High.
    let table = [
        (H264, [C, C, C, S]),
        (Hevc, [C, C, C, S]),
        (Vp8, [H, C, H, C]),
        (Vp9, [H, C, H, C]),
        (Av1, [C, C, H, C]),
        (Mpeg2, [H, C, H, S]),
        (Mpeg4Part2, [H, C, H, S]),
        (Vc1, [H, C, H, S]),
        (Wmv, [H, C, H, S]),
        (Other("prores".into()), [H, C, C, S]),
        (Other("theora".into()), [H, C, H, S]),
    ];
    for (codec, high) in table {
        let facts = of_codec(codec.clone());
        assert_eq!(words(&facts, Quality::High, &AMF), high, "{codec:?}");
    }
}

#[test]
fn medium_and_small_always_encode() {
    use VideoCodec::*;
    for codec in [H264, Hevc, Vp8, Vp9, Av1, Mpeg2, Other("prores".into())] {
        let facts = of_codec(codec);
        for quality in [Quality::Medium, Quality::Small] {
            assert_eq!(
                words(&facts, quality, &AMF),
                ["h264_amf", "h264_amf", "h264_amf", "svt"]
            );
            let work = work(&facts, Format::Mp4, quality, &AMF);
            assert_eq!(
                streams(&work).audio,
                [AudioAction::Encode {
                    stream: 1,
                    args: [
                        "-c:a",
                        "aac",
                        "-b:a",
                        if quality == Quality::Medium {
                            "192k"
                        } else {
                            "128k"
                        }
                    ]
                    .map(Into::into)
                    .to_vec()
                }]
            );
        }
    }
}

#[test]
fn without_hardware_the_processor_makes_av1_and_mov_is_not_made() {
    let facts = of_codec(VideoCodec::Mpeg2);
    assert_eq!(
        words(&facts, Quality::High, &NONE),
        ["svt-10", "copy", "NeedsHardware", "svt"]
    );
    // Software H.264 encoders are never used.
    let linux = EncoderCaps::linux(HwSupport::NONE, HwSupport::H264_ONLY, HwSupport::H264_ONLY);
    assert_eq!(
        word(&plan(&facts, Format::Mp4, Quality::High, &linux)),
        "svt-10"
    );
}

#[test]
fn each_kind_of_hardware_is_used() {
    let facts = of_codec(VideoCodec::Mpeg2);
    let only = |encoder| NONE.with(encoder, HwSupport::FULL);
    for (encoder, name) in [
        (HwEncoder::Amf, "h264_amf"),
        (HwEncoder::Nvenc, "h264_nvenc"),
        (HwEncoder::Vaapi, "h264_vaapi"),
        (HwEncoder::MediaFoundation, "h264_mf"),
        (HwEncoder::VideoToolbox, "h264_videotoolbox"),
    ] {
        let plan = plan(&facts, Format::Mp4, Quality::High, &only(encoder));
        assert_eq!(word(&plan), name);
    }
}

#[test]
fn video_toolbox_is_left_alone_where_it_takes_no_level_of_quality() {
    let facts = of_codec(VideoCodec::Mpeg2);
    let choice = Choice {
        format: Format::Mp4,
        quality: Quality::High,
        size: Default::default(),
    };
    let mac = NONE.with(HwEncoder::VideoToolbox, HwSupport::FULL);
    let on_intel = plan_on(&facts, choice, &caps(), &mac, false);
    assert_eq!(word(&on_intel), "svt-10");
}

#[test]
fn hdr_stays_hdr() {
    for hdr in [Hdr::Hdr10, Hdr::Hlg] {
        let facts = of_range(hdr);
        assert_eq!(
            words(&facts, Quality::High, &AMF),
            ["copy", "copy", "copy", "svt-10"]
        );
        assert_eq!(
            words(&facts, Quality::Medium, &AMF),
            ["hevc_amf-10", "hevc_amf-10", "hevc_amf-10", "svt-10"]
        );
        for encoders in [
            NONE,
            MF,
            EncoderCaps::new(HwSupport::H264_ONLY, HwSupport::NONE, HwSupport::NONE),
        ] {
            assert_eq!(
                words(&facts, Quality::Medium, &encoders),
                ["svt-10", "svt-10", "Hdr", "svt-10"],
                "{encoders:?}"
            );
        }
        let medium = work(&facts, Format::Mp4, Quality::Medium, &AMF);
        let Some(VideoAction::Encode(encode)) = &streams(&medium).video else {
            panic!("not encoded");
        };
        assert_eq!(encode.hdr, hdr);
    }
}

#[test]
fn dolby_vision_with_a_base_is_encoded_and_said_to_be_lost() {
    let facts = dolby(8, true);
    assert_eq!(
        words(&facts, Quality::High, &AMF),
        ["copy", "copy", "copy", "svt-10"]
    );
    assert_eq!(
        words(&facts, Quality::Medium, &AMF),
        ["hevc_amf-10", "hevc_amf-10", "hevc_amf-10", "svt-10"]
    );
    assert_eq!(words(&facts, Quality::Medium, &NONE)[2], "Hdr");
    let copy = work(&facts, Format::Mp4, Quality::High, &AMF);
    assert_eq!(copy.lost, []);
    let encoded = work(&facts, Format::Mp4, Quality::Medium, &AMF);
    assert_eq!(encoded.lost, [Loss::DolbyVision]);
}

#[test]
fn dolby_vision_without_a_base_is_only_copied() {
    let facts = dolby(5, false);
    // MOV would take the copy and drop the record that says what the colours are.
    assert_eq!(
        words(&facts, Quality::High, &AMF),
        ["copy", "copy", "DolbyVisionOnly", "DolbyVisionOnly"]
    );
    for encoders in [AMF, NONE] {
        assert_eq!(
            words(&facts, Quality::Medium, &encoders),
            ["DolbyVisionOnly"; 4]
        );
    }
}

#[test]
fn the_reason_is_given_for_each_refusal() {
    let refusal = |facts: &MediaFacts, format, quality, encoders| match plan(
        facts, format, quality, &encoders,
    ) {
        Plan::Refuse(refusal) => Some(refusal),
        _ => None,
    };
    let old = of_codec(VideoCodec::Mpeg2);
    assert_eq!(
        refusal(&old, Format::Mov, Quality::High, NONE),
        Some(Refusal::NeedsHardware)
    );
    let hdr = of_range(Hdr::Hdr10);
    assert_eq!(
        refusal(&hdr, Format::Mov, Quality::Small, NONE),
        Some(Refusal::Hdr)
    );
    assert_eq!(refusal(&hdr, Format::Gif, Quality::High, AMF), None);
    let only_dolby = dolby(5, false);
    for format in [Format::Gif, Format::WebM] {
        assert_eq!(
            refusal(&only_dolby, format, Quality::High, AMF),
            Some(Refusal::DolbyVisionOnly)
        );
    }
    let mut sound_only = film();
    sound_only.media.video = None;
    assert_eq!(
        refusal(&sound_only, Format::Gif, Quality::High, AMF),
        Some(Refusal::NoVideo)
    );
    for extension in ["insv", "osv"] {
        let mut camera = film();
        camera.video_facts.extension = extension.into();
        for format in [Format::Mp4, Format::Mkv, Format::Gif] {
            assert_eq!(
                refusal(&camera, format, Quality::High, AMF),
                Some(Refusal::Camera360)
            );
        }
    }
    let choice = Choice {
        format: Format::Mp4,
        quality: Quality::Medium,
        size: Default::default(),
    };
    for left_out in ["mp4", "aac"] {
        assert_eq!(
            plan_video(&old, choice, &caps_without(left_out), &AMF),
            Plan::Refuse(Refusal::NotOffered(Format::Mp4)),
            "{left_out}"
        );
    }
    assert_eq!(
        plan_video(&old, choice, &caps_without("libsvtav1"), &NONE),
        Plan::Refuse(Refusal::NeedsHardware)
    );
}

#[test]
fn a_picture_too_large_or_too_small_for_h264_goes_to_another_encoder() {
    let mp4 = |width, height, encoders| {
        word(&plan(
            &of_size(width, height),
            Format::Mp4,
            Quality::High,
            &encoders,
        ))
    };
    assert_eq!(mp4(4096, 4096, AMF), "h264_amf");
    // A side is cut to even before it is measured.
    assert_eq!(mp4(4097, 2160, AMF), "h264_amf");
    assert_eq!(mp4(4098, 2160, AMF), "hevc_amf");
    assert_eq!(mp4(2160, 4098, AMF), "hevc_amf");
    assert_eq!(mp4(8194, 4320, AMF), "svt-10");
    assert_eq!(mp4(1920, 128, AMF), "h264_amf");
    // AMF never comes back from HEVC this narrow.
    assert_eq!(mp4(1920, 126, AMF), "svt-10");
    let nvenc = NONE.with(HwEncoder::Nvenc, HwSupport::FULL);
    assert_eq!(mp4(146, 1080, nvenc), "h264_nvenc");
    assert_eq!(mp4(145, 1080, nvenc), "svt-10");
    assert_eq!(mp4(64, 64, MF), "h264_mf");
    assert_eq!(mp4(62, 64, MF), "svt-10");
    // Media Foundation takes over where AMF cannot.
    let both = EncoderCaps::new(HwSupport::FULL, HwSupport::NONE, HwSupport::FULL);
    assert_eq!(mp4(96, 96, both), "h264_mf");
    // A size nothing says, or too small to cut to even, is no size to encode.
    for (width, height) in [(0, 0), (1920, 1), (1, 1080)] {
        for encoders in [AMF, NONE] {
            assert_eq!(
                mp4(width, height, encoders),
                "Unreadable(\"no picture size\")"
            );
        }
    }
    assert_eq!(
        word(&plan(&of_size(126, 126), Format::Mov, Quality::High, &AMF)),
        "NeedsHardware"
    );
}

#[test]
fn ten_bits_of_sdr_become_eight_in_h264_and_stay_in_hevc() {
    let mut facts = of_codec(VideoCodec::Vp9);
    picture(&mut facts).bit_depth = 10;
    let work = work(&facts, Format::Mp4, Quality::High, &AMF);
    assert_eq!(word(&Plan::Work(work.clone())), "h264_amf");
    assert_eq!(work.lost, []);
    picture(&mut facts).width = 5120;
    assert_eq!(
        word(&plan(&facts, Format::Mp4, Quality::High, &AMF)),
        "hevc_amf-10"
    );
    assert_eq!(
        word(&plan(&facts, Format::WebM, Quality::Medium, &AMF)),
        "svt-10"
    );
}

#[test]
fn the_encoder_is_told_what_it_needs_of_the_picture() {
    let mut facts = of_size(1921, 1079);
    facts.video_facts.rotation = 90;
    facts.video_facts.interlaced = true;
    let work = work(&facts, Format::Mp4, Quality::Small, &AMF);
    assert_eq!(
        streams(&work).video,
        Some(VideoAction::Encode(VideoEncode {
            stream: 0,
            source_codec: VideoCodec::Mpeg2,
            encoder: Encoder::Hardware(HwEncoder::Amf),
            threads: None,
            told: None,
            codec: OutVideo::H264,
            ten_bit: false,
            quality: Quality::Small,
            source_bitrate: Some(7_000_000),
            pixels_per_second: 1921 * 1079 * 24,
            width: 1920,
            height: 1078,
            decoded: (1920, 1078),
            scale: None,
            rotation: 90,
            deinterlace: Deinterlace::Every,
            hdr: Hdr::Sdr,
            colour: Default::default(),
        }))
    );
}

#[test]
fn the_lane_follows_what_is_encoded() {
    let lane =
        |facts: &MediaFacts, format, encoders| work(facts, format, Quality::High, &encoders).lane;
    assert_eq!(lane(&film(), Format::Mkv, AMF), Lane::Copy);
    let mut vorbis = film();
    vorbis.media.audio[0].codec = AudioCodec::Vorbis;
    assert_eq!(lane(&vorbis, Format::Mp4, AMF), Lane::Copy);
    let old = of_codec(VideoCodec::Mpeg2);
    assert_eq!(lane(&old, Format::Mp4, AMF), Lane::Hardware);
    assert_eq!(lane(&old, Format::Mp4, NONE), Lane::Processor);
    let mut silent = film();
    silent.media.video = None;
    assert_eq!(lane(&silent, Format::Mp4, NONE), Lane::Copy);
}

/// A picture that did not come in time is not given colours by a guess: only a copy, which needs
/// none, and the sound are made.
#[test]
fn a_video_whose_picture_was_not_seen_is_only_copied() {
    let mut facts = film();
    facts.video_facts.unseen = true;
    let made = |format, quality| plan(&facts, format, quality, &AMF).of_unseen();
    assert_eq!(made(Format::Mp4, Quality::Small), Err(Failure::Stalled));
    assert_eq!(made(Format::Gif, Quality::Small), Err(Failure::Stalled));
    let Ok(Plan::Work(copy)) = made(Format::Mp4, Quality::High) else {
        panic!("no copy");
    };
    assert!(streams(&copy).copies_all());
    assert_eq!(streams(&copy).retry, None);
    let choice = Choice {
        format: Format::Flac,
        quality: Quality::High,
        size: Default::default(),
    };
    let caps = Capabilities::from_lists(" A....D flac  FLAC\n", "  E flac  FLAC\n");
    let sound = plan_media(&facts, choice, &caps, &AMF, None).of_unseen();
    assert!(matches!(sound, Ok(Plan::Work(_))), "{sound:?}");
}

#[test]
fn only_the_sound_is_encoded_when_only_the_sound_does_not_fit() {
    let mut facts = film();
    add_sound(&mut facts, AudioCodec::DtsHd, "dts");
    let mp4 = work(&facts, Format::Mp4, Quality::High, &AMF);
    let plan = streams(&mp4);
    assert_eq!(
        plan.video,
        Some(VideoAction::Copy {
            stream: 0,
            codec: VideoCodec::H264,
            dolby_vision: None,
        })
    );
    assert_eq!(plan.audio[0], AudioAction::Copy { stream: 1 });
    assert!(matches!(
        plan.audio[1],
        AudioAction::Encode { stream: 2, .. }
    ));
    assert_eq!(mp4.lane, Lane::Copy);
}

#[test]
fn sound_is_copied_where_the_table_says() {
    use AudioCodec::*;
    // MP4, MKV, MOV, WebM.
    let table = [
        (Aac, "aac", [true, true, true, false]),
        (Mp3, "mp3", [true, true, false, false]),
        (Ac3, "ac3", [true, true, true, false]),
        (Eac3, "eac3", [true, true, false, false]),
        (Other("alac".into()), "alac", [false, true, true, false]),
        (Pcm, "pcm_s16le", [false, true, true, false]),
        (Pcm, "pcm_bluray", [false, false, false, false]),
        (Opus, "opus", [false, true, false, true]),
        (Vorbis, "vorbis", [false, true, false, true]),
        (TrueHd, "truehd", [false, true, false, false]),
    ];
    for (codec, name, copied) in table {
        let mut facts = film();
        facts.media.audio[0].codec = codec;
        facts.audio[0].codec_name = name.into();
        let found = [Format::Mp4, Format::Mkv, Format::Mov, Format::WebM].map(|format| {
            let work = work(&facts, format, Quality::High, &AMF);
            matches!(streams(&work).audio[0], AudioAction::Copy { .. })
        });
        assert_eq!(found, copied, "{name}");
    }
}

#[test]
fn a_file_that_is_already_what_is_asked_is_skipped() {
    let mut facts = film();
    facts.media.container = Container::Mp4;
    facts.video_facts.extension = "mp4".into();
    let of = |facts: &MediaFacts, format, quality| word(&plan(facts, format, quality, &AMF));
    assert_eq!(of(&facts, Format::Mp4, Quality::High), "skip");
    assert_eq!(of(&facts, Format::Mp4, Quality::Medium), "h264_amf");
    assert_eq!(of(&facts, Format::Mov, Quality::High), "copy");
    // Its sound does not fit, so there is something to do.
    facts.media.audio[0].codec = AudioCodec::Vorbis;
    assert_eq!(of(&facts, Format::Mp4, Quality::High), "copy");
    // A Matroska file under another name.
    let mut facts = film();
    facts.media.container = Container::Matroska;
    facts.video_facts.extension = "mp4".into();
    assert_eq!(of(&facts, Format::Mp4, Quality::High), "copy");
    assert_eq!(of(&facts, Format::Mkv, Quality::High), "copy");
}

#[test]
fn subtitles_are_kept_as_each_format_takes_them() {
    let mut facts = film();
    for codec in [
        SubCodec::Srt,
        SubCodec::Ass,
        SubCodec::MovText,
        SubCodec::Pgs,
        SubCodec::WebVtt,
    ] {
        add_subtitles(&mut facts, codec);
    }
    let of = |format| {
        let work = work(&facts, format, Quality::High, &AMF);
        let kept: Vec<_> = streams(&work)
            .subtitles
            .iter()
            .map(|s| (s.stream, s.to))
            .collect();
        (kept, work.lost)
    };
    use SubtitleTo::*;
    assert_eq!(
        of(Format::Mkv),
        (
            vec![(10, Copy), (11, Copy), (12, Srt), (13, Copy), (14, Copy)],
            vec![]
        )
    );
    for format in [Format::Mp4, Format::Mov] {
        assert_eq!(
            of(format),
            (
                vec![(10, MovText), (11, MovText), (12, Copy), (14, MovText)],
                vec![Loss::SubtitleStyle, Loss::PictureSubtitles]
            )
        );
    }
    assert_eq!(
        of(Format::WebM).0,
        [(10, WebVtt), (11, WebVtt), (12, WebVtt), (14, Copy)]
    );
}

#[test]
fn what_the_new_file_cannot_hold_is_named() {
    let mut facts = film();
    facts.video_facts.other_videos = 1;
    facts.video_facts.attachments = 2;
    facts.video_facts.spherical = true;
    facts.cover = Some(Cover {
        bytes: None,
        stream: Some("0:3".into()),
        codec: "mjpeg".into(),
    });
    let of = |format| {
        let work = work(&facts, format, Quality::High, &AMF);
        let cover = streams(&work).cover.as_ref().map(|c| c.stream.clone());
        (cover, work.lost)
    };
    assert_eq!(
        of(Format::Mkv),
        (Some("0:3".into()), vec![Loss::OtherVideos])
    );
    assert_eq!(
        of(Format::Mp4),
        (Some("0:3".into()), vec![Loss::OtherVideos])
    );
    assert_eq!(
        of(Format::Mov),
        (None, vec![Loss::OtherVideos, Loss::Spherical, Loss::Cover])
    );
}

#[test]
fn channels_that_are_folded_are_said_once() {
    let mut facts = film();
    facts.media.audio.clear();
    facts.audio.clear();
    for i in 0..2 {
        add_sound(&mut facts, AudioCodec::Ac3, "ac3");
        facts.media.audio[i].channels = 8;
        facts.audio[i].layout = Some("7.1".into());
    }
    add_sound(&mut facts, AudioCodec::Flac, "flac");
    facts.media.audio[2].channels = 16;
    facts.audio[2].layout = Some("hexadecagonal".into());
    let work = work(&facts, Format::Mp4, Quality::Medium, &AMF);
    assert_eq!(work.lost, [Loss::Channels]);
}

#[test]
fn the_estimate_is_the_source_for_a_video_encoded_and_else_what_is_copied() {
    let mut old = of_codec(VideoCodec::Mpeg2);
    for (quality, bytes) in [
        (Quality::High, 10_000_000),
        (Quality::Medium, 6_000_000),
        (Quality::Small, 3_500_000),
    ] {
        for encoders in [AMF, MF] {
            let encoded = work(&old, Format::Mp4, quality, &encoders);
            assert_eq!(encoded.bytes, Some(bytes), "{quality:?}");
            assert_eq!(encoded.seconds, Some(10.0));
        }
    }
    // Never more than the cap allows: 1.5 times 2 Mbit/s for ten seconds, where one is given.
    old.video_facts.bitrate = Some(2_000_000);
    let of = |encoders| work(&old, Format::Mp4, Quality::High, &encoders).bytes;
    assert_eq!(of(AMF), Some(3_750_000));
    assert_eq!(of(NONE), Some(3_750_000));
    assert_eq!(of(MF), Some(10_000_000));
    let copied = work(&film(), Format::Mkv, Quality::High, &AMF);
    assert_eq!(copied.bytes, Some(10_000_000));
    // 192 kbit/s of DTS give way to 256 kbit/s of AAC.
    let mut facts = film();
    facts.media.audio[0].codec = AudioCodec::Dts;
    let mixed = work(&facts, Format::Mp4, Quality::High, &AMF);
    assert_eq!(mixed.bytes, Some(10_000_000 + (256_000 - 192_000) * 10 / 8));
    facts.media.duration = None;
    assert_eq!(work(&facts, Format::Mp4, Quality::High, &AMF).bytes, None);
}

/// A film in `codec`, of `depth` bits and the pixel format `pixels`.
fn of_pixels(codec: VideoCodec, depth: u8, pixels: Option<&str>) -> MediaFacts {
    let mut facts = of_codec(codec);
    picture(&mut facts).bit_depth = depth;
    facts.video_facts.pixel_format = pixels.map(Into::into);
    facts
}

#[test]
fn mp4_copies_only_what_common_devices_play() {
    use VideoCodec::*;
    const H: &str = "h264_amf";
    const C: &str = "copy";
    const S: &str = "svt";
    // MP4, MKV, MOV, WebM at High.
    let table = [
        (H264, 8, Some("yuv420p"), [C, C, C, S]),
        (H264, 8, Some("yuvj420p"), [C, C, C, S]),
        (H264, 8, Some("nv12"), [C, C, C, S]),
        // Unknown is taken to fit.
        (H264, 8, None, [C, C, C, S]),
        (H264, 10, Some("yuv420p10"), [H, C, C, "svt-10"]),
        (H264, 8, Some("yuv422p"), [H, C, C, S]),
        (H264, 8, Some("yuv444p"), [H, C, C, S]),
        (H264, 8, Some("gbrp"), [H, C, C, S]),
        (Hevc, 10, Some("yuv420p10"), [C, C, C, "svt-10"]),
        (Hevc, 10, Some("p010"), [C, C, C, "svt-10"]),
        (Hevc, 10, Some("yuv422p10"), [H, C, C, "svt-10"]),
        (Hevc, 12, Some("yuv420p12"), [H, C, C, "svt-10"]),
        (Other("mjpeg".into()), 8, Some("yuvj422p"), [H, C, H, S]),
        (Other("dnxhd".into()), 8, Some("yuv422p"), [H, C, H, S]),
    ];
    for (codec, depth, pixels, expected) in table {
        let facts = of_pixels(codec.clone(), depth, pixels);
        assert_eq!(
            words(&facts, Quality::High, &AMF),
            expected,
            "{codec:?} {depth} {pixels:?}"
        );
    }
}

#[test]
fn the_plan_says_what_the_writer_needs_of_the_file() {
    let mut facts = dolby(8, true);
    let work = work(&facts, Format::Mkv, Quality::High, &AMF);
    let plan = streams(&work);
    assert_eq!(plan.format, Format::Mkv);
    assert_eq!(plan.source, Container::MpegTs);
    assert_eq!(
        plan.video,
        Some(VideoAction::Copy {
            stream: 0,
            codec: VideoCodec::Hevc,
            dolby_vision: facts.video_facts.dolby_vision,
        })
    );
    facts.media.container = Container::Matroska;
    let mp4 = self::work(&facts, Format::Mp4, Quality::High, &AMF);
    assert_eq!(streams(&mp4).source, Container::Matroska);
}

#[test]
fn dolby_vision_over_normal_colours_is_encoded_as_them() {
    let mut facts = dolby(8, true);
    if let Some(dolby) = &mut facts.video_facts.dolby_vision {
        dolby.sdr_base = true;
    }
    assert_eq!(
        words(&facts, Quality::Medium, &AMF),
        ["h264_amf", "h264_amf", "h264_amf", "svt-10"]
    );
    assert_eq!(
        words(&facts, Quality::Medium, &NONE),
        ["svt-10", "svt-10", "NeedsHardware", "svt-10"]
    );
    let work = work(&facts, Format::Mp4, Quality::Medium, &AMF);
    assert_eq!(work.lost, [Loss::DolbyVision]);
    let Some(VideoAction::Encode(encode)) = &streams(&work).video else {
        panic!("not encoded");
    };
    assert_eq!(encode.hdr, Hdr::Sdr);
}

#[test]
fn a_gopro_360_original_is_refused() {
    let mut facts = film();
    facts.video_facts.extension = "360".into();
    for format in [Format::Mp4, Format::Mkv] {
        assert_eq!(
            word(&plan(&facts, format, Quality::High, &AMF)),
            "Camera360"
        );
    }
}

#[test]
fn the_sphere_is_lost_only_in_mov() {
    let mut facts = film();
    facts.video_facts.spherical = true;
    for quality in [Quality::High, Quality::Medium] {
        for format in [Format::Mp4, Format::Mkv, Format::WebM] {
            let kept = work(&facts, format, quality, &AMF);
            assert_eq!(kept.lost, [], "{format:?}");
            assert!(streams(&kept).spherical, "{format:?}");
        }
        let mov = work(&facts, Format::Mov, quality, &AMF);
        assert_eq!(mov.lost, [Loss::Spherical]);
        assert!(!streams(&mov).spherical);
    }
}

#[test]
fn style_is_lost_only_where_there_is_one() {
    let mut facts = film();
    add_subtitles(&mut facts, SubCodec::Srt);
    for format in [Format::Mp4, Format::Mov, Format::WebM] {
        assert_eq!(work(&facts, format, Quality::High, &AMF).lost, []);
    }
    // Fonts give a style to subtitles, so without any they are no loss.
    facts.video_facts.attachments = 2;
    for format in [Format::Mp4, Format::Mov, Format::WebM] {
        assert_eq!(
            work(&facts, format, Quality::High, &AMF).lost,
            [Loss::SubtitleStyle]
        );
    }
    assert_eq!(work(&facts, Format::Mkv, Quality::High, &AMF).lost, []);
    facts.media.subtitles.clear();
    for format in [Format::Mp4, Format::Mov, Format::WebM] {
        assert_eq!(work(&facts, format, Quality::High, &AMF).lost, []);
    }
}

#[test]
fn the_webvtt_of_a_webm_file_is_kept() {
    let file = paths::repo_root().join("core/tests/fixtures/convert/webvtt.webm");
    libmpv::run_mpv(60, move |dll| {
        let lib = MpvLib::load(&dll).unwrap();
        let facts = Reader::new(&lib)
            .unwrap()
            .media(&file, &AtomicBool::new(false))
            .unwrap();
        for (format, to) in [
            (Format::Mkv, SubtitleTo::Copy),
            (Format::WebM, SubtitleTo::Copy),
            (Format::Mp4, SubtitleTo::MovText),
            (Format::Mov, SubtitleTo::MovText),
        ] {
            let work = work(&facts, format, Quality::Medium, &AMF);
            let kept: Vec<_> = streams(&work).subtitles.iter().map(|s| s.to).collect();
            // Its lines may have a place on the picture, which MP4 has no way to say.
            let lost = (to == SubtitleTo::MovText).then_some(Loss::SubtitleStyle);
            assert_eq!(
                (kept, work.lost),
                (vec![to], Vec::from_iter(lost)),
                "{format:?}"
            );
        }
    });
}

#[test]
fn only_the_subtitles_matroska_takes_are_copied_into_it() {
    let other = |name: &str| SubCodec::Other(name.into());
    let mut facts = film();
    for codec in [
        SubCodec::DvbSub,
        SubCodec::VobSub,
        other("text"),
        other("hdmv_text_subtitle"),
        other("arib_caption"),
        other("eia_608"),
        other("dvb_teletext"),
        other("xsub"),
    ] {
        add_subtitles(&mut facts, codec);
    }
    let of = |format| {
        let work = work(&facts, format, Quality::High, &AMF);
        let kept: Vec<_> = streams(&work)
            .subtitles
            .iter()
            .map(|s| (s.stream, s.to))
            .collect();
        (kept, work.lost)
    };
    use SubtitleTo::*;
    assert_eq!(
        of(Format::Mkv),
        (
            [10, 11, 12, 13, 14].map(|at| (at, Copy)).to_vec(),
            vec![Loss::Subtitles, Loss::PictureSubtitles]
        )
    );
    assert_eq!(
        of(Format::Mp4),
        (
            vec![(12, MovText)],
            vec![Loss::PictureSubtitles, Loss::Subtitles]
        )
    );
}

#[test]
fn pcm_that_matroska_refuses_becomes_flac() {
    for (name, copied) in [
        ("pcm_s16le", true),
        ("pcm_f64le", true),
        ("pcm_mulaw", true),
        ("pcm_s8", false),
        ("pcm_f32be", false),
        ("pcm_bluray", false),
    ] {
        let mut facts = film();
        facts.media.audio[0].codec = AudioCodec::Pcm;
        facts.audio[0].codec_name = name.into();
        let work = work(&facts, Format::Mkv, Quality::High, &AMF);
        match &streams(&work).audio[0] {
            AudioAction::Copy { .. } => assert!(copied, "{name}"),
            AudioAction::Encode { args, .. } => {
                assert!(!copied, "{name}");
                assert_eq!(args[..2], ["-c:a", "flac"], "{name}");
            }
        }
    }
}

#[test]
fn tags_that_mp4_and_mov_drop_are_said() {
    let of = |name: &str, format| {
        let mut facts = film();
        facts.tags = vec![("title".into(), "t".into()), (name.into(), "x".into())];
        work(&facts, format, Quality::High, &AMF).lost
    };
    for name in ["album_artist", "COMPOSER", "lyrics", "track", "disc"] {
        assert_eq!(of(name, Format::Mov), [Loss::Tags], "{name}");
        assert_eq!(of(name, Format::Mp4), [], "{name}");
    }
    for name in ["ARTIST", "album", "date", "genre", "comment"] {
        assert_eq!(of(name, Format::Mov), [], "{name}");
    }
    // Under another name neither writes it.
    for name in ["unsyncedlyrics", "year", "comment-eng"] {
        assert_eq!(of(name, Format::Mp4), [Loss::Tags], "{name}");
        assert_eq!(of(name, Format::Mkv), [], "{name}");
    }
}

#[test]
fn a_frame_rate_past_240_does_not_raise_the_floor() {
    let mut facts = of_codec(VideoCodec::Mpeg2);
    picture(&mut facts).fps = Some(90_000.0);
    let work = work(&facts, Format::Mp4, Quality::High, &AMF);
    let Some(VideoAction::Encode(encode)) = &streams(&work).video else {
        panic!("not encoded");
    };
    assert_eq!(encode.pixels_per_second, 1920 * 1080 * 240);
}

#[test]
fn a_plan_that_copies_has_one_that_encodes_to_fall_back_on() {
    let mut facts = of_codec(VideoCodec::Hevc);
    picture(&mut facts).hdr = Hdr::DolbyVision;
    facts.video_facts.bitrate = Some(2_000_000);
    facts.video_facts.dolby_vision = Some(DolbyVision {
        profile: 8,
        has_base: true,
        sdr_base: false,
        compatibility: None,
    });
    let copy = work(&facts, Format::Mkv, Quality::High, &AMF);
    assert_eq!(copy.lost, []);
    let retry = streams(&copy).retry.as_deref().expect("a second way");
    assert_eq!(retry.lost, [Loss::DolbyVision]);
    // It is a work of its own, in the lane of its encoder and with the room an encode takes.
    assert_eq!((copy.lane, retry.lane), (Lane::Copy, Lane::Hardware));
    assert_eq!(copy.bytes, Some(10_000_000));
    assert_ne!(retry.bytes, copy.bytes);
    let encoded = streams(retry);
    assert!(encoded.encoded().is_some());
    assert!(
        matches!(encoded.audio[..], [AudioAction::Encode { .. }]),
        "{:?}",
        encoded.audio
    );
    assert_eq!(encoded.retry, None);
    // Nothing copied, or no way to encode: there is none.
    let small = work(&facts, Format::Mkv, Quality::Small, &AMF);
    assert_eq!(streams(&small).retry, None);
    facts.video_facts.dolby_vision = Some(DolbyVision {
        profile: 5,
        has_base: false,
        sdr_base: false,
        compatibility: None,
    });
    let only = work(&facts, Format::Mkv, Quality::High, &AMF);
    assert_eq!(streams(&only).retry, None);
}

#[test]
fn mov_writes_no_record_of_dolby_vision() {
    let mut facts = of_codec(VideoCodec::Hevc);
    picture(&mut facts).hdr = Hdr::DolbyVision;
    let mut vision = DolbyVision {
        profile: 8,
        has_base: true,
        sdr_base: false,
        compatibility: None,
    };
    facts.video_facts.dolby_vision = Some(vision);
    let mov = work(&facts, Format::Mov, Quality::High, &AMF);
    assert_eq!(word(&Plan::Work(mov.clone())), "copy");
    assert_eq!(mov.lost, [Loss::DolbyVision]);
    assert_eq!(work(&facts, Format::Mp4, Quality::High, &AMF).lost, []);
    vision.has_base = false;
    facts.video_facts.dolby_vision = Some(vision);
    assert_eq!(
        plan(&facts, Format::Mov, Quality::High, &AMF),
        Plan::Refuse(Refusal::DolbyVisionOnly)
    );
}

/// The colours are set on an SDR picture only: mpv says of Dolby Vision how it maps it, not what
/// its base is, and HDR keeps what its frames say.
#[test]
fn colours_are_set_only_for_sdr_without_dolby_vision() {
    let said = Colour {
        range: Some("tv"),
        matrix: Some("bt2020nc"),
        primaries: Some("bt2020"),
        transfer: Some("smpte2084"),
        rgb: false,
        unscaled: false,
    };
    let colour = |mut facts: MediaFacts| {
        facts.video_facts.colour = said;
        let work = work(&facts, Format::Mp4, Quality::Medium, &AMF);
        let Some(VideoAction::Encode(encode)) = &streams(&work).video else {
            panic!("not encoded");
        };
        encode.colour
    };
    assert_eq!(colour(of_codec(VideoCodec::Mpeg2)), said);
    for hdr in [Hdr::Hdr10, Hdr::Hlg] {
        assert_eq!(colour(of_range(hdr)), Colour::default(), "{hdr:?}");
    }
    // 8.1 over HDR10 and 8.4 over HLG.
    assert_eq!(colour(dolby(8, true)), Colour::default());
    // 8.2: the base is normal colours, and AMF would write none.
    let mut over_sdr = dolby(8, true);
    over_sdr.video_facts.dolby_vision = Some(DolbyVision {
        profile: 8,
        has_base: true,
        sdr_base: true,
        compatibility: None,
    });
    let bt709 = Colour {
        range: Some("tv"),
        matrix: Some("bt709"),
        primaries: Some("bt709"),
        transfer: Some("bt709"),
        rgb: false,
        unscaled: false,
    };
    assert_eq!(colour(over_sdr), bt709);
}

#[test]
fn h264_and_hevc_of_avi_are_encoded() {
    for (codec, expected) in [
        (VideoCodec::H264, "h264_amf"),
        (VideoCodec::Hevc, "h264_amf"),
        (VideoCodec::Other("mpeg4".into()), "copy"),
    ] {
        let mut facts = of_codec(codec.clone());
        facts.media.container = Container::Avi;
        let plan = plan(&facts, Format::Mkv, Quality::High, &AMF);
        assert_eq!(word(&plan), expected, "{codec:?}");
    }
}

#[test]
fn a_forced_subtitle_is_lost_only_when_it_is_kept() {
    let mut facts = film();
    add_subtitles(&mut facts, SubCodec::Srt);
    add_subtitles(&mut facts, SubCodec::Pgs);
    let ids: Vec<i64> = facts
        .media
        .subtitles
        .iter()
        .filter_map(|s| s.ff_index)
        .collect();
    let lost = |facts: &MediaFacts| work(facts, Format::Mov, Quality::Medium, &AMF).lost;
    // The one of pictures does not go into MOV at all.
    facts.video_facts.forced_subtitles = vec![ids[1]];
    assert!(!lost(&facts).contains(&Loss::Forced));
    facts.video_facts.forced_subtitles = vec![ids[0]];
    assert!(lost(&facts).contains(&Loss::Forced));
}

/// The telemetry is what a muxer may refuse, so the second try is made without it.
#[test]
fn the_second_try_leaves_the_data_tracks_out() {
    let mut facts = film();
    facts.video_facts.data.telemetry = vec![2];
    for quality in [Quality::High, Quality::Medium] {
        let work = work(&facts, Format::Mp4, quality, &AMF);
        let plan = streams(&work);
        assert_eq!(plan.data, [2], "{quality:?}");
        let mut retry = plan.retry.as_deref().expect("a second way");
        // A copy may be refused for itself: it is encoded with the data first.
        if quality == Quality::High {
            assert_eq!(streams(retry).data, [2]);
            assert!(!retry.lost.contains(&Loss::Data));
            retry = streams(retry).retry.as_deref().expect("a third way");
        }
        assert_eq!(streams(retry).data, [] as [i64; 0], "{quality:?}");
        assert!(retry.lost.contains(&Loss::Data), "{quality:?}");
    }
}

/// The matrices the scaler cannot carry leave the pixels as they are, whatever encodes them.
#[test]
fn pixels_that_cannot_be_changed_go_to_an_encoder_that_takes_them() {
    let of = |depth, pixels, encoders: &EncoderCaps| {
        let mut facts = of_pixels(VideoCodec::Hevc, depth, pixels);
        facts.video_facts.colour.unscaled = true;
        words(&facts, Quality::Medium, encoders)
    };
    const H: &str = "h264_amf";
    const NO: &str = "Colours";
    // MP4, MKV, MOV, WebM.
    let eight = Some("yuv420p");
    let ten = Some("yuv420p10");
    assert_eq!(of(8, eight, &AMF), [H, H, H, "svt"]);
    assert_eq!(of(8, eight, &NONE), ["svt", "svt", "NeedsHardware", "svt"]);
    assert_eq!(of(10, ten, &AMF), ["svt-10", "svt-10", NO, "svt-10"]);
    for (depth, pixels) in [(8, Some("yuv422p")), (12, Some("yuv420p12")), (8, None)] {
        assert_eq!(of(depth, pixels, &AMF), [NO; 4], "{pixels:?}");
    }
    let mut facts = of_pixels(VideoCodec::Hevc, 10, ten);
    facts.video_facts.colour.unscaled = true;
    let choice = Choice {
        format: Format::Mp4,
        quality: Quality::Medium,
        size: Default::default(),
    };
    assert_eq!(
        plan_video(&facts, choice, &caps_without("libsvtav1"), &AMF),
        Plan::Refuse(Refusal::Colours)
    );
}

#[test]
fn what_the_card_encodes_can_be_made_without_it() {
    let mut facts = film();
    facts.video_facts.data.telemetry = vec![2];
    let without = |facts: &MediaFacts, format| {
        let work = work(facts, format, Quality::Medium, &AMF);
        assert_eq!(work.lane, Lane::Hardware);
        *streams(&work).without_card.clone().expect("another way")
    };
    for format in [Format::Mp4, Format::Mkv] {
        let other = without(&facts, format).unwrap();
        assert_eq!(other.lane, Lane::Processor);
        assert!(streams(&other).stands_in());
        assert_eq!(streams(&other).without_card, None);
        // It is followed by its own second way, without the data tracks.
        assert_eq!(streams(&other).retry.is_some(), format == Format::Mp4);
    }
    assert_eq!(without(&facts, Format::Mov), Err(Refusal::NeedsHardware));
    let hdr = of_range(Hdr::Hdr10);
    assert_eq!(without(&hdr, Format::Mov), Err(Refusal::Hdr));
    // AV1 is what a WebM holds, and a copy needs no card.
    let webm = work(&facts, Format::WebM, Quality::Medium, &AMF);
    assert!(!streams(&webm).stands_in());
    assert_eq!(streams(&webm).without_card, None);
    let copy = work(&film(), Format::Mkv, Quality::High, &AMF);
    assert_eq!(streams(&copy).without_card, None);
    // The second way of a copy goes through the card, and has one without it.
    let encoded = streams(&copy).retry.as_deref().unwrap();
    assert!(streams(encoded).without_card.is_some());
}

/// MP4 and MOV hide what was cut out of a clip; another container would show it again.
#[test]
fn what_was_cut_out_is_not_copied_into_a_format_that_would_show_it() {
    let mut facts = of_codec(VideoCodec::Av1);
    facts.media.container = Container::Mp4;
    add_sound(&mut facts, AudioCodec::Opus, "opus");
    let of = |facts: &MediaFacts, cut: &[i64]| {
        let mut facts = facts.clone();
        facts.video_facts.cut = cut.to_vec();
        [Format::Mp4, Format::Mkv, Format::Mov, Format::WebM].map(|format| {
            let work = work(&facts, format, Quality::High, &AMF);
            let copied = |action: &AudioAction| matches!(action, AudioAction::Copy { .. });
            let plan = streams(&work);
            let sound: Vec<bool> = plan.audio.iter().map(copied).collect();
            (word(&Plan::Work(work.clone())), sound)
        })
    };
    let expect = |mkv: (&str, [bool; 2]), webm: (&str, [bool; 2])| {
        [
            ("copy", [true, false]),
            mkv,
            ("h264_amf", [true, false]),
            webm,
        ]
        .map(|(picture, sound)| (picture.to_string(), sound.to_vec()))
    };
    let whole = expect(("copy", [true, true]), ("copy", [false, true]));
    assert_eq!(of(&facts, &[]), whole);
    let picture = expect(("h264_amf", [true, true]), ("svt", [false, true]));
    assert_eq!(of(&facts, &[0]), picture);
    let sound = expect(("copy", [true, false]), ("copy", [false, false]));
    assert_eq!(of(&facts, &[2]), sound);
    // One of several parts is copied nowhere.
    facts.video_facts.in_parts = vec![0, 1, 2];
    let parts = ["h264_amf", "h264_amf", "h264_amf", "svt"];
    assert_eq!(
        of(&facts, &[]),
        parts.map(|name| (name.into(), vec![false; 2]))
    );

    // One of the format asked for already stays the file it is, with a card or without.
    let mut phone = film();
    phone.media.container = Container::Mp4;
    phone.video_facts.in_parts = vec![0, 1];
    for (extension, format) in [("mp4", Format::Mp4), ("mov", Format::Mov)] {
        phone.video_facts.extension = extension.into();
        for encoders in [&AMF, &NONE] {
            for (quality, stays) in [(Quality::High, true), (Quality::Medium, false)] {
                let plan = plan_video(
                    &phone,
                    Choice {
                        format,
                        quality,
                        size: Default::default(),
                    },
                    &caps(),
                    encoders,
                );
                let skipped = plan == Plan::Skip(Skip::SameFormat);
                assert_eq!(skipped, stays, "{format:?} {quality:?}");
            }
        }
    }

    // What has no loss is given none.
    for (codec, name) in [
        (AudioCodec::Pcm, "pcm_s16le"),
        (AudioCodec::Flac, "flac"),
        (AudioCodec::Other("alac".into()), "alac"),
    ] {
        let mut facts = of_codec(VideoCodec::H264);
        add_sound(&mut facts, codec, name);
        facts.video_facts.cut = vec![2];
        let work = work(&facts, Format::Mkv, Quality::High, &AMF);
        let AudioAction::Encode { args, .. } = &streams(&work).audio[1] else {
            panic!("{name} is copied");
        };
        assert_eq!(args[1], "flac", "{name}");
    }
}

#[test]
fn svt_av1_works_as_much_at_once_as_the_memory_allows() {
    use crate::common::memory::Memory;
    const GIB: u64 = 1024 * 1024 * 1024;
    let facts = of_size(3840, 2160);
    let with = |total: u64, free: u64| Capabilities {
        room: memory::Room {
            processors: 12,
            memory: Some(Memory {
                total: total * GIB,
                free: free * GIB,
            }),
        },
        ..caps()
    };
    let plan = |format, encoders, caps: &Capabilities| {
        let quality = Quality::Medium;
        plan_video(
            &facts,
            Choice {
                format,
                quality,
                size: Default::default(),
            },
            caps,
            encoders,
        )
    };
    let level = |caps: &Capabilities| match plan(Format::WebM, &NONE, caps) {
        Plan::Work(work) => {
            let encode = streams(&work).encoded().unwrap();
            assert!(encode.threads.unwrap().memory > GIB);
            let args = args::args(streams(&work), Host::Windows, false, false, &[]).output;
            let at = args.iter().position(|arg| arg == "-svtav1-params");
            at.map(|at| args[at + 1].to_str().unwrap().to_string())
        }
        other => panic!("no work: {other:?}"),
    };
    assert_eq!(level(&caps()), None);
    assert_eq!(level(&with(32, 16)), None);
    assert_eq!(level(&with(16, 4)).as_deref(), Some("lp=3"));
    let small = with(3, 1);
    assert_eq!(word(&plan(Format::WebM, &NONE, &small)), "NoMemory");
    // The card needs none of it, and says so where it fails.
    let Plan::Work(on_card) = plan(Format::Mp4, &AMF, &small) else {
        panic!("no work");
    };
    let without = streams(&on_card).without_card.as_deref();
    assert_eq!(without, Some(&Err(Refusal::NoMemory)));
}

/// The value of the argument `name` where the picture of `facts` goes into MP4 at Medium.
fn asked_for(facts: &MediaFacts, encoders: &EncoderCaps, name: &str) -> Option<String> {
    let work = work(facts, Format::Mp4, Quality::Medium, encoders);
    let args = args::args(streams(&work), Host::Windows, true, false, &[]).output;
    let at = args.iter().position(|arg| arg == name)?;
    Some(args[at + 1].to_str().unwrap().to_string())
}

#[test]
fn svt_av1_is_told_the_pictures_a_second_and_keeps_its_cap() {
    let mut facts = film();
    facts.video_facts.bitrate = Some(40_000_000);
    for (fps, told, cap) in [
        (Some(25.0), None, 60_000_000),
        (Some(59.94), None, 60_000_000),
        // From here on `ffmpeg` may take the units of uneven times for a rate.
        (Some(70.0), Some(70), 60_000_000),
        (Some(119.88), Some(120), 60_000_000),
        (Some(240.0), Some(240), 60_000_000),
        (Some(240.0009), Some(240), 60_000_000),
        // Its second is half as long as the real one.
        (Some(480.0), Some(240), 30_000_000),
        (None, Some(30), 60_000_000),
    ] {
        picture(&mut facts).fps = fps;
        let params = told.map(|told: u32| format!("fps-num={told}:fps-denom=1"));
        assert_eq!(
            asked_for(&facts, &NONE, "-svtav1-params"),
            params,
            "{fps:?}"
        );
        let most = asked_for(&facts, &NONE, "-maxrate").unwrap();
        // The bit rate goes by whole pictures.
        let apart = most.parse::<u64>().unwrap().abs_diff(cap);
        assert!(apart < 1000, "{fps:?}: {most}");
        assert_eq!(asked_for(&facts, &AMF, "-svtav1-params"), None);
        let on_card = asked_for(&facts, &AMF, "-maxrate");
        assert_eq!(on_card.as_deref(), Some("60000000"), "{fps:?}");
    }
    // One that only claims so many is told those it has.
    picture(&mut facts).fps = Some(1000.0);
    facts.video_facts.counted_fps = Some(30);
    let params = asked_for(&facts, &NONE, "-svtav1-params");
    assert_eq!(params.as_deref(), Some("fps-num=30:fps-denom=1"));
    let most = asked_for(&facts, &NONE, "-maxrate");
    assert_eq!(most.as_deref(), Some("60000000"));
    // It may have more of them later: the encoder is told no fewer than usual, and its second is then
    // shorter than the real one.
    facts.video_facts.counted_fps = Some(20);
    let params = asked_for(&facts, &NONE, "-svtav1-params");
    assert_eq!(params.as_deref(), Some("fps-num=30:fps-denom=1"));
    let most = asked_for(&facts, &NONE, "-maxrate");
    assert_eq!(most.as_deref(), Some("90000000"));
}

#[test]
fn a_picture_that_may_turn_interlaced_is_watched_for_it() {
    use VideoCodec::*;
    for (codec, interlaced, rotation, expected) in [
        (Mpeg2, true, 0, Deinterlace::Every),
        (Hevc, true, 90, Deinterlace::Every),
        (Mpeg2, false, 0, Deinterlace::Marked),
        (H264, false, 0, Deinterlace::Marked),
        (H264, false, 90, Deinterlace::No),
        (Vc1, false, 0, Deinterlace::Marked),
        (Other("dvvideo".into()), false, 0, Deinterlace::Marked),
        (Hevc, false, 0, Deinterlace::No),
        (Other("prores".into()), false, 0, Deinterlace::No),
    ] {
        let mut facts = of_codec(codec.clone());
        facts.video_facts.interlaced = interlaced;
        facts.video_facts.rotation = rotation;
        let work = work(&facts, Format::Mp4, Quality::Small, &AMF);
        let found = streams(&work).encoded().unwrap().deinterlace;
        assert_eq!(found, expected, "{codec:?}");
    }
}

#[test]
fn a_sound_track_nothing_reads_is_left_out() {
    use AudioCodec::*;
    let mut caps = caps();
    caps.decoders = ["aac", "h264"].map(String::from).into();
    let plan = |facts: &MediaFacts, format, quality| {
        plan_video(
            facts,
            Choice {
                format,
                quality,
                size: Default::default(),
            },
            &caps,
            &AMF,
        )
    };
    let mut two = film();
    add_sound(&mut two, Other("ac4".into()), "ac4");
    let mut one = film();
    (one.audio, one.media.audio) = (vec![two.audio[1].clone()], vec![two.media.audio[1].clone()]);
    let mut matroska = two.clone();
    matroska.media.container = Container::Matroska;
    let kept = |plan: Plan| match plan {
        Plan::Work(work) => (streams(&work).audio.len(), work.lost),
        other => panic!("no work: {other:?}"),
    };
    let left_out = (1, vec![Loss::SoundTracks]);
    for format in [Format::Mp4, Format::Mkv, Format::Mov, Format::WebM] {
        for quality in [Quality::High, Quality::Medium] {
            assert_eq!(kept(plan(&two, format, quality)), left_out, "{format:?}");
            let refused = plan(&one, format, quality);
            assert!(
                matches!(refused, Plan::Refuse(Refusal::Unreadable(_))),
                "{refused:?}"
            );
        }
    }
    // What Matroska held goes back into it as it is.
    assert_eq!(
        kept(plan(&matroska, Format::Mkv, Quality::High)),
        (2, vec![])
    );
    assert_eq!(kept(plan(&matroska, Format::Mkv, Quality::Small)), left_out);
    // A codec mpv has no name for is not said to be unreadable where mpv reads the file by itself.
    matroska.audio[1].codec_name = String::new();
    assert_eq!(
        kept(plan(&matroska, Format::Mp4, Quality::High)),
        (2, vec![])
    );
}

/// The plan of `facts` into `format` at `quality`, asked in `size`.
fn sized(
    facts: &MediaFacts,
    format: Format,
    quality: Quality,
    size: Size,
    encoders: &EncoderCaps,
) -> Plan {
    let choice = Choice {
        format,
        quality,
        size,
    };
    plan_media(facts, choice, &caps(), encoders, None)
}

#[track_caller]
fn sized_work(
    facts: &MediaFacts,
    format: Format,
    quality: Quality,
    size: Size,
    encoders: &EncoderCaps,
) -> Work {
    match sized(facts, format, quality, size, encoders) {
        Plan::Work(work) => work,
        other => panic!("{size:?}: no work: {other:?}"),
    }
}

#[track_caller]
fn encoded_to(facts: &MediaFacts, size: Size) -> (u32, u32) {
    let work = sized_work(facts, Format::Mp4, Quality::High, size, &AMF);
    let encode = streams(&work).encoded().expect("encoded").clone();
    (encode.width, encode.height)
}

/// An MP4 with a picture of `width` x `height` in HEVC, which High copies, and AAC sound.
fn phone(width: u32, height: u32) -> MediaFacts {
    let mut facts = of_codec(VideoCodec::Hevc);
    facts.media.container = Container::Mp4;
    facts.video_facts.extension = "mp4".into();
    picture(&mut facts).width = width;
    picture(&mut facts).height = height;
    facts
}

#[test]
fn a_video_larger_than_the_size_is_encoded_at_high_and_keeps_its_sound() {
    let facts = phone(3840, 2160);
    let work = sized_work(&facts, Format::Mp4, Quality::High, Size::FullHd, &AMF);
    let plan = streams(&work);
    let encode = plan.encoded().unwrap();
    assert_eq!((encode.width, encode.height), (1920, 1080));
    assert!(matches!(plan.audio[..], [AudioAction::Copy { .. }]));
    // Within the size already: as with the original one.
    let within = phone(1920, 1080);
    let skipped = Plan::Skip(Skip::SameFormat);
    assert_eq!(
        sized(&within, Format::Mp4, Quality::High, Size::FullHd, &AMF),
        skipped
    );
    assert_eq!(
        sized(&facts, Format::Mp4, Quality::High, Size::Original, &AMF),
        skipped
    );
    assert_eq!(
        sized(&facts, Format::Mp4, Quality::High, Size::Uhd, &AMF),
        skipped
    );
}

#[test]
fn the_size_is_of_the_longest_side_as_seen() {
    assert_eq!(encoded_to(&phone(2160, 3840), Size::FullHd), (1080, 1920));
    let upright = phone(1080, 1920);
    assert_eq!(
        sized(&upright, Format::Mp4, Quality::High, Size::FullHd, &AMF),
        Plan::Skip(Skip::SameFormat)
    );
    // Sizes are those the file holds, before the picture is turned.
    let mut turned = phone(3840, 2160);
    turned.video_facts.rotation = 90;
    assert_eq!(encoded_to(&turned, Size::FullHd), (1920, 1080));
}

#[test]
fn a_picture_whose_pixels_are_not_square_is_measured_as_seen() {
    // 1440 x 1080 shown as 1920 x 1080.
    let mut facts = phone(1440, 1080);
    facts.video_facts.pixel_aspect = Some(13_333);
    assert_eq!(
        sized(&facts, Format::Mp4, Quality::High, Size::FullHd, &AMF),
        Plan::Skip(Skip::SameFormat)
    );
    assert_eq!(encoded_to(&facts, Size::Hd), (960, 720));
    // 720 x 576 shown as 1024 x 576.
    let mut facts = phone(720, 576);
    facts.video_facts.pixel_aspect = Some(14_222);
    assert_eq!(encoded_to(&facts, Size::Custom(640)), (450, 360));
}

#[test]
fn a_side_that_is_odd_is_cut_and_one_that_would_vanish_is_two() {
    assert_eq!(encoded_to(&phone(1921, 1081), Size::FullHd), (1920, 1080));
    assert_eq!(encoded_to(&phone(1001, 563), Size::Custom(640)), (640, 360));
    let work = sized_work(
        &phone(4000, 4),
        Format::Mp4,
        Quality::High,
        Size::Custom(320),
        &NONE,
    );
    let encode = streams(&work).encoded().unwrap();
    assert_eq!((encode.width, encode.height), (320, 2));
}

#[test]
fn sound_formats_take_no_notice_of_the_size() {
    let facts = phone(3840, 2160);
    for format in [Format::M4a, Format::Flac, Format::Wav] {
        let of = |size| sized(&facts, format, Quality::High, size, &NONE);
        assert_eq!(of(Size::Hd), of(Size::Original), "{format:?}");
    }
}

#[test]
fn what_follows_the_encoder_goes_by_the_new_size() {
    // Too large for H.264 until it is made smaller.
    let facts = phone(7680, 4320);
    let of = |size| sized_work(&facts, Format::Mp4, Quality::Medium, size, &AMF);
    let whole = of(Size::Original);
    let small = of(Size::FullHd);
    assert_eq!(word(&Plan::Work(whole)), "hevc_amf");
    let encode = streams(&small).encoded().unwrap();
    assert_eq!(word(&Plan::Work(small.clone())), "h264_amf");
    assert_eq!(encode.pixels_per_second, 1920 * 1080 * 24);
    // Reading it is what it was: the decoder of the card and the lane.
    assert!(encode.above_1080p());
    // The same without the card: the memory is that of a small picture, and of reading a large one.
    let memory = |facts: &MediaFacts, size| {
        let work = sized_work(facts, Format::Mp4, Quality::Medium, size, &NONE);
        streams(&work).encoded().unwrap().threads.unwrap().memory
    };
    let small = memory(&facts, Size::FullHd);
    assert!(small < memory(&facts, Size::Original), "{small}");
    assert!(
        small > memory(&phone(1920, 1080), Size::Original),
        "{small}"
    );
}

#[test]
fn the_cap_and_the_guess_of_the_bytes_shrink_with_the_area() {
    // A quarter of the side is a sixteenth of the area, whose power of 3/4 is an eighth.
    let mut facts = phone(7680, 4320);
    facts.video_facts.bitrate = Some(16_000_000);
    facts.bytes = 80_000_000;
    let work = sized_work(&facts, Format::Mp4, Quality::High, Size::FullHd, &NONE);
    let encode = streams(&work).encoded().unwrap();
    assert_eq!(encode.source_bitrate, Some(2_000_000));
    assert_eq!(work.bytes, Some(3_750_000));
    // Where the cap says nothing, the share of the source shrinks too.
    facts.media.duration = None;
    let work = sized_work(&facts, Format::Mp4, Quality::High, Size::FullHd, &NONE);
    assert_eq!(work.bytes, Some(10_000_000));
}

#[test]
fn a_picture_the_scaler_cannot_take_keeps_its_size_and_says_so() {
    let mut facts = phone(3840, 2160);
    facts.video_facts.colour.unscaled = true;
    facts.video_facts.pixel_format = Some("yuv420p10".into());
    let asked = |format, quality| sized_work(&facts, format, quality, Size::FullHd, &NONE);
    let copied = asked(Format::Mkv, Quality::High);
    assert_eq!(word(&Plan::Work(copied.clone())), "copy");
    assert!(copied.lost.contains(&Loss::Size));
    let encoded = asked(Format::Mkv, Quality::Medium);
    let encode = streams(&encoded).encoded().unwrap();
    assert_eq!((encode.width, encode.height), (3840, 2160));
    assert!(encoded.lost.contains(&Loss::Size));
    // Already within the size, nothing is lost.
    let within = sized_work(&facts, Format::Mkv, Quality::High, Size::Uhd, &NONE);
    assert!(!within.lost.contains(&Loss::Size));
    // One whose odd side alone is past the size would not be made smaller either.
    let mut odd = phone(1921, 1080);
    odd.video_facts.colour.unscaled = true;
    odd.video_facts.pixel_format = Some("yuv420p10".into());
    let cut = sized_work(&odd, Format::Mkv, Quality::Medium, Size::FullHd, &NONE);
    assert!(!cut.lost.contains(&Loss::Size));
    // Nor can one that has no base under Dolby Vision, which only a copy keeps.
    let mut facts = dolby(5, false);
    picture(&mut facts).width = 3840;
    picture(&mut facts).height = 2160;
    let work = sized_work(&facts, Format::Mkv, Quality::High, Size::FullHd, &NONE);
    assert_eq!(word(&Plan::Work(work.clone())), "copy");
    assert!(work.lost.contains(&Loss::Size));
}

#[test]
fn a_picture_of_no_known_size_is_as_before() {
    let facts = phone(0, 0);
    for size in [Size::Original, Size::FullHd] {
        assert_eq!(
            sized(&facts, Format::Mp4, Quality::High, size, &AMF),
            Plan::Skip(Skip::SameFormat)
        );
        let refused = sized(&facts, Format::Mp4, Quality::Medium, size, &AMF);
        assert!(matches!(refused, Plan::Refuse(Refusal::Unreadable(_))));
    }
}

#[test]
fn a_camera_original_is_always_encoded_as_a_sphere_of_both_lenses() {
    let mut camera = of_codec(VideoCodec::H264);
    camera.video_facts.extension = "insv".into();
    camera.video_facts.other_videos = 1;
    // The text track some cameras write.
    add_subtitles(&mut camera, SubCodec::MovText);
    camera.video_facts.camera = Some(Camera::Lenses(Lenses {
        lie: Lie::Tracks,
        size: (2880, 2880),
        bytes: 2 * camera.bytes,
        bitrate: Some(90_000_000),
    }));
    for format in [Format::Mp4, Format::Mkv, Format::Mov] {
        let work = work(&camera, format, Quality::High, &AMF);
        let plan = streams(&work);
        let encode = plan.encoded().expect("encoded");
        assert_eq!((encode.width, encode.height), (5760, 2880));
        assert_eq!(encode.source_bitrate, Some(90_000_000));
        assert_eq!(plan.spherical, format != Format::Mov);
        assert!(plan.unroll.is_some());
        assert!(!args::decodes_on_card(plan));
        assert_eq!(work.lost.contains(&Loss::Spherical), format == Format::Mov);
        assert!(!work.lost.contains(&Loss::OtherVideos));
        assert!(plan.subtitles.is_empty() && !work.lost.contains(&Loss::Subtitles));
    }
    for (found, refused) in [
        (Camera::OneLens, Refusal::MissingLens),
        (
            Camera::Unfit,
            Refusal::Unreadable("the two lens pictures do not fit together".into()),
        ),
    ] {
        camera.video_facts.camera = Some(found);
        assert_eq!(
            plan(&camera, Format::Mp4, Quality::High, &AMF),
            Plan::Refuse(refused)
        );
        assert_eq!(
            plan(&camera, Format::Gif, Quality::High, &AMF),
            Plan::Refuse(Refusal::Camera360)
        );
    }
}
