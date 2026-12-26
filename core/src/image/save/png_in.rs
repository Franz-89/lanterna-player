//! Reads a PNG at full depth: 8 or 16 bits, gray, palette and alpha all become RGB or RGBA.

use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::Path;

use super::extras::Extras;
use super::integrity::{Ended, PNG_END};
use crate::error::{CoreError, Result};
use crate::image::convert::check_dimensions;
use crate::image::convert::png_out::Ancillary;
use crate::image::edit::{PixelBuf, Samples, picture_samples};

/// Largest buffer the decoder may allocate: 400 million pixels of 8 bytes.
const MAX_DECODE_BYTES: usize = 3_200_000_000;

/// A decoded PNG with what its chunks say about it.
pub(in crate::image) struct Decoded {
    pub(in crate::image) pixels: PixelBuf,
    pub(super) icc: Option<Vec<u8>>,
    pub(super) cicp: Option<[u8; 4]>,
    pub(super) exif: Option<Vec<u8>>,
    /// The text chunks and the physical size.
    pub(super) ancillary: Ancillary,
    /// Some text was not kept.
    pub(super) text_lost: bool,
    /// See [`has_other_colours`].
    pub(super) other_colours: bool,
}

/// Whether the PNG says by `gAMA` or `cHRM` alone, which are not followed, that its colours are not
/// those of sRGB.
pub(in crate::image) fn has_other_colours(info: &png::Info) -> bool {
    if info.icc_profile.is_some()
        || info.coding_independent_code_points.is_some()
        || info.srgb.is_some()
    {
        return false;
    }
    let far = |a: png::ScaledFloat, b: f32| (a.into_value() - b).abs() > 0.005;
    let gamma = info.gama_chunk.is_some_and(|gamma| far(gamma, 0.45455));
    gamma
        || info.chrm_chunk.is_some_and(|c| {
            [
                (c.white, (0.3127, 0.3290)),
                (c.red, (0.64, 0.33)),
                (c.green, (0.30, 0.60)),
                (c.blue, (0.15, 0.06)),
            ]
            .into_iter()
            .any(|(a, b)| far(a.0, b.0) || far(a.1, b.1))
        })
}

fn io(e: impl std::fmt::Display) -> CoreError {
    CoreError::Io(format!("PNG: {e}"))
}

pub(in crate::image) fn read(path: &Path) -> Result<Decoded> {
    decode(File::open(path)?)
}

/// [`read`] of a picture that is converted: one that lacks only the mark of its end is whole.
pub(super) fn read_ended(path: &Path) -> Result<Decoded> {
    decode(Ended::new(File::open(path)?, PNG_END)?)
}

fn decode(file: impl Read + Seek) -> Result<Decoded> {
    let mut decoder = png::Decoder::new_with_limits(
        BufReader::new(file),
        png::Limits {
            bytes: MAX_DECODE_BYTES,
        },
    );
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().map_err(io)?;
    let (width, height) = {
        let info = reader.info();
        (info.width, info.height)
    };
    check_dimensions(width, height)?;
    let (color, depth) = reader.output_color_type();
    let channels = match color {
        png::ColorType::Grayscale | png::ColorType::Rgb | png::ColorType::Indexed => 3,
        png::ColorType::GrayscaleAlpha | png::ColorType::Rgba => 4,
    };
    let sample_bytes = if depth == png::BitDepth::Sixteen {
        2
    } else {
        1
    };
    // What `to_pixels` makes of the decoded rows: checked before the rows are read.
    picture_samples(width, height, channels, sample_bytes)?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| io("the picture is too large"))?;
    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(size)
        .map_err(|_| io("not enough memory"))?;
    buffer.resize(size, 0);
    let frame = reader.next_frame(&mut buffer).map_err(io)?;
    buffer.truncate(frame.buffer_size());
    let pixels = to_pixels(width, height, frame.color_type, frame.bit_depth, buffer)?;
    // The chunks after the picture data are read only now; a file that ends early has no more.
    let _ = reader.finish();
    let info = reader.info();
    let icc = info.icc_profile.as_ref().map(|p| p.to_vec());
    let cicp = info.coding_independent_code_points.map(|c| {
        [
            c.color_primaries,
            c.transfer_function,
            c.matrix_coefficients,
            u8::from(c.is_video_full_range_image),
        ]
    });
    let exif = info.exif_metadata.as_ref().map(|e| e.to_vec());
    let other_colours = has_other_colours(info);
    let (ancillary, text_lost) = ancillary(info);
    Ok(Decoded {
        pixels,
        icc,
        cicp,
        exif,
        ancillary,
        text_lost,
        other_colours,
    })
}

