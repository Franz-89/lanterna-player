//! Encodes a JPEG and puts the EXIF block and the ICC profile in it. The encoder is the `image`
//! crate's; nothing outside this file knows that.

use image::ExtendedColorType;
use image::codecs::jpeg::JpegEncoder;

use super::exif::MAX_JPEG_EXIF;
use crate::common::binary::jpeg::{Marker, marker};
use crate::error::{CoreError, Result};
use crate::image::edit::{PixelBuf, Samples};

/// The quality of every saved JPEG.
pub(super) const QUALITY: u8 = 92;
const EXIF_HEADER: &[u8] = b"Exif\0\0";
const XMP_HEADER: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
/// The most data a segment holds after its length field.
const MAX_SEGMENT: usize = 65_535 - 2;
const ICC_NAME: &[u8] = b"ICC_PROFILE\0";
/// The data of one APP2 segment of a profile: 65 535 minus the length field, the name and the two
/// bytes that number the chunk.
const ICC_CHUNK: usize = 65_535 - 2 - ICC_NAME.len() - 2;

/// What goes into the file besides the picture.
#[derive(Clone, Copy, Default)]
pub(in crate::image) struct Metadata<'a> {
    /// The TIFF payload of an EXIF block, at most [`MAX_JPEG_EXIF`] bytes.
    pub(in crate::image) exif: Option<&'a [u8]>,
    pub(in crate::image) icc: Option<&'a [u8]>,
    /// The XMP packet, at most [`MAX_XMP`] bytes.
    pub(in crate::image) xmp: Option<&'a [u8]>,
    /// The payload of an APP13 segment.
    pub(in crate::image) iptc: Option<&'a [u8]>,
    /// Comments, one segment each.
    pub(in crate::image) comments: &'a [Vec<u8>],
}

/// The most an XMP packet can be to fit a segment with its namespace.
pub(in crate::image) const MAX_XMP: usize = MAX_SEGMENT - XMP_HEADER.len();

/// One segment `code` with `parts` as its data.
fn push_segment(out: &mut Vec<u8>, code: u8, parts: &[&[u8]]) -> Result<()> {
    let len: usize = parts.iter().map(|p| p.len()).sum();
    if len > MAX_SEGMENT {
        return Err(CoreError::InvalidArgument(
            "a metadata block does not fit a segment".into(),
        ));
    }
    out.extend_from_slice(&[0xFF, code]);
    out.extend_from_slice(&((len + 2) as u16).to_be_bytes());
    parts.iter().for_each(|p| out.extend_from_slice(p));
    Ok(())
}

/// A 16 bit sample as the nearest 8 bit one.
pub(in crate::image) fn round_to_eight(v: u16) -> u8 {
    ((u32::from(v) * 255 + 32_767) / 65_535) as u8
}

/// The pixels as 8 bit RGB; a picture with alpha is laid over white.
fn rgb8(pixels: &PixelBuf) -> Vec<u8> {
    let channels = pixels.channels();
    let mut out = Vec::with_capacity(pixels.width() as usize * pixels.height() as usize * 3);
    let mut push = |px: [u8; 4]| {
        if channels == 4 && px[3] != 255 {
            let a = u32::from(px[3]);
            out.extend(
                px[..3]
                    .iter()
                    .map(|&c| ((u32::from(c) * a + 255 * (255 - a) + 127) / 255) as u8),
            );
        } else {
            out.extend_from_slice(&px[..3]);
        }
    };
    match pixels.samples() {
        Samples::Eight(v) => v.chunks_exact(channels).for_each(|p| {
            push([p[0], p[1], p[2], if channels == 4 { p[3] } else { 255 }]);
        }),
        Samples::Sixteen(v) => v.chunks_exact(channels).for_each(|p| {
            push([
                round_to_eight(p[0]),
                round_to_eight(p[1]),
                round_to_eight(p[2]),
                if channels == 4 {
                    round_to_eight(p[3])
                } else {
                    255
                },
            ]);
        }),
    }
    out
}

/// A JPEG of `pixels` at `quality`, with `metadata` in its header.
pub(super) fn encode_jpeg(pixels: &PixelBuf, quality: u8, metadata: Metadata) -> Result<Vec<u8>> {
    let mut encoded = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut encoded, quality);
    let io = |e: image::ImageError| CoreError::Io(format!("JPEG encoder: {e}"));
    match (pixels.samples(), pixels.channels()) {
        (Samples::Eight(v), 3) => {
            encoder.encode(v, pixels.width(), pixels.height(), ExtendedColorType::Rgb8)
        }
        _ => encoder.encode(
            &rgb8(pixels),
            pixels.width(),
            pixels.height(),
            ExtendedColorType::Rgb8,
        ),
    }
    .map_err(io)?;
    insert_segments(encoded, metadata)
}

/// `segments` put after the SOI and the JFIF segment of the JPEG `encoded`.
pub(in crate::image) fn insert_segments(encoded: Vec<u8>, metadata: Metadata) -> Result<Vec<u8>> {
    let mut segments = Vec::new();
    if let Some(exif) = metadata.exif {
        if exif.len() > MAX_JPEG_EXIF {
            return Err(CoreError::InvalidArgument(
                "the EXIF block does not fit a segment".into(),
            ));
        }
        push_segment(&mut segments, 0xE1, &[EXIF_HEADER, exif])?;
    }
    if let Some(xmp) = metadata.xmp {
        push_segment(&mut segments, 0xE1, &[XMP_HEADER, xmp])?;
    }
    if let Some(icc) = metadata.icc {
        let chunks: Vec<&[u8]> = icc.chunks(ICC_CHUNK).collect();
        let count = u8::try_from(chunks.len())
            .map_err(|_| CoreError::InvalidArgument("the colour profile is too large".into()))?;
        for (i, chunk) in chunks.into_iter().enumerate() {
            push_segment(
                &mut segments,
                0xE2,
                &[ICC_NAME, &[i as u8 + 1, count], chunk],
            )?;
        }
    }
    if let Some(iptc) = metadata.iptc {
        push_segment(&mut segments, 0xED, &[iptc])?;
    }
    for comment in metadata.comments {
        push_segment(&mut segments, 0xFE, &[comment])?;
    }
    // The encoder writes the SOI and a JFIF segment first.
    let at = match marker(encoded.get(2..).unwrap_or_default()) {
        Marker::Segment {
            code: 0xE0,
            payload,
        } => 6 + payload as usize,
        _ => 2,
    };
    if encoded.len() < at {
        return Err(CoreError::Io(
            "JPEG encoder: the output is cut short".into(),
        ));
    }
    let mut out = Vec::with_capacity(encoded.len() + segments.len());
    out.extend_from_slice(&encoded[..at]);
    out.extend_from_slice(&segments);
    out.extend_from_slice(&encoded[at..]);
    Ok(out)
}
