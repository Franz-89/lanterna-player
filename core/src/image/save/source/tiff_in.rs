//! The TIFFs FFmpeg cannot decode and gives as a black picture without a word: those in tiles, those
//! with JPEG inside. They are read here, a strip or tile at a time.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use tiff::decoder::{Decoder, Limits};
use tiff::tags::Tag;
use tiff::{ColorType, TiffError};

use super::containers;
use crate::error::{CoreError, Result};
use crate::image::convert::check_dimensions;
use crate::image::edit::{PixelBuf, Samples, picture_samples};

/// The longest side of a tile. A strip may say it has any number of rows.
const MAX_TILE: u32 = 1 << 16;

/// The picture of the TIFF at `path` as [`decode`] gives it; `None` for one FFmpeg decodes.
pub(super) fn read(path: &Path, cancel: &AtomicBool) -> Option<Result<PixelBuf>> {
    let (version, tags) = containers::tiff_numbers(path, [259, 322, 324])?;
    if version == 43 {
        return Some(Err(unsupported("a BigTIFF")));
    }
    let [compression, tile_width, tiles] = tags;
    let black = tile_width.is_some() || tiles.is_some() || matches!(compression, Some(6 | 7));
    black.then(|| decode(path, cancel))
}

fn unsupported(why: &str) -> CoreError {
    CoreError::Unsupported(format!("TIFF: {why}"))
}

fn failure(error: TiffError) -> CoreError {
    match error {
        TiffError::UnsupportedError(_) | TiffError::LimitsExceeded => {
            unsupported(&error.to_string())
        }
        TiffError::IoError(e) => e.into(),
        _ => CoreError::Io(format!("TIFF: {error}")),
    }
}

/// What the samples of a pixel are.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stored {
    Grey,
    GreyAlpha,
    Rgb,
    Rgba,
    YCbCr,
}

impl Stored {
    fn channels(self) -> usize {
        match self {
            Stored::Grey => 1,
            Stored::GreyAlpha => 2,
            Stored::Rgb | Stored::YCbCr => 3,
            Stored::Rgba => 4,
        }
    }

    /// The channels of RGB or RGBA the sample number `at` goes to.
    fn goes_to(self, at: usize) -> std::ops::Range<usize> {
        match (self, at) {
            (Stored::Grey | Stored::GreyAlpha, 0) => 0..3,
            (Stored::GreyAlpha, _) => 3..4,
            _ => at..at + 1,
        }
    }
}

type Reader = Decoder<BufReader<File>>;

/// The first picture of the TIFF at `path` as it is stored: RGB, or RGBA with the alpha the file has.
fn decode(path: &Path, cancel: &AtomicBool) -> Result<PixelBuf> {
    let file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut limits = Limits::default();
    limits.decoding_buffer_size = usize::MAX;
    limits.intermediate_buffer_size = usize::MAX;
    let mut decoder = Decoder::new(BufReader::new(file))
        .map_err(failure)?
        .with_limits(limits);
    let (width, height) = decoder.dimensions().map_err(failure)?;
    check_dimensions(width, height)?;
    let (stored, bits) = match decoder.colortype().map_err(failure)? {
        ColorType::Gray(bits) => (Stored::Grey, bits),
        ColorType::Multiband {
            bit_depth,
            num_samples: 2,
        } => (Stored::GreyAlpha, bit_depth),
        ColorType::RGB(bits) => (Stored::Rgb, bits),
        ColorType::RGBA(bits) => (Stored::Rgba, bits),
        ColorType::YCbCr(bits) => (Stored::YCbCr, bits),
        _ => return Err(unsupported("colours that are neither grey nor RGB")),
    };
    let formats = numbers(&mut decoder, Tag::SampleFormat)?;
    let small = stored == Stored::Grey && matches!(bits, 1 | 2 | 4);
    let known = small || bits == 8 || bits == 16 && stored != Stored::YCbCr;
    if !known || formats.iter().any(|format| *format != 1) {
        return Err(unsupported(
            "samples that are not whole numbers of 8 or 16 bits",
        ));
    }
    let planar = numbers(&mut decoder, Tag::PlanarConfiguration)?.first() == Some(&2);
    if stored == Stored::YCbCr && !(usual_ycc(&mut decoder)? && !planar) {
        return Err(unsupported("an unusual kind of YCbCr"));
    }
    let chunk = decoder.chunk_dimensions();
    let tiles = numbers(&mut decoder, Tag::TileOffsets)?;
    let (offsets, lengths) = if tiles.is_empty() {
        let offsets = numbers(&mut decoder, Tag::StripOffsets)?;
        (offsets, numbers(&mut decoder, Tag::StripByteCounts)?)
    } else {
        if chunk.0.max(chunk.1) > MAX_TILE {
            return Err(unsupported("tiles larger than any picture"));
        }
        (tiles, numbers(&mut decoder, Tag::TileByteCounts)?)
    };
    if lengths.contains(&0) {
        return Err(unsupported("parts of the picture that are not stored"));
    }
    let ends = offsets.iter().zip(&lengths);
    if ends.into_iter().any(|(at, n)| at.saturating_add(*n) > len) {
        return Err(CoreError::Io("the file is cut short".into()));
    }

    let channels = match stored {
        Stored::GreyAlpha | Stored::Rgba => 4,
        _ => 3,
    };
    let deep = bits == 16;
    let count = picture_samples(width, height, channels, if deep { 2 } else { 1 })?;
    let layout = Layout {
        size: (width as usize, height as usize),
        chunk,
        stored,
        channels,
        planar,
    };
    let samples = if deep {
        let out = layout.read(&mut decoder, zeroed(count)?, cancel, |bytes, row| {
            let values = bytes.as_chunks::<2>().0;
            row.extend(values.iter().map(|b| u16::from_ne_bytes(*b)));
        })?;
        Samples::Sixteen(out)
    } else {
        let most = (1u16 << bits.min(8)) - 1;
        let mut out = layout.read(&mut decoder, zeroed(count)?, cancel, |bytes, row| {
            if bits == 8 {
                return row.extend_from_slice(bytes);
            }
            for byte in bytes {
                for at in (0..8).step_by(usize::from(bits)) {
                    let value = u16::from(byte << at >> (8 - bits));
                    row.push((value * 255 / most) as u8);
                }
            }
        })?;
        if stored == Stored::YCbCr {
            for pixel in out.as_chunks_mut::<3>().0 {
                *pixel = rgb_of(*pixel);
            }
        }
        Samples::Eight(out)
    };
    PixelBuf::new(width, height, channels, samples)
}

