//! The TIFFs FFmpeg cannot decode and gives as a black picture without a word: those in tiles, those
//! with JPEG inside. They are read here, a strip or tile at a time.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use tiff::decoder::ifd::Value;
use tiff::decoder::{Decoder, Limits};
use tiff::tags::{ByteOrder, Tag};
use tiff::{ColorType, TiffError};

use super::{containers, jpeg_in};
use crate::error::{CoreError, Result};
use crate::image::convert::check_dimensions;
use crate::image::edit::{PixelBuf, Samples, picture_samples};

/// The longest side of a tile. A strip may say it has any number of rows.
const MAX_TILE: u32 = 1 << 16;
/// The most samples of a pixel: a row of a tile is held with those that are not taken.
const MAX_SAMPLES: u64 = 8;
/// The longest side of a JPEG that the decoder takes.
const MAX_JPEG: u32 = 16_384;
/// The most pixels of a JPEG tile that is larger than the picture: all of it is decoded.
const MAX_SPARE_TILE: u64 = 1 << 24;
/// Enough of a JPEG for its size, in almost all of them.
const JPEG_HEAD: u64 = 64 * 1024;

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
        TiffError::UnsupportedError(_) => unsupported(&error.to_string()),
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
    // The parts of the picture, seen below to lie in the file. The limit for the values of a tag
    // stays: the crate makes room for as many as the file says before it reads them.
    let mut limits = Limits::default();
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
    let samples = numbers(&mut decoder, Tag::SamplesPerPixel)?;
    let samples = samples.first().copied().unwrap_or(1);
    if samples > MAX_SAMPLES {
        return Err(unsupported("too many samples in a pixel"));
    }
    let predictor = numbers(&mut decoder, Tag::Predictor)?;
    let predictor = predictor.first().copied().unwrap_or(1);
    let differences = predictor == 2;
    if stored == Stored::YCbCr && !(usual_ycc(&mut decoder)? && !planar) {
        return Err(unsupported("an unusual kind of YCbCr"));
    }
    let chunk = decoder.chunk_dimensions();
    let tiles = numbers(&mut decoder, Tag::TileOffsets)?;
    let in_tiles = !tiles.is_empty();
    let (offsets, lengths) = if !in_tiles {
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
    let compression = numbers(&mut decoder, Tag::Compression)?.first().copied();
    if compression == Some(7) {
        let components = if planar { 1 } else { samples };
        // A strip may say it has any number of rows; a tile is whole past the edge too.
        let part = if in_tiles {
            let pixels = u64::from(chunk.0) * u64::from(chunk.1);
            if pixels > MAX_SPARE_TILE.max(u64::from(width) * u64::from(height)) {
                return Err(unsupported("tiles much larger than the picture"));
            }
            chunk
        } else {
            (chunk.0, chunk.1.min(height))
        };
        let mut file = File::open(path)?;
        for (at, n) in offsets.iter().zip(&lengths) {
            fits(&mut file, *at, *n, part, components)?;
        }
    }

    let channels = match stored {
        Stored::GreyAlpha | Stored::Rgba => 4,
        _ => 3,
    };
    let deep = bits == 16;
    let count = picture_samples(width, height, channels, if deep { 2 } else { 1 })?;
    let taken = stored.channels();
    let mut lzw = None;
    if compression == Some(5) {
        let inverted = numbers(&mut decoder, Tag::PhotometricInterpretation)?.first() == Some(&0);
        if predictor > 2 || differences && small || inverted && stored != Stored::Grey {
            return Err(unsupported("an unusual kind of LZW"));
        }
        let samples = if planar { 1 } else { samples as usize };
        lzw = Some(Lzw {
            file: File::open(path)?,
            parts: offsets.into_iter().zip(lengths).collect(),
            across: chunk.0 as usize,
            bits: usize::from(bits),
            samples,
            taken: taken.min(samples),
            big_endian: decoder.byte_order() == ByteOrder::BigEndian,
            differences,
            inverted,
        });
    }
    let layout = Layout {
        size: (width as usize, height as usize),
        chunk,
        stored,
        channels,
        planar,
    };
    // The crate leaves out the samples that are not taken before it adds the differences up.
    let lag = (lzw.is_none() && differences && !planar && samples as usize != taken)
        .then_some(samples as usize);
    let lzw = &mut lzw;
    let samples = if deep {
        let out = layout.read(&mut decoder, lzw, zeroed(count)?, cancel, |bytes, row| {
            let values = bytes.as_chunks::<2>().0;
            row.extend(values.iter().map(|b| u16::from_ne_bytes(*b)));
            if let Some(lag) = lag {
                add_up_again(row, lag, taken, u16::wrapping_sub, u16::wrapping_add);
            }
        })?;
        Samples::Sixteen(out)
    } else {
        let most = (1u16 << bits.min(8)) - 1;
        let mut out = layout.read(&mut decoder, lzw, zeroed(count)?, cancel, |bytes, row| {
            if bits == 8 {
                row.extend_from_slice(bytes);
                if let Some(lag) = lag {
                    add_up_again(row, lag, taken, u8::wrapping_sub, u8::wrapping_add);
                }
                return;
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

/// The tiles of a TIFF packed with LZW. `tiff` takes one for cut short when its last bytes stand for
/// many samples and it is read a row at a time, as those past an edge are: `weezl` then says that it
/// did not go on, and gives samples all the same.
struct Lzw {
    file: File,
    /// Where each tile starts, and its length.
    parts: Vec<(u64, u64)>,
    /// The pixels of a row of a tile.
    across: usize,
    bits: usize,
    /// The samples of a pixel in a tile, and those of them that are taken, the first.
    samples: usize,
    taken: usize,
    big_endian: bool,
    differences: bool,
    inverted: bool,
}

impl Lzw {
    /// Puts the first `h` rows of a tile in `out`, `w` pixels of each and only the samples taken, and
    /// returns the bytes of a row.
    fn rows(&mut self, index: usize, (w, h): (usize, usize), out: &mut Vec<u8>) -> Result<usize> {
        let cut = || CoreError::Io("the file is cut short".into());
        let (at, len) = *self.parts.get(index).ok_or_else(cut)?;
        let mut row = vec![0; (self.across * self.samples * self.bits).div_ceil(8)];
        // A byte takes 18 bits at most, a code of 9 that begins the table again and its own. What the
        // file says beyond that is not of these rows, and every tile may say it.
        let most = (row.len() * h) as u64 * 9 / 4 + 64;
        let mut packed = Vec::new();
        self.file.seek(SeekFrom::Start(at))?;
        self.file
            .by_ref()
            .take(len.min(most))
            .read_to_end(&mut packed)?;
        let mut packed = &packed[..];
        let mut decoder =
            weezl::decode::Configuration::with_tiff_size_switch(weezl::BitOrder::Msb, 8)
                .with_yield_on_full_buffer(true)
                .build();
        let stride = (w * self.taken * self.bits).div_ceil(8);
        out.clear();
        out.try_reserve_exact(stride * h).map_err(|_| no_memory())?;
        for _ in 0..h {
            let mut rest = &mut row[..];
            // It may keep what it finds for the next call: only two for nothing are the end.
            let mut idle = false;
            while !rest.is_empty() {
                let got = decoder.decode_bytes(packed, rest);
                let nothing = got.consumed_in == 0 && got.consumed_out == 0;
                if got.status.is_err() || nothing && idle {
                    return Err(cut());
                }
                idle = nothing;
                packed = &packed[got.consumed_in..];
                rest = &mut rest[got.consumed_out..];
            }
            if self.bits == 16 {
                let values = row.as_chunks_mut::<2>().0;
                for at in 0..values.len() {
                    let mut value = if self.big_endian {
                        u16::from_be_bytes(values[at])
                    } else {
                        u16::from_le_bytes(values[at])
                    };
                    if self.differences && at >= self.samples {
                        value = value.wrapping_add(u16::from_ne_bytes(values[at - self.samples]));
                    }
                    values[at] = value.to_ne_bytes();
                }
            } else if self.differences {
                for at in self.samples..row.len() {
                    row[at] = row[at].wrapping_add(row[at - self.samples]);
                }
            }
            if self.taken == self.samples {
                out.extend_from_slice(&row[..stride]);
            } else {
                let size = self.bits / 8;
                for pixel in row.chunks_exact(self.samples * size).take(w) {
                    out.extend_from_slice(&pixel[..self.taken * size]);
                }
            }
        }
        if self.inverted {
            out.iter_mut().for_each(|byte| *byte = !*byte);
        }
        Ok(stride)
    }
}

/// Refuses the JPEG of a strip or tile, `len` bytes at `at`, that is not of the size of the `chunk`
/// or has not its `components`: its rows would be taken for others, and what the decoder makes room
/// for is the size that the JPEG says.
fn fits(file: &mut File, at: u64, len: u64, chunk: (u32, u32), components: u64) -> Result<()> {
    let mut head = |most: u64| -> Result<_> {
        let mut data = Vec::new();
        file.seek(SeekFrom::Start(at))?;
        file.by_ref().take(most).read_to_end(&mut data)?;
        jpeg_in::tolerant_headers(&data)
    };
    let jpeg = match head(len.min(JPEG_HEAD)) {
        Err(_) if len > JPEG_HEAD => head(len)?,
        jpeg => jpeg?,
    };
    if jpeg.width.max(jpeg.height) > MAX_JPEG {
        return Err(unsupported("a JPEG larger than the decoder takes"));
    }
    // The last strip may be whole, and rows come in blocks of 16.
    if jpeg.width != chunk.0
        || jpeg.height > chunk.1.next_multiple_of(16)
        || u64::from(jpeg.components) != components
    {
        return Err(unsupported("a JPEG that is not of the size of its part"));
    }
    Ok(())
}

/// Makes right a row whose differences were added up over `lag` samples when only `taken` of each
/// pixel were left.
fn add_up_again<S: Copy>(
    row: &mut [S],
    lag: usize,
    taken: usize,
    less: fn(S, S) -> S,
    plus: fn(S, S) -> S,
) {
    for at in (lag..row.len()).rev() {
        row[at] = less(row[at], row[at - lag]);
    }
    for at in taken..row.len() {
        row[at] = plus(row[at], row[at - taken]);
    }
}

fn no_memory() -> CoreError {
    CoreError::Io("not enough memory".into())
}

fn zeroed<T: Copy + Default>(count: usize) -> Result<Vec<T>> {
    let mut out = Vec::new();
    out.try_reserve_exact(count).map_err(|_| no_memory())?;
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
        let found = match value {
            Value::List(values) => values.iter().map(real).collect(),
            value => vec![real(&value)],
        };
        Ok(found.len() == wanted.len()
            && found
                .iter()
                .zip(wanted)
                .all(|(a, b)| a.is_some_and(|a| (a - b).abs() < 0.002)))
    };
    Ok(is(529, &[0.299, 0.587, 0.114])? && is(532, &[0.0, 255.0, 128.0, 255.0, 128.0, 255.0])?)
}

/// The number of a value, which `tiff` gives only of a `DOUBLE`; libtiff writes `RATIONAL`.
fn real(value: &Value) -> Option<f64> {
    match *value {
        Value::Rational(n, d) if d != 0 => Some(f64::from(n) / f64::from(d)),
        Value::Float(v) => Some(v.into()),
        Value::Double(v) => Some(v),
        _ => None,
    }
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
        lzw: &mut Option<Lzw>,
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
                    let (w, h) = (across.min(width - left), down.min(height - top));
                    // Also for LZW: it refuses what does not hold a sample for each pixel.
                    let layout = decoder.image_chunk_buffer_layout(index).map_err(failure)?;
                    let stride = if let Some(lzw) = lzw {
                        lzw.rows(index as usize, (w, h), &mut bytes)?
                    } else {
                        let more = layout.complete_len.saturating_sub(bytes.len());
                        bytes.try_reserve_exact(more).map_err(|_| no_memory())?;
                        bytes.resize(layout.complete_len, 0);
                        decoder
                            .read_chunk_bytes(index, &mut bytes)
                            .map_err(failure)?;
                        // The last tiles of a plane may come with the rows past the edge.
                        layout.row_stride.map_or(bytes.len(), |n| n.get())
                    };
                    index += 1;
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