/// The keyword of the text that holds the XMP packet, which travels on its own.
const XMP_KEYWORD: &str = "XML:com.adobe.xmp";

/// Keywords whose text is not carried because it would be false in the new file: the raw profiles
/// of some programs repeat the EXIF block of the old file, and `Thumb::` describes its file.
fn is_stale(keyword: &str) -> bool {
    keyword.starts_with("Raw profile type") || keyword.starts_with("Thumb::")
}

/// The texts and the physical size of `info`, within the size [`Extras`] allows; whether some text
/// was left out.
fn ancillary(info: &png::Info) -> (Ancillary, bool) {
    use png::text_metadata::{ITXtChunk, TEXtChunk, ZTXtChunk};
    // What a compressed text may grow to.
    const INFLATED: usize = 1 << 20;
    let mut out = Ancillary {
        pixel_dims: info.pixel_dims,
        ..Ancillary::default()
    };
    let (mut used, mut lost) = (0, false);
    for t in info
        .uncompressed_latin1_text
        .iter()
        .filter(|t| t.keyword != XMP_KEYWORD)
    {
        if is_stale(&t.keyword) || !Extras::text_fits(&mut used, t.keyword.len() + t.text.len()) {
            lost = true;
        } else {
            out.latin1.push(TEXtChunk::new(&t.keyword, &t.text));
        }
    }
    for t in info
        .compressed_latin1_text
        .iter()
        .filter(|t| t.keyword != XMP_KEYWORD)
    {
        if !Extras::has_room(used) {
            lost = true;
            continue;
        }
        let mut t = t.clone();
        let text = t
            .decompress_text_with_limit(INFLATED)
            .ok()
            .and_then(|()| t.get_text().ok());
        match text {
            Some(text)
                if !is_stale(&t.keyword)
                    && Extras::text_fits(&mut used, t.keyword.len() + text.len()) =>
            {
                out.compressed.push(ZTXtChunk::new(&t.keyword, text));
            }
            _ => lost = true,
        }
    }
    for t in info.utf8_text.iter().filter(|t| t.keyword != XMP_KEYWORD) {
        if !Extras::has_room(used) {
            lost = true;
            continue;
        }
        let mut t = t.clone();
        let text = t
            .decompress_text_with_limit(INFLATED)
            .ok()
            .and_then(|()| t.get_text().ok());
        match text {
            Some(text)
                if !is_stale(&t.keyword)
                    && Extras::text_fits(&mut used, t.keyword.len() + text.len()) =>
            {
                let mut chunk = ITXtChunk::new(&t.keyword, text);
                chunk.language_tag.clone_from(&t.language_tag);
                chunk.translated_keyword.clone_from(&t.translated_keyword);
                out.international.push(chunk);
            }
            _ => lost = true,
        }
    }
    (out, lost)
}

/// RGB or RGBA from what the decoder gives after expanding palettes and small depths.
fn to_pixels(
    width: u32,
    height: u32,
    color: png::ColorType,
    depth: png::BitDepth,
    bytes: Vec<u8>,
) -> Result<PixelBuf> {
    let (channels_in, channels) = match color {
        png::ColorType::Grayscale => (1, 3),
        png::ColorType::GrayscaleAlpha => (2, 4),
        png::ColorType::Rgb => (3, 3),
        png::ColorType::Rgba => (4, 4),
        png::ColorType::Indexed => return Err(io("a palette was not expanded")),
    };
    let sixteen = match depth {
        png::BitDepth::Eight => false,
        png::BitDepth::Sixteen => true,
        _ => return Err(io("a small depth was not expanded")),
    };
    let wide = channels_in != channels;
    let samples = if sixteen {
        let values: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_be_bytes(*b))
            .collect();
        Samples::Sixteen(if wide {
            widen(&values, channels_in)
        } else {
            values
        })
    } else {
        Samples::Eight(if wide {
            widen(&bytes, channels_in)
        } else {
            bytes
        })
    };
    PixelBuf::new(width, height, channels, samples)
}

/// Gray (with alpha) to RGB (with alpha): the gray value three times.
fn widen<T: Copy>(values: &[T], channels_in: usize) -> Vec<T> {
    let mut out = Vec::with_capacity(values.len() / channels_in * (channels_in + 2));
    for px in values.chunks_exact(channels_in) {
        out.extend_from_slice(&[px[0], px[0], px[0]]);
        out.extend_from_slice(&px[1..]);
    }
    out
}
