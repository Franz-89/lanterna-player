use super::*;

const H264: OutVideo = OutVideo::H264;
const HEVC: OutVideo = OutVideo::Hevc;
const LEVELS: [Quality; 3] = [Quality::High, Quality::Medium, Quality::Small];

/// The arguments of the three levels, each as one line.
fn lines(encoder: Encoder, out: OutVideo, ten_bit: bool, bitrate: Option<u64>) -> [String; 3] {
    LEVELS.map(|quality| {
        quality_args(encoder, out, ten_bit, quality, bitrate)
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ")
    })
}

fn hardware(encoder: HwEncoder) -> Encoder {
    Encoder::Hardware(encoder)
}

#[test]
fn amf() {
    let h264 = [(20, 22), (26, 28), (31, 33)]
        .map(|(i, p)| format!("-rc cqp -qp_i {i} -qp_p {p} -qp_b {p} -quality balanced"));
    let hevc = [(20, 22), (26, 28), (31, 33)]
        .map(|(i, p)| format!("-rc cqp -qp_i {i} -qp_p {p} -quality balanced"));
    assert_eq!(lines(hardware(HwEncoder::Amf), H264, false, None), h264);
    assert_eq!(lines(hardware(HwEncoder::Amf), HEVC, false, None), hevc);
}

#[test]
fn nvenc() {
    assert_eq!(
        lines(hardware(HwEncoder::Nvenc), H264, false, None),
        [21, 26, 31].map(|cq| format!("-preset p4 -rc vbr -cq {cq}"))
    );
}

#[test]
fn video_toolbox() {
    assert_eq!(
        lines(hardware(HwEncoder::VideoToolbox), H264, false, None),
        [65, 50, 38].map(|q| format!("-q:v {q}"))
    );
}

#[test]
fn va_api() {
    assert_eq!(
        lines(hardware(HwEncoder::Vaapi), H264, false, None),
        [21, 26, 31].map(|qp| format!("-rc_mode CQP -qp {qp}"))
    );
}

#[test]
fn media_foundation() {
    assert_eq!(
        lines(hardware(HwEncoder::MediaFoundation), H264, false, None),
        [80, 60, 40].map(|q| format!("-rate_control quality -quality {q} -hw_encoding 1"))
    );
}

#[test]
fn svt_av1() {
    // The codec of the graphics card does not matter to it.
    for out in [H264, HEVC] {
        assert_eq!(
            lines(Encoder::SvtAv1, out, false, None),
            [25, 36, 46].map(|crf| format!("-preset 8 -crf {crf}"))
        );
    }
}

#[test]
fn ten_bit_hevc_asks_for_main10() {
    let plain = lines(hardware(HwEncoder::Nvenc), HEVC, false, None);
    let ten_bit = lines(hardware(HwEncoder::Nvenc), HEVC, true, None);
    assert_eq!(
        ten_bit,
        plain.map(|line| format!("{line} -profile:v main10"))
    );
    // AV1 has one profile for both depths.
    assert_eq!(
        lines(Encoder::SvtAv1, HEVC, true, None),
        lines(Encoder::SvtAv1, HEVC, false, None)
    );
}

#[test]
fn the_cap_is_given_where_it_holds_with_constant_quality() {
    let capped = |encoder, bitrate| {
        let plain = lines(encoder, H264, false, None);
        let with = lines(encoder, H264, false, Some(bitrate));
        [0, 1, 2].map(|i| with[i].strip_prefix(&plain[i]).unwrap().to_string())
    };
    for encoder in [hardware(HwEncoder::Nvenc), Encoder::SvtAv1] {
        assert_eq!(capped(encoder, 8_000_000), [" -maxrate 12000000"; 3]);
        assert_eq!(capped(encoder, 0), ["", "", ""]);
    }
    // AMF, Media Foundation and VA-API ignore it in these modes.
    for encoder in [
        HwEncoder::Amf,
        HwEncoder::MediaFoundation,
        HwEncoder::Vaapi,
        HwEncoder::VideoToolbox,
    ] {
        assert_eq!(capped(hardware(encoder), 8_000_000), ["", "", ""]);
    }
}

#[test]
fn svt_av1_takes_at_most_100_megabits_of_cap() {
    let high = &lines(Encoder::SvtAv1, H264, false, Some(u64::MAX))[0];
    assert!(high.ends_with(" -maxrate 100000000"), "{high}");
}
