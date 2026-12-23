//! KTX2 textures: Basis Universal files (ETC1S with BasisLZ, UASTC, with or without zstd) transcoded
//! to RGBA8, and plain uncompressed RGB8 or RGBA8. Only the base mip level is read, so the renderers
//! keep one path; cube maps and arrays are refused. `KTXorientation` is respected: the result has
//! its rows top to bottom and its columns left to right like every other texture.

use basisu::{DecodeFlags, TargetFormat, Transcoder};

use super::{DecodedTexture, bad_texture, check_size, spread_to_rgba};
use crate::model3d::error::ModelError;

const MAGIC: &[u8] = b"\xABKTX 20\xBB\r\n\x1A\n";
/// The fixed header, up to and including the byte-range of the supercompression global data.
const HEADER_LEN: usize = 80;
const LEVEL_INDEX_ENTRY: usize = 24;
/// More levels than a texture of 8192 pixels has (a file may state 0: the reader makes them).
const MAX_LEVELS: u32 = 14;
/// Room a block-compressed level may take beyond its blocks (headers of the zstd frame, padding).
const LEVEL_MARGIN: u64 = 1024;
/// The codebooks of a BasisLZ file are a few hundred kilobytes; this is far above any real one.
const MAX_GLOBAL_DATA: u64 = 16 << 20;

const VK_UNDEFINED: u32 = 0;
const VK_R8G8B8_UNORM: u32 = 23;
const VK_R8G8B8_SRGB: u32 = 29;
const VK_R8G8B8A8_UNORM: u32 = 37;
const VK_R8G8B8A8_SRGB: u32 = 43;

pub(super) fn is_ktx2(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

struct Header {
    vk_format: u32,
    width: u32,
    height: u32,
    depth: u32,
    layers: u32,
    faces: u32,
    levels: u32,
    supercompression: u32,
    /// Key/value data: offset and length.
    kvd: (usize, usize),
}

fn header(bytes: &[u8]) -> Option<Header> {
    let head = bytes.get(..HEADER_LEN).filter(|_| is_ktx2(bytes))?;
    let u32_at =
        |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    Some(Header {
        vk_format: u32_at(12),
        width: u32_at(20),
        height: u32_at(24),
        depth: u32_at(28),
        layers: u32_at(32),
        faces: u32_at(36),
        levels: u32_at(40),
        supercompression: u32_at(44),
        kvd: (u32_at(56) as usize, u32_at(60) as usize),
    })
}

/// The size the header states, without decoding.
pub(super) fn dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    header(bytes).map(|h| (h.width, h.height))
}

/// Which way the image runs in the file, from the `KTXorientation` key (`rd`: right and down,
/// the layout of every other texture, is the default).
fn orientation(bytes: &[u8], (offset, len): (usize, usize)) -> (bool, bool) {
    let Some(mut rest) = offset
        .checked_add(len)
        .and_then(|end| bytes.get(offset..end))
    else {
        return (false, false);
    };
    while rest.len() >= 4 {
        let size = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
        let Some(entry) = rest.get(4..).and_then(|r| r.get(..size)) else {
            break;
        };
        if let Some(nul) = entry.iter().position(|&b| b == 0)
            && &entry[..nul] == b"KTXorientation"
        {
            let value = &entry[nul + 1..];
            return (value.first() == Some(&b'l'), value.get(1) == Some(&b'u'));
        }
        // Each entry is padded to a multiple of 4 bytes.
        let Some(next) = (4 + size).checked_next_multiple_of(4) else {
            break;
        };
        rest = rest.get(next..).unwrap_or(&[]);
    }
    (false, false)
}

/// What the decoder takes besides the pixels: the base level once its zstd frame is unpacked. The
/// file's own sizes are checked first, so this is bounded by what the pixels can need; 0 when the
/// header cannot be trusted (the decoder then reports the error).
pub(super) fn extra_bytes(bytes: &[u8]) -> usize {
    header(bytes)
        .and_then(|h| check_layout(bytes, &h).ok())
        .unwrap_or(0)
}

/// The most a level of `width` x `height` texels can hold when it is made of 4 x 4 blocks of 16
/// bytes (UASTC; an ETC1S level is smaller).
fn block_bytes(width: u32, height: u32) -> u64 {
    u64::from(width.div_ceil(4)) * u64::from(height.div_ceil(4)) * 16
}

