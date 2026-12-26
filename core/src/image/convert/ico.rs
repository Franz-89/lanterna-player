//! ICO and CUR to PNG converter. The icon is the best entry of the directory: the largest, and of
//! those the one with the most bits per pixel. The decoder of the `image` crate takes bit depth
//! first, so the entry is picked here and the decoder is given a directory of that one entry.

use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;

use image::codecs::ico::IcoDecoder;
use image::{DynamicImage, ImageDecoder, Limits};

use crate::error::{CoreError, Result};

use super::cur::rewrite_cur_as_ico;
use super::png_out::{ColorProfile, PngSpec, PngWriter};
use super::{MAX_SOURCE_BYTES, check_dimensions, check_file_size};

const HEADER_BYTES: usize = 6;
const ENTRY_BYTES: usize = 16;
/// The directory cannot say more than 256, and a bitmap entry is never larger.
const MAX_SIDE_BITMAP: u32 = 256;
/// A PNG entry has its own size: 512 and 1024 pixels are found in real files.
const MAX_SIDE_PNG: u32 = 4096;
const MAX_ALLOC_BYTES: u64 = 64 * 1024 * 1024;
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// A candidate entry: its score (area, bits), its directory entry and its data.
type Candidate<'a> = ((u32, u16), &'a [u8], &'a [u8]);

pub(super) fn convert(source: &Path, is_cursor: bool, out: &Path) -> Result<()> {
    check_file_size(source, MAX_SOURCE_BYTES)?;
    let mut bytes = Vec::new();
    File::open(source)?
        .take(MAX_SOURCE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_SOURCE_BYTES {
        return Err(CoreError::Io("icon file exceeds size limit".into()));
    }
    if is_cursor {
        rewrite_cur_as_ico(&mut bytes)?;
    }
    let (entry, data) = best_entry(&bytes)?;
    let (width, height, pixels) = if data.starts_with(PNG_SIGNATURE) {
        decode_png(data)?
    } else {
        decode_bitmap(entry, data)?
    };

    let mut writer = PngWriter::create(
        out,
        PngSpec {
            width,
            height,
            color: png::ColorType::Rgba,
            depth: png::BitDepth::Eight,
            profile: ColorProfile::None,
            exif: None,
            animation: None,
        },
    )?;
    writer.write_frame(&pixels, None)?;
    writer.finish()
}

/// The directory entry and the data of the best entry of `bytes`: the largest, and then the one with
/// most bits per pixel (a cursor has none to compare: its directory holds the hotspot there).
/// Entries whose data lie outside the file are not candidates, unless only the length of the
/// directory is too long and the picture is all there; no candidate is an error.
#[allow(clippy::chunks_exact_to_as_chunks)]
fn best_entry(bytes: &[u8]) -> Result<(&[u8], &[u8])> {
    let bad = |why: &str| CoreError::Io(format!("invalid icon: {why}"));
    if bytes.len() < HEADER_BYTES || bytes[0..4] != [0, 0, 1, 0] {
        return Err(bad("header"));
    }
    let count = usize::from(u16::from_le_bytes([bytes[4], bytes[5]]));
    if count == 0 {
        return Err(bad("no entries"));
    }
    let dir_end = HEADER_BYTES + count * ENTRY_BYTES;
    if bytes.len() < dir_end {
        return Err(bad("truncated directory"));
    }
    let mut best: Option<Candidate> = None;
    for entry in bytes[HEADER_BYTES..dir_end].chunks_exact(ENTRY_BYTES) {
        let side = |b: u8| if b == 0 { 256 } else { u32::from(b) };
        let area = side(entry[0]) * side(entry[1]);
        let depth = u16::from_le_bytes([entry[6], entry[7]]);
        let size = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let at = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        let end = at.checked_add(size).filter(|end| *end <= bytes.len());
        let end = end.or_else(|| all_there(bytes, at).then_some(bytes.len()));
        let Some(data) = end
            .filter(|_| size > 0 && at >= dir_end)
            .and_then(|end| bytes.get(at..end))
        else {
            continue;
        };
        if best.is_none_or(|(score, ..)| (area, depth) >= score) {
            best = Some(((area, depth), entry, data));
        }
    }
    let (_, entry, data) = best.ok_or_else(|| bad("no entry lies inside the file"))?;
    Ok((entry, data))
}

/// Whether `bytes` holds all of the picture that starts at `at`.
fn all_there(bytes: &[u8], at: usize) -> bool {
    picture_end(&mut Cursor::new(bytes), at as u64)
        .is_ok_and(|end| end.is_some_and(|end| end <= bytes.len() as u64))
}

/// Where the picture of an icon that starts at `at` ends, from what it says itself: a PNG, or a
/// bitmap without its file header. `None` for one whose length cannot be told.
pub(in crate::image) fn picture_end(
    r: &mut (impl Read + Seek),
    at: u64,
) -> std::io::Result<Option<u64>> {
    r.seek(SeekFrom::Start(at))?;
    let head: [u8; 8] = take(r)?;
    if head == *b"\x89PNG\r\n\x1a\n" {
        loop {
            let chunk: [u8; 8] = take(r)?;
            let size = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            // The data and the checksum.
            r.seek(SeekFrom::Current(i64::from(size) + 4))?;
            if chunk[4..] == *b"IEND" {
                return Ok(Some(r.stream_position()?));
            }
        }
    }
    r.seek(SeekFrom::Start(at))?;
    let info: [u8; 40] = take(r)?;
    let number = |from: usize| {
        u32::from_le_bytes([info[from], info[from + 1], info[from + 2], info[from + 3]])
    };
    let bits = u64::from(u16::from_le_bytes([info[14], info[15]]));
    let (header, compression) = (u64::from(number(0)), number(16));
    // Only the two kinds without compression.
    if header < 40 || !matches!(compression, 0 | 3) {
        return Ok(None);
    }
    let width = u64::from(number(4));
    // The height counts the picture and its mask.
    let height = u64::from((number(8) as i32).unsigned_abs() / 2);
    let colours = match (bits, number(32)) {
        (1..=8, 0) => 1 << bits,
        (_, used) => u64::from(used),
    };
    let row = |bits: u64| width.saturating_mul(bits).div_ceil(32).saturating_mul(4);
    // A 32 bit picture has its own alpha and may go without the mask.
    let mask = if bits < 32 { row(1) } else { 0 };
    let masks = if compression == 3 { 12 } else { 0 };
    let rows = row(bits).saturating_add(mask).saturating_mul(height);
    Ok(Some(
        (at + header + masks + colours * 4).saturating_add(rows),
    ))
}

fn take<const N: usize>(r: &mut impl Read) -> std::io::Result<[u8; N]> {
    let mut out = [0; N];
    r.read_exact(&mut out)?;
    Ok(out)
}

/// An entry that holds a bitmap: decoded by the `image` crate from a directory of that entry alone.
fn decode_bitmap(entry: &[u8], data: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    let bad = |e: image::ImageError| CoreError::Io(e.to_string());
    let mut single = vec![0, 0, 1, 0, 1, 0];
    single.extend_from_slice(&entry[..12]);
    single.extend_from_slice(&((HEADER_BYTES + ENTRY_BYTES) as u32).to_le_bytes());
    single.extend_from_slice(data);
    let mut decoder = IcoDecoder::new(Cursor::new(&single)).map_err(bad)?;
    let (width, height) = decoder.dimensions();
    check_dimensions(width, height)?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE_BITMAP);
    limits.max_image_height = Some(MAX_SIDE_BITMAP);
    limits.max_alloc = Some(MAX_ALLOC_BYTES);
    decoder.set_limits(limits).map_err(bad)?;
    let rgba = DynamicImage::from_decoder(decoder).map_err(bad)?.to_rgba8();
    Ok((rgba.width(), rgba.height(), rgba.into_raw()))
}

