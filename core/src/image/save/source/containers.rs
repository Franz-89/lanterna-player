//! The ICC profile of the containers libmpv decodes without showing it: WebP, AVIF and HEIC, TIFF.
//! Every read is bounded by the budget of the file; a profile that cannot be found is none.

use std::fs::File;
use std::path::Path;

use crate::image::format::ImageFormat;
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
}

impl Reader {
    fn read(&mut self, at: u64, n: u64) -> Option<Vec<u8>> {
        self.budget.read_at(&mut self.file, at, n)
    }
}

/// The profile of the picture in `path`, when its container carries one.
pub(super) fn icc_profile(path: &Path, format: ImageFormat) -> Option<Vec<u8>> {
    let file = File::open(path).ok()?;
    let mut reader = Reader {
        budget: Budget::new(file.metadata().ok()?.len()),
        file,
    };
    match format {
        ImageFormat::Webp => webp(&mut reader),
        ImageFormat::Avif | ImageFormat::Heif => {
            let len = reader.budget.len();
            boxes(&mut reader, 0, len, 0)
        }
        ImageFormat::Tiff => tiff(&mut reader),
        _ => None,
    }
}

fn webp(r: &mut Reader) -> Option<Vec<u8>> {
    let head = r.read(0, 12)?;
    if &head[..4] != b"RIFF" || &head[8..12] != b"WEBP" {
        return None;
    }
    let mut at = 12u64;
    for _ in 0..MAX_ITEMS {
        let header = r.read(at, 8)?;
        let size = u64::from(u32::from_le_bytes(header[4..8].try_into().ok()?));
        if &header[..4] == b"ICCP" {
            return (size <= MAX_PROFILE)
                .then(|| r.read(at + 8, size))
                .flatten();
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
fn boxes(r: &mut Reader, start: u64, end: u64, depth: usize) -> Option<Vec<u8>> {
    let mut at = start;
    for _ in 0..MAX_ITEMS {
        if at + 8 > end {
            return None;
        }
        let head = r.read(at, 8)?;
        let mut size = u64::from(u32::from_be_bytes(head[..4].try_into().ok()?));
        let mut header = 8;
        if size == 1 {
            size = u64::from_be_bytes(r.read(at + 8, 8)?.try_into().ok()?);
            header = 16;
        } else if size == 0 {
            size = end - at;
        }
        let box_end = at
            .checked_add(size)
            .filter(|e| size >= header && *e <= end)?;
        let body = at + header;
        match &head[4..8] {
            // A full box: version and flags come first.
            b"meta" if depth < MAX_DEPTH => {
                if let Some(found) = boxes(r, body + 4, box_end, depth + 1) {
                    return Some(found);
                }
            }
            b"iprp" | b"ipco" if depth < MAX_DEPTH => {
                if let Some(found) = boxes(r, body, box_end, depth + 1) {
                    return Some(found);
                }
            }
            b"colr" => {
                let kind = r.read(body, 4)?;
                if matches!(&kind[..], b"prof" | b"rICC") {
                    let len = box_end.checked_sub(body + 4)?;
                    return (len <= MAX_PROFILE)
                        .then(|| r.read(body + 4, len))
                        .flatten();
                }
            }
            _ => {}
        }
        at = box_end;
    }
    None
}

fn tiff(r: &mut Reader) -> Option<Vec<u8>> {
    let head = r.read(0, 8)?;
    let big = match &head[..2] {
        b"MM" => true,
        b"II" => false,
        _ => return None,
    };
    let u16_of = |b: &[u8]| {
        let b: [u8; 2] = b.try_into().ok()?;
        Some(if big {
            u16::from_be_bytes(b)
        } else {
            u16::from_le_bytes(b)
        })
    };
    let u32_of = |b: &[u8]| {
        let b: [u8; 4] = b.try_into().ok()?;
        Some(if big {
            u32::from_be_bytes(b)
        } else {
            u32::from_le_bytes(b)
        })
    };
    if u16_of(&head[2..4])? != 42 {
        return None;
    }
    let ifd = u64::from(u32_of(&head[4..8])?);
    let count = u64::from(u16_of(&r.read(ifd, 2)?)?).min(MAX_ITEMS as u64);
    let entries = r.read(ifd + 2, count * 12)?;
    for entry in entries.as_chunks::<12>().0 {
        if u16_of(&entry[..2])? != TAG_ICC {
            continue;
        }
        let len = u64::from(u32_of(&entry[4..8])?);
        let at = u64::from(u32_of(&entry[8..12])?);
        return (len > 4 && len <= MAX_PROFILE)
            .then(|| r.read(at, len))
            .flatten();
    }
    None
}