/// Checks every size the header and the level index state against the file and against what the
/// pixels can need, before any decoder allocates for them. Returns the uncompressed size of the
/// base level.
fn check_layout(bytes: &[u8], h: &Header) -> Result<usize, ModelError> {
    let size = bytes.len() as u64;
    let range_ok = |offset: u64, len: u64| offset.checked_add(len).is_some_and(|end| end <= size);
    let u64_at = |at: usize| {
        bytes
            .get(at..at + 8)
            .map_or(0, |b| u64::from_le_bytes(b.try_into().expect("8 bytes")))
    };
    let u32_at =
        |at: usize| u64::from(u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4")));
    if !range_ok(u32_at(48), u32_at(52)) || !range_ok(h.kvd.0 as u64, h.kvd.1 as u64) {
        return Err(bad_texture(
            "the KTX2 data descriptor reaches past the end of the file",
        ));
    }
    let (global_at, global_len) = (u64_at(64), u64_at(72));
    if !range_ok(global_at, global_len) || global_len > MAX_GLOBAL_DATA {
        return Err(bad_texture(
            "the KTX2 global data is too large or reaches past the end",
        ));
    }
    let levels = h.levels.max(1);
    if levels > MAX_LEVELS {
        return Err(bad_texture("the KTX2 file states too many levels"));
    }
    let index = HEADER_LEN + levels as usize * LEVEL_INDEX_ENTRY;
    if bytes.len() < index {
        return Err(bad_texture("the KTX2 level index is truncated"));
    }
    let mut base = 0;
    for level in 0..levels {
        let at = HEADER_LEN + level as usize * LEVEL_INDEX_ENTRY;
        let (offset, packed, unpacked) = (u64_at(at), u64_at(at + 8), u64_at(at + 16));
        if !range_ok(offset, packed) {
            return Err(bad_texture("a KTX2 level reaches past the end of the file"));
        }
        let (w, h2) = ((h.width >> level).max(1), (h.height >> level).max(1));
        let fits = if h.vk_format == VK_UNDEFINED {
            // Blocks: UASTC has 16 bytes for every 4 x 4 texels, ETC1S less.
            block_bytes(w, h2) + LEVEL_MARGIN
        } else {
            u64::from(w) * u64::from(h2) * 4
        };
        if unpacked > fits {
            return Err(bad_texture(
                "a KTX2 level states more data than its texels can need",
            ));
        }
        if level == 0 {
            base = unpacked;
        }
    }
    Ok(base as usize)
}

pub(super) fn decode(bytes: &[u8]) -> Result<DecodedTexture, ModelError> {
    let h = header(bytes).ok_or_else(|| bad_texture("the KTX2 header is truncated"))?;
    let pixels = check_size(h.width, h.height)?;
    if h.depth > 1 || h.layers > 1 || h.faces != 1 {
        return Err(ModelError::Unsupported("KTX2 cube maps and arrays".into()));
    }
    check_layout(bytes, &h)?;
    let mut rgba = vec![0u8; pixels * 4];
    if h.vk_format == VK_UNDEFINED {
        transcode(bytes, &h, &mut rgba)?;
    } else {
        plain(bytes, &h, pixels, &mut rgba)?;
    }
    let (flip_x, flip_y) = orientation(bytes, h.kvd);
    flip(&mut rgba, h.width as usize, flip_x, flip_y);
    Ok(DecodedTexture {
        width: h.width,
        height: h.height,
        rgba,
    })
}

/// A Basis Universal file: base level, transcoded to RGBA8 straight into `rgba`.
fn transcode(bytes: &[u8], h: &Header, rgba: &mut [u8]) -> Result<(), ModelError> {
    let basis = Transcoder::new(bytes).map_err(basis_error)?;
    if basis.base_dimensions() != (h.width, h.height)
        || !basis.supports(TargetFormat::Rgba32)
        || basis.output_size(0, TargetFormat::Rgba32).ok() != Some(rgba.len())
    {
        return Err(ModelError::Unsupported("this KTX2 texture encoding".into()));
    }
    basis
        .transcode_into(0, TargetFormat::Rgba32, DecodeFlags::NONE, rgba)
        .map_err(basis_error)
}

fn basis_error(e: basisu::Error) -> ModelError {
    bad_texture(format!("{e:?}"))
}

/// Uncompressed RGB8 or RGBA8 (linear or sRGB: the role of the texture decides what it is).
fn plain(bytes: &[u8], h: &Header, pixels: usize, rgba: &mut [u8]) -> Result<(), ModelError> {
    let channels = match h.vk_format {
        VK_R8G8B8_UNORM | VK_R8G8B8_SRGB => 3,
        VK_R8G8B8A8_UNORM | VK_R8G8B8A8_SRGB => 4,
        _ => return Err(ModelError::Unsupported("this KTX2 pixel format".into())),
    };
    if h.supercompression != 0 {
        return Err(ModelError::Unsupported(
            "compressed levels of a plain KTX2 texture".into(),
        ));
    }
    // The first entry of the level index is the base level.
    let entry = bytes
        .get(HEADER_LEN..HEADER_LEN + LEVEL_INDEX_ENTRY)
        .ok_or_else(|| bad_texture("the KTX2 level index is truncated"))?;
    let u64_at =
        |at: usize| u64::from_le_bytes(entry[at..at + 8].try_into().expect("8 bytes")) as usize;
    let (offset, len) = (u64_at(0), u64_at(8));
    let level = offset
        .checked_add(len)
        .and_then(|end| bytes.get(offset..end))
        .ok_or_else(|| bad_texture("the KTX2 base level reaches past the end of the file"))?;
    if len < pixels * channels {
        return Err(bad_texture("the KTX2 base level is shorter than its size"));
    }
    rgba[..pixels * channels].copy_from_slice(&level[..pixels * channels]);
    spread_to_rgba(rgba, pixels, channels);
    Ok(())
}

/// Mirrors the rows (`flip_y`) and the columns (`flip_x`) in place.
fn flip(rgba: &mut [u8], width: usize, flip_x: bool, flip_y: bool) {
    let row = width * 4;
    if flip_x {
        for line in rgba.chunks_exact_mut(row) {
            for x in 0..width / 2 {
                for c in 0..4 {
                    line.swap(x * 4 + c, (width - 1 - x) * 4 + c);
                }
            }
        }
    }
    if flip_y {
        let rows = rgba.len() / row;
        for y in 0..rows / 2 {
            let (top, bottom) = rgba.split_at_mut((rows - 1 - y) * row);
            top[y * row..(y + 1) * row].swap_with_slice(&mut bottom[..row]);
        }
    }
}

#[cfg(test)]
mod tests;
