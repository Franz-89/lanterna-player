use super::*;

const H264: OutVideo = OutVideo::H264;
const HEVC: OutVideo = OutVideo::Hevc;
const LEVELS: [Quality; 3] = [Quality::High, Quality::Medium, Quality::Small];

/// The arguments of the three levels, each as one line.
fn lines(encoder: Encoder, out: OutVideo, ten_bit: bool, bitrate: Option<u64>) -> [String; 3] {
    LEVELS.map(|quality| {
        quality_args(encoder, out, ten_bit, quality, bitrate, None)
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ")
    })
}

fn hardware(encoder: HwEncoder) -> Encoder {
    Encoder::Hardware(encoder)
}

/// The arguments of one hardware encoder for one output, High to Small.
struct Pinned {
    encoder: HwEncoder,
    out: OutVideo,
    ten_bit: bool,
    /// With no bitrate of the source.
    plain: [String; 3],
    /// With a source of 8 Mbit/s.
    capped: [String; 3],
}

/// Every hardware encoder, with each codec it makes, in 8 and 10 bit.
fn pinned() -> Vec<Pinned> {
    let amf_cqp = |out| {
        [(20, 22), (26, 28), (31, 33)].map(|(i, p)| {
            let b = if out == H264 {
                format!(" -qp_b {p}")
            } else {
                String::new()
            };
            format!("-rc cqp -qp_i {i} -qp_p {p}{b} -quality balanced")
        })
    };
    let amf_vbr = [22, 28, 33].map(|qp| {
        format!(
            "-rc vbr_peak -b:v 12000000 -maxrate 12000000 -bufsize 24000000 \
             -qmin {qp} -qmax 51 -quality balanced"
        )
    });
    let nvenc = [21, 26, 31].map(|cq| format!("-preset p4 -rc vbr -cq {cq}"));
    let nvenc_capped = nvenc
        .clone()
        .map(|line| format!("{line} -maxrate 12000000"));
    let video_toolbox = [65, 50, 38].map(|q| format!("-q:v {q}"));
    let va_api = [21, 26, 31].map(|qp| format!("-rc_mode CQP -qp {qp}"));
    let media_foundation =
        [80, 60, 40].map(|q| format!("-rate_control quality -quality {q} -hw_encoding 1"));
    let none = [(); 3].map(|()| String::new());

    let mut all = Vec::new();
    for encoder in HwEncoder::PREFERRED {
        for out in [H264, HEVC] {
            if !encoder.makes(out) {
                continue;
            }
            for ten_bit in [false, true] {
                let (plain, capped) = match encoder {
                    HwEncoder::Amf => (amf_cqp(out), amf_vbr.clone()),
                    HwEncoder::Nvenc => (nvenc.clone(), nvenc_capped.clone()),
                    HwEncoder::VideoToolbox => (video_toolbox.clone(), video_toolbox.clone()),
                    HwEncoder::Vaapi => (va_api.clone(), va_api.clone()),
                    HwEncoder::MediaFoundation => {
                        (media_foundation.clone(), media_foundation.clone())
                    }
                    HwEncoder::Libx264 | HwEncoder::OpenH264 => (none.clone(), none.clone()),
                };
                // Media Foundation takes no 10-bit HEVC.
                let main10 = ten_bit && out == HEVC && encoder != HwEncoder::MediaFoundation;
                let profile = |line: String| {
                    if main10 {
                        format!("{line} -profile:v main10")
                    } else {
                        line
                    }
                };
                all.push(Pinned {
                    encoder,
                    out,
                    ten_bit,
                    plain: plain.map(profile),
                    capped: capped.map(profile),
                });
            }
        }
    }
    all
}

#[test]
fn hardware_encoders_without_the_bitrate_of_the_source() {
    for p in pinned() {
        assert_eq!(
            lines(hardware(p.encoder), p.out, p.ten_bit, None),
            p.plain,
            "{:?} {:?} ten_bit={}",
            p.encoder,
            p.out,
            p.ten_bit
        );
    }
}

#[test]
fn hardware_encoders_with_the_bitrate_of_the_source() {
    for p in pinned() {
        assert_eq!(
            lines(hardware(p.encoder), p.out, p.ten_bit, Some(8_000_000)),
            p.capped,
            "{:?} {:?} ten_bit={}",
            p.encoder,
            p.out,
            p.ten_bit
        );
    }
}

#[test]
fn svt_av1() {
    let plain = [25, 36, 46].map(|crf| format!("-preset 8 -crf {crf}"));
    let capped = plain
        .clone()
        .map(|line| format!("{line} -maxrate 12000000"));
    // The codec asked of the graphics card does not matter to it, and AV1 has one profile for both depths.
    for out in [H264, HEVC] {
        for ten_bit in [false, true] {
            assert_eq!(lines(Encoder::SvtAv1, out, ten_bit, None), plain);
            assert_eq!(
                lines(Encoder::SvtAv1, out, ten_bit, Some(8_000_000)),
                capped
            );
        }
    }
}

#[test]
fn a_bitrate_of_zero_is_no_bitrate() {
    for encoder in [
        hardware(HwEncoder::Amf),
        hardware(HwEncoder::Nvenc),
        Encoder::SvtAv1,
    ] {
        assert_eq!(
            lines(encoder, H264, false, Some(0)),
            lines(encoder, H264, false, None)
        );
    }
}

#[test]
fn the_cap_stays_within_what_each_encoder_takes() {
    let huge = Some(u64::MAX);
    let svt = &lines(Encoder::SvtAv1, H264, false, huge)[0];
    assert!(svt.ends_with(" -maxrate 100000000"), "{svt}");
}

/// The line of High for a source of `bitrate` showing `pixels` a second.
fn high(encoder: Encoder, bitrate: Option<u64>, pixels: Option<u64>) -> String {
    quality_args(encoder, H264, false, Quality::High, bitrate, pixels)
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(" ")
}

/// 1080p at 24 pictures a second.
const FILM: u64 = 1920 * 1080 * 24;

#[test]
fn a_thin_source_has_a_cap_of_a_twentieth_of_a_bit_for_each_pixel_shown() {
    for encoder in [hardware(HwEncoder::Nvenc), Encoder::SvtAv1] {
        let line = high(encoder, Some(500_000), Some(FILM));
        assert!(line.ends_with(" -maxrate 2488320"), "{line}");
        // A source above it keeps its own.
        let line = high(encoder, Some(8_000_000), Some(FILM));
        assert!(line.ends_with(" -maxrate 12000000"), "{line}");
        // Without the bitrate of the source there is no cap to raise.
        let line = high(encoder, None, Some(FILM));
        assert!(!line.contains("-maxrate"), "{line}");
    }
    let line = high(hardware(HwEncoder::Amf), Some(500_000), Some(FILM));
    assert!(line.contains(" -b:v 2488320 -maxrate 2488320 "), "{line}");
}

#[test]
fn amf_is_given_constant_quality_above_a_cap_of_100_mbit() {
    let amf = hardware(HwEncoder::Amf);
    let line = high(amf, Some(66_666_666), None);
    assert!(line.contains(" -maxrate 99999999 "), "{line}");
    let line = high(amf, Some(66_666_668), None);
    assert!(line.starts_with("-rc cqp "), "{line}");
    assert_eq!(high(amf, Some(u64::MAX), None), high(amf, None, None));
    // The floor too: 8K at 120 pictures a second asks more.
    let line = high(amf, Some(1_000_000), Some(7680 * 4320 * 120));
    assert!(line.starts_with("-rc cqp "), "{line}");
}
