//! Whether a file whose decoder gives what there is as the whole picture has all of it.

use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::Path;

use flate2::Compression;
use flate2::bufread::ZlibEncoder;

use crate::image::convert::ico;
use crate::image::edit::{PixelBuf, Samples};
use crate::image::format::ImageFormat;

/// What a file that holds a picture of one colour may take when compressed: its profile and other
/// metadata, and [`PIXELS_A_BYTE`] of the picture for each byte.
const FLAT_FILE: u64 = 256 * 1024;
const PIXELS_A_BYTE: u64 = 16;

/// Whether `pixels`, decoded from the file at `path`, are of one colour while the file holds far more
/// than such a picture takes. FFmpeg gives a black frame, and no error, for some of what it skips.
pub(super) fn is_missing(path: &Path, pixels: &PixelBuf) -> bool {
    fn flat<T: PartialEq>(samples: &[T], channels: usize) -> bool {
        // Each pixel is the one after it.
        samples
            .get(channels..)
            .is_some_and(|next| *next == samples[..next.len()])
    }
    let one_colour = match pixels.samples() {
        Samples::Eight(v) => flat(v, pixels.channels()),
        Samples::Sixteen(v) => flat(v, pixels.channels()),
    };
    if !one_colour {
        return false;
    }
    let count = u64::from(pixels.width()) * u64::from(pixels.height());
    let most = FLAT_FILE + count / PIXELS_A_BYTE;
    let Ok(file) = File::open(path) else {
        return false;
    };
    let packed = ZlibEncoder::new(BufReader::new(file), Compression::fast());
    let packed = std::io::copy(&mut packed.take(most + 1), &mut std::io::sink());
    packed.is_ok_and(|bytes| bytes > most)
}

/// Whether the GIF, PSD or icon at `path` holds all of its first picture. A file that cannot be
/// followed is left to its decoder.
pub(super) fn is_whole(path: &Path, format: ImageFormat) -> bool {
    let follow = || {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        let mut r = BufReader::new(file);
        let end = match format {
            ImageFormat::Gif => gif_end(&mut r)?,
            ImageFormat::Psd => psd_end(&mut r)?,
            _ => ico_end(&mut r, len)?,
        };
        Ok::<_, std::io::Error>(end.is_none_or(|end| end <= len))
    };
    whole_of(follow())
}

/// Only a file that ends too soon, or has what it cannot have, is cut short: one that cannot be
/// read is left to its decoder, which says why.
pub(super) fn whole_of(followed: std::io::Result<bool>) -> bool {
    use std::io::ErrorKind::{InvalidData, InvalidInput, UnexpectedEof};
    // `InvalidInput` is a seek to before the start.
    followed.unwrap_or_else(|e| !matches!(e.kind(), UnexpectedEof | InvalidData | InvalidInput))
}

fn bytes<const N: usize>(r: &mut impl Read) -> std::io::Result<[u8; N]> {
    let mut out = [0; N];
    r.read_exact(&mut out)?;
    Ok(out)
}

fn skip(r: &mut BufReader<File>, by: u64) -> std::io::Result<()> {
    r.seek_relative(i64::try_from(by).unwrap_or(i64::MAX))
}

/// Where the first frame ends. A file that stops before fails to be read here.
fn gif_end(r: &mut BufReader<File>) -> std::io::Result<Option<u64>> {
    let table = |flags: u8| {
        if flags & 0x80 != 0 {
            3 << ((flags & 7) + 1)
        } else {
            0
        }
    };
    let head = bytes::<13>(r)?;
    skip(r, table(head[10]))?;
    loop {
        match bytes::<1>(r)?[0] {
            // An extension: its label, then its blocks.
            0x21 => {
                bytes::<1>(r)?;
                blocks(r)?;
            }
            0x2C => {
                let image = bytes::<9>(r)?;
                // The local colours and the size of the first code.
                skip(r, table(image[8]) + 1)?;
                blocks(r)?;
                return Ok(Some(r.stream_position()?));
            }
            // The end without a picture, or nothing a GIF has.
            _ => return Err(std::io::ErrorKind::InvalidData.into()),
        }
    }
}

/// Past a run of blocks, each with its length before it, up to the empty one.
fn blocks(r: &mut BufReader<File>) -> std::io::Result<()> {
    loop {
        let [len] = bytes::<1>(r)?;
        if len == 0 {
            return Ok(());
        }
        skip(r, len.into())?;
    }
}

/// Where the composite picture ends; `None` when it is compressed in a way not followed here.
fn psd_end(r: &mut BufReader<File>) -> std::io::Result<Option<u64>> {
    let head = bytes::<26>(r)?;
    let wide = head[5] == 2;
    let channels = u64::from(u16::from_be_bytes([head[12], head[13]]));
    let number =
        |at: usize| u32::from_be_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    let (height, width) = (u64::from(number(14)), u64::from(number(18)));
    let depth = u64::from(u16::from_be_bytes([head[22], head[23]]));
    // The colour data, the resources and the layers, each with its length.
    for part in 0..3 {
        let length = if wide && part == 2 {
            u64::from_be_bytes(bytes::<8>(r)?)
        } else {
            u32::from_be_bytes(bytes::<4>(r)?).into()
        };
        skip(r, length)?;
    }
    let compression = u16::from_be_bytes(bytes::<2>(r)?);
    let rows = height.saturating_mul(channels);
    let size = match compression {
        0 => rows.saturating_mul(width.saturating_mul(depth).div_ceil(8)),
        // The length of every packed row comes first.
        1 => {
            let mut sum = 0u64;
            for _ in 0..rows {
                sum += if wide {
                    u32::from_be_bytes(bytes::<4>(r)?).into()
                } else {
                    u64::from(u16::from_be_bytes(bytes::<2>(r)?))
                };
            }
            sum
        }
        _ => return Ok(None),
    };
    Ok(Some(r.stream_position()?.saturating_add(size)))
}

/// Where the last of the pictures of an icon ends. A directory may say more than there is: a
/// picture that is all there counts for what it takes.
fn ico_end(r: &mut BufReader<File>, len: u64) -> std::io::Result<Option<u64>> {
    let head = bytes::<6>(r)?;
    let mut entries = Vec::new();
    for _ in 0..u16::from_le_bytes([head[4], head[5]]) {
        let entry = bytes::<16>(r)?;
        let number = |at: usize| {
            u64::from(u32::from_le_bytes([
                entry[at],
                entry[at + 1],
                entry[at + 2],
                entry[at + 3],
            ]))
        };
        entries.push((number(12), number(8)));
    }
    let mut end = 0;
    for (at, size) in entries {
        end = end.max(if at + size <= len {
            at + size
        } else {
            ico::picture_end(r, at)?.unwrap_or(at + size)
        });
    }
    Ok(Some(end))
}