fn zeroed<T: Copy + Default>(count: usize) -> Result<Vec<T>> {
    let mut out = Vec::new();
    out.try_reserve_exact(count)
        .map_err(|_| CoreError::Io("not enough memory".into()))?;
    out.resize(count, T::default());
    Ok(out)
}

/// The values of a tag; none when the file does not have it.
fn numbers(decoder: &mut Reader, tag: Tag) -> Result<Vec<u64>> {
    let values = decoder.find_tag_unsigned_vec(tag).map_err(failure)?;
    Ok(values.unwrap_or_default())
}

/// Whether the YCbCr is that of a JPEG: the weights of BT.601 and the full range, which are also
/// meant when the file says nothing.
fn usual_ycc(decoder: &mut Reader) -> Result<bool> {
    let mut is = |tag: u16, wanted: &[f64]| -> Result<bool> {
        let Some(value) = decoder.find_tag(Tag::Unknown(tag)).map_err(failure)? else {
            return Ok(true);
        };
        let found = value.into_f64_vec().map_err(failure)?;
        Ok(found.len() == wanted.len()
            && found.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 0.002))
    };
    Ok(is(529, &[0.299, 0.587, 0.114])? && is(532, &[0.0, 255.0, 128.0, 255.0, 128.0, 255.0])?)
}

fn rgb_of([y, cb, cr]: [u8; 3]) -> [u8; 3] {
    // In parts of 65536, rounded.
    let (y, cb, cr) = (i32::from(y) << 16, i32::from(cb) - 128, i32::from(cr) - 128);
    let level = |v: i32| ((v + (1 << 15)) >> 16).clamp(0, 255) as u8;
    [
        level(y + 91_881 * cr),
        level(y - 22_554 * cb - 46_802 * cr),
        level(y + 116_130 * cb),
    ]
}

/// Where the samples of the file go.
struct Layout {
    size: (usize, usize),
    /// Width and height of a strip or tile.
    chunk: (u32, u32),
    stored: Stored,
    /// Of the picture made.
    channels: usize,
    planar: bool,
}

impl Layout {
    /// Fills `out`, all zero, with the picture; `unpack` adds the samples of a row of bytes to a row.
    fn read<S: Copy>(
        &self,
        decoder: &mut Reader,
        mut out: Vec<S>,
        cancel: &AtomicBool,
        unpack: impl Fn(&[u8], &mut Vec<S>),
    ) -> Result<Vec<S>> {
        let (width, height) = self.size;
        let (across, down) = (self.chunk.0 as usize, self.chunk.1 as usize);
        // A plane has one sample of each pixel, else they lie side by side.
        let (planes, side_by_side) = if self.planar {
            (self.stored.channels(), 1)
        } else {
            (1, self.stored.channels())
        };
        let mut bytes = Vec::new();
        let mut row = Vec::new();
        let mut index = 0;
        for plane in 0..planes {
            for top in (0..height).step_by(down) {
                for left in (0..width).step_by(across) {
                    if cancel.load(Ordering::Relaxed) {
                        return Err(CoreError::Cancelled);
                    }
                    let layout = decoder.image_chunk_buffer_layout(index).map_err(failure)?;
                    bytes.resize(layout.complete_len, 0);
                    decoder
                        .read_chunk_bytes(index, &mut bytes)
                        .map_err(failure)?;
                    index += 1;
                    let (w, h) = (across.min(width - left), down.min(height - top));
                    // The last tiles of a plane may come with the rows past the edge.
                    let stride = layout.row_stride.map_or(bytes.len(), |n| n.get());
                    for (y, packed) in bytes.chunks_exact(stride).take(h).enumerate() {
                        row.clear();
                        unpack(packed, &mut row);
                        let start = ((top + y) * width + left) * self.channels;
                        let line = &mut out[start..start + w * self.channels];
                        let pixels = row.chunks_exact(side_by_side);
                        for (pixel, samples) in line.chunks_exact_mut(self.channels).zip(pixels) {
                            for (at, sample) in samples.iter().enumerate() {
                                pixel[self.stored.goes_to(plane + at)].fill(*sample);
                            }
                        }
                    }
                }
            }
        }
        Ok(out)
    }
}
