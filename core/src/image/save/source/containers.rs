//! The ICC profile of the containers libmpv decodes without showing it: WebP, AVIF and HEIC, TIFF.
//! Every read is bounded by the budget of the file; a profile that cannot be found is none.

use std::fs::File;
use std::path::Path;

use crate::common::binary::bmff::children;
use crate::common::binary::bytes::{Endian, le32};
use crate::image::format::ImageFormat;
use crate::image::heif::{ALPHA_NAMES, APPLE_GAIN_MAP};
use crate::image::meta::Budget;

/// Boxes deeper than this are not entered.
const MAX_DEPTH: usize = 5;
/// Chunks, boxes or entries looked at in one file.
const MAX_ITEMS: usize = 256;
const TAG_ICC: u16 = 0x8773;
/// The largest profile taken.
const MAX_PROFILE: u64 = 8 * 1024 * 1024;

struct Reader {
    file: File,
    budget: Budget,
    /// There is a profile, and it is not taken.
    left_out: bool,
}

impl Reader {
    fn read(&mut self, at: u64, n: u64) -> Option<Vec<u8>> {
        self.budget.read_at(&mut self.file, at, n)
    }

    fn profile(&mut self, at: u64, len: u64) -> Option<Vec<u8>> {
        let profile = (len <= MAX_PROFILE).then(|| self.read(at, len)).flatten();
        self.left_out = profile.is_none();
        profile
    }
}

/// The profile of the picture in `path`, when its container carries one, and whether it carries one
/// that is not taken: too large, or not all in the file.
pub(super) fn icc_profile(path: &Path, format: ImageFormat) -> (Option<Vec<u8>>, bool) {
    let Ok((file, len)) = File::open(path).and_then(|f| f.metadata().map(|m| (f, m.len()))) else {
        return (None, false);
    };
    let mut reader = Reader {
        budget: Budget::new(len),
        file,
        left_out: false,
    };
    let profile = match format {
        ImageFormat::Webp => webp(&mut reader),
        ImageFormat::Avif | ImageFormat::Heif => {
            let len = reader.budget.len();
            boxes(&mut reader, 0, len, 0, &mut 0)
        }
        ImageFormat::Tiff => tiff(&mut reader),
        _ => None,
    };
    (profile, reader.left_out)
}

/// Whether the HEIF or AVIF file at `path` has an auxiliary picture that is not an alpha plane
/// (an HDR gain map, a depth or matte picture): an `auxC` property among its item properties.
/// `gain_map`: the gain map of the file is known and told of by itself, so it does not count.
pub(in crate::image::save) fn has_auxiliary_picture(
    path: &Path,
    format: ImageFormat,
    gain_map: bool,
) -> bool {
    if !matches!(format, ImageFormat::Avif | ImageFormat::Heif) {
        return false;
    }
    let Ok(file) = File::open(path) else {
        return false;
    };
    let Ok(len) = file.metadata().map(|m| m.len()) else {
        return false;
    };
    let mut reader = Reader {
        budget: Budget::new(len),
        file,
        left_out: false,
    };
    // An alpha plane is not a picture of its own that is lost.
    let mut known = ALPHA_NAMES.to_vec();
    if gain_map {
        known.push(APPLE_GAIN_MAP);
    }
    auxiliary(&mut reader, &known, 0, len, 0, &mut 0)
}

