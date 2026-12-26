//! The arguments of each video encoder for High, Medium and Small.

use std::ffi::OsString;

use crate::convert::Quality;
use crate::media::encoders::{HwEncoder, OutVideo};

// The path holds for the example too, which loads this file by path.
#[cfg(test)]
#[path = "quality/tests.rs"]
mod tests;

/// What re-encodes the video of a converted file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Encoder {
    /// An encoder of the graphics card or of the system, H.264 or HEVC.
    Hardware(HwEncoder),
    /// SVT-AV1 on the processor.
    SvtAv1,
}

/// The most `-maxrate` SVT-AV1 accepts, in bits a second.
const SVT_MAX_RATE: u64 = 100_000_000;
/// Above this AMF is given no cap: older cards silently fall back to a low default.
const AMF_MAX_RATE: u64 = 100_000_000;
/// A cap is never under one bit a second for this many pixels shown a second (0.05 bit a pixel):
/// a very thin source keeps its quality in a less efficient format.
const PIXELS_PER_BIT: u64 = 20;

/// The cap of the output, from the bitrate of the source.
fn cap(source_bitrate: Option<u64>, pixels_per_second: Option<u64>) -> Option<u64> {
    let rate = source_bitrate.filter(|&rate| rate > 0)?;
    let floor = pixels_per_second.unwrap_or(0) / PIXELS_PER_BIT;
    Some(rate.saturating_add(rate / 2).max(floor))
}

/// The most bits a second `encoder` lets the video have, when it holds a cap at all.
pub(crate) fn ceiling(
    encoder: Encoder,
    source_bitrate: Option<u64>,
    pixels_per_second: u64,
) -> Option<u64> {
    let cap = cap(source_bitrate, Some(pixels_per_second));
    match encoder {
        Encoder::Hardware(HwEncoder::Amf) => amf_cap(cap),
        Encoder::Hardware(HwEncoder::Nvenc) => cap,
        Encoder::SvtAv1 => cap.map(|rate| rate.min(SVT_MAX_RATE)),
        Encoder::Hardware(_) => None,
    }
}

/// The cap as AMF takes it.
fn amf_cap(cap: Option<u64>) -> Option<u64> {
    cap.filter(|&cap| cap <= AMF_MAX_RATE)
}

/// The arguments that follow `-c:v <name>`. `ten_bit` HEVC is Main10, and the frames go in as the
/// caller gives them. Media Foundation takes 8 bit only.
///
/// `source_bitrate` (bits a second) caps the output at 1.5 times as much, and no lower than
/// `pixels_per_second` (width x height x pictures a second) asks, where the encoder holds a cap
/// together with a level of quality: AMF (peak-constrained VBR with a floor on the QP; constant QP
/// without it, or above 100 Mbit/s), NVENC and SVT-AV1. Media Foundation and VA-API ignore a cap in
/// their quality modes, and VideoToolbox is given none.
pub(crate) fn quality_args(
    encoder: Encoder,
    out: OutVideo,
    ten_bit: bool,
    quality: Quality,
    source_bitrate: Option<u64>,
    pixels_per_second: Option<u64>,
) -> Vec<OsString> {
    // The value of High, Medium or Small.
    let pick = |levels: [u32; 3]| {
        levels[match quality {
            Quality::High => 0,
            Quality::Medium => 1,
            Quality::Small => 2,
        }]
    };
    let cap = cap(source_bitrate, pixels_per_second);
    let (mut line, cap) = match encoder {
        // The floor is the QP of the P frames of constant QP: about the same bytes.
        Encoder::Hardware(HwEncoder::Amf) => match amf_cap(cap) {
            Some(cap) => {
                let buffer = cap * 2;
                let floor = pick([22, 28, 33]);
                (
                    format!(
                        "-rc vbr_peak -b:v {cap} -maxrate {cap} -bufsize {buffer} \
                         -qmin {floor} -qmax 51 -quality balanced"
                    ),
                    None,
                )
            }
            None => {
                let (i, p) = (pick([20, 26, 31]), pick([22, 28, 33]));
                // A card that makes B-frames would give them a QP of its own.
                let b = match out {
                    OutVideo::H264 => format!(" -qp_b {p}"),
                    OutVideo::Hevc => String::new(),
                };
                (
                    format!("-rc cqp -qp_i {i} -qp_p {p}{b} -quality balanced"),
                    None,
                )
            }
        },
        Encoder::Hardware(HwEncoder::Nvenc) => (
            format!("-preset p4 -rc vbr -cq {}", pick([21, 26, 31])),
            cap,
        ),
        Encoder::Hardware(HwEncoder::VideoToolbox) => {
            (format!("-q:v {}", pick([65, 50, 38])), None)
        }
        Encoder::Hardware(HwEncoder::Vaapi) => {
            (format!("-rc_mode CQP -qp {}", pick([21, 26, 31])), None)
        }
        // Without `-hw_encoding` the system may pick its software encoder.
        Encoder::Hardware(HwEncoder::MediaFoundation) => (
            format!(
                "-rate_control quality -quality {} -hw_encoding 1",
                pick([80, 60, 40])
            ),
            None,
        ),
        // The converter has no other software encoder: Lanterna's FFmpeg has neither.
        Encoder::Hardware(HwEncoder::Libx264 | HwEncoder::OpenH264) => (String::new(), None),
        // Faster presets warn about visible defects.
        Encoder::SvtAv1 => (
            format!("-preset 8 -crf {}", pick([25, 36, 46])),
            cap.map(|rate| rate.min(SVT_MAX_RATE)),
        ),
    };
    if let Some(cap) = cap {
        line.push_str(&format!(" -maxrate {cap}"));
    }
    let no_main10 = matches!(
        encoder,
        Encoder::SvtAv1 | Encoder::Hardware(HwEncoder::MediaFoundation)
    );
    if out == OutVideo::Hevc && ten_bit && !no_main10 {
        line.push_str(" -profile:v main10");
    }
    line.split_whitespace().map(OsString::from).collect()
}