/// An entry that holds a PNG, of any colour type (the `image` crate takes only RGBA ones there), as
/// 8-bit RGBA.
#[allow(clippy::chunks_exact_to_as_chunks)]
fn decode_png(data: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    let bad = |e: png::DecodingError| CoreError::Io(e.to_string());
    let mut decoder = png::Decoder::new_with_limits(
        Cursor::new(data),
        png::Limits {
            bytes: MAX_ALLOC_BYTES as usize,
        },
    );
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(bad)?;
    let (width, height) = reader.info().size();
    check_dimensions(width, height)?;
    if width > MAX_SIDE_PNG || height > MAX_SIDE_PNG {
        return Err(CoreError::Io("icon dimensions exceed limit".into()));
    }
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| CoreError::Io("icon is too big".into()))?;
    let mut raw = vec![0; size];
    let frame = reader.next_frame(&mut raw).map_err(bad)?;
    raw.truncate(frame.buffer_size());
    let rgba = match frame.color_type {
        png::ColorType::Rgba => raw,
        png::ColorType::Rgb => raw
            .chunks_exact(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => raw
            .chunks_exact(2)
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Grayscale => raw.iter().flat_map(|g| [*g, *g, *g, 255]).collect(),
        png::ColorType::Indexed => {
            return Err(CoreError::Io("the palette was not expanded".into()));
        }
    };
    Ok((width, height, rgba))
}

#[cfg(test)]
mod tests;