fn auxiliary(
    r: &mut Reader,
    known: &[&[u8]],
    start: u64,
    end: u64,
    depth: usize,
    steps: &mut usize,
) -> bool {
    let len = r.budget.len();
    for b in children(&mut r.file, start, end, len, steps, MAX_ITEMS) {
        let (body, box_end) = (b.content(), b.end());
        match &b.kind {
            b"meta" if depth < MAX_DEPTH => {
                if auxiliary(r, known, body + 4, box_end, depth + 1, steps) {
                    return true;
                }
            }
            b"iprp" | b"ipco" if depth < MAX_DEPTH => {
                if auxiliary(r, known, body, box_end, depth + 1, steps) {
                    return true;
                }
            }
            // A full box: version and flags, then the NUL-ended name of the kind of picture.
            b"auxC" => {
                let size = box_end.saturating_sub(body + 4).min(256);
                let name = r.read(body + 4, size).unwrap_or_default();
                let name = name.split(|b| *b == 0).next().unwrap_or_default();
                if !known.contains(&name) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

fn webp(r: &mut Reader) -> Option<Vec<u8>> {
    let head = r.read(0, 12)?;
    if &head[..4] != b"RIFF" || &head[8..12] != b"WEBP" {
        return None;
    }
    let mut at = 12u64;
    for _ in 0..MAX_ITEMS {
        let header = r.read(at, 8)?;
        let size = u64::from(le32(&header, 4)?);
        if &header[..4] == b"ICCP" {
            return r.profile(at + 8, size);
        }
        // The picture data ends the places a profile can be.
        if matches!(&header[..4], b"VP8 " | b"VP8L" | b"ALPH") {
            return None;
        }
        at = at.checked_add(8 + size + (size & 1))?;
    }
    None
}

/// The first `colr` box with a profile among the boxes `start..end`, in `meta`, `iprp` and `ipco`.
fn boxes(r: &mut Reader, start: u64, end: u64, depth: usize, steps: &mut usize) -> Option<Vec<u8>> {
    let len = r.budget.len();
    for b in children(&mut r.file, start, end, len, steps, MAX_ITEMS) {
        let (body, box_end) = (b.content(), b.end());
        match &b.kind {
            // A full box: version and flags come first.
            b"meta" if depth < MAX_DEPTH => {
                if let Some(found) = boxes(r, body + 4, box_end, depth + 1, steps) {
                    return Some(found);
                }
            }
            b"iprp" | b"ipco" if depth < MAX_DEPTH => {
                if let Some(found) = boxes(r, body, box_end, depth + 1, steps) {
                    return Some(found);
                }
            }
            b"colr" => {
                let kind = r.read(body, 4)?;
                if matches!(&kind[..], b"prof" | b"rICC") {
                    let len = box_end.checked_sub(body + 4)?;
                    return r.profile(body + 4, len);
                }
            }
            _ => {}
        }
    }
    None
}

/// The version of a TIFF (43 for a BigTIFF, whose directory is not read), its byte order and the
/// entries of its first directory.
fn tiff_directory(r: &mut Reader) -> Option<(u16, Endian, Vec<u8>)> {
    let head = r.read(0, 8)?;
    let order = Endian::of_tiff(&head)?;
    let version = order.u16(&head, 2)?;
    if version != 42 {
        return Some((version, order, Vec::new()));
    }
    let ifd = u64::from(order.u32(&head, 4)?);
    let count = u64::from(order.u16(&r.read(ifd, 2)?, 0)?).min(MAX_ITEMS as u64);
    Some((version, order, r.read(ifd + 2, count * 12)?))
}

fn tiff(r: &mut Reader) -> Option<Vec<u8>> {
    let (_, order, entries) = tiff_directory(r)?;
    for entry in entries.as_chunks::<12>().0 {
        if order.u16(entry, 0)? != TAG_ICC {
            continue;
        }
        let len = u64::from(order.u32(entry, 4)?);
        let at = u64::from(order.u32(entry, 8)?);
        return if len > 4 { r.profile(at, len) } else { None };
    }
    None
}

/// The version of the TIFF at `path` and the first number of each of the tags `wanted`, or where
/// its numbers are when they do not fit the entry.
pub(super) fn tiff_numbers<const N: usize>(
    path: &Path,
    wanted: [u16; N],
) -> Option<(u16, [Option<u32>; N])> {
    let file = File::open(path).ok()?;
    let mut reader = Reader {
        budget: Budget::new(file.metadata().ok()?.len()),
        file,
        left_out: false,
    };
    let (version, order, entries) = tiff_directory(&mut reader)?;
    let number = |tag: u16| {
        let entries = entries.as_chunks::<12>().0.iter();
        let entry = entries
            .into_iter()
            .find(|e| order.u16(*e, 0) == Some(tag))?;
        // Two SHORTs fit.
        if order.u16(entry, 2)? == 3 && order.u32(entry, 4)? <= 2 {
            order.u16(entry, 8).map(u32::from)
        } else {
            order.u32(entry, 8)
        }
    };
    Some((version, wanted.map(number)))
}
