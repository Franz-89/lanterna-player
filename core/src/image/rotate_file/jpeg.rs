//! The turn of a JPEG: the EXIF Orientation tag is overwritten, or added in bytes inserted into a
//! copy of the file.
//!
//! Everything after the inserted bytes moves unchanged, which keeps what counts from the header
//! offset or the end of the file: the offsets of the index of pictures (MPF, relative to its own
//! header), the lengths of Google's container and the trailer of Samsung (from the end of the file),
//! the offsets of the EXIF block (from its TIFF header). An MPF index that lies before the change
//! would keep its header while the pictures after it move, so such a file is refused. After the
//! change the index only needs the size it gives for the first picture to grow, when that size is
//! the real one (an index that says anything else is left as it is).

use std::fs::File;
use std::io::{BufReader, Cursor};
use std::ops::Range;
use std::path::Path;

use super::ifd::Ifd0;
use super::{Patch, Plan, Rewrite, SaveError, read_whole};
use crate::image::orientation::{exif_tiff, jpeg_orientation};

/// The length field of a segment counts itself and holds 16 bits.
pub(super) const MAX_SEGMENT_LENGTH: usize = 65_535;
pub(super) const EXIF_HEADER: &[u8] = b"Exif\0\0";
const MPF_NAME: &[u8] = b"MPF\0";
const MPF_TAG_ENTRIES: u16 = 0xB002;

pub(super) fn orientation(file: &mut BufReader<File>) -> u8 {
    jpeg_orientation(file)
}

pub(super) fn plan(real: &Path, len: u64, new: u8) -> Result<Plan, SaveError> {
    let data = read_whole(real, len)?;
    let parsed = parse(&data)?;
    Ok(match change(&data, &parsed, new)? {
        Change::Nothing => Plan::Nothing,
        Change::InPlace(patch) => Plan::InPlace(vec![patch]),
        Change::Rewrite {
            prefix,
            tail_from,
            changed,
        } => {
            let added = prefix.len() - tail_from;
            let patches = mpf_patches(&data, &parsed, tail_from, added)?;
            let end = parsed.primary_end + added;
            Plan::Rewrite(Rewrite {
                data,
                prefix,
                tail_from,
                patches,
                check: Box::new(move |data, written| {
                    check(data, written, tail_from, &changed, end, new)
                }),
            })
        }
    })
}

/// The copy differs before the inserted bytes only where planned, and parses as a JPEG whose picture
/// ends at `end` and says the orientation `new`.
fn check(
    data: &[u8],
    written: &[u8],
    tail_from: usize,
    changed: &[Range<usize>],
    end: usize,
    new: u8,
) -> Result<(), SaveError> {
    let moved = (0..tail_from)
        .any(|i| written.get(i) != data.get(i) && !changed.iter().any(|r| r.contains(&i)));
    if moved {
        return Err(SaveError::bad_copy("the copy changes more than planned"));
    }
    if parse(written)?.primary_end != end {
        return Err(SaveError::bad_copy(
            "the picture of the copy has another end",
        ));
    }
    if jpeg_orientation(&mut Cursor::new(written)) != new {
        return Err(SaveError::bad_copy("the copy does not say the orientation"));
    }
    Ok(())
}

/// What `data` is, found by [`parse`].
pub(super) struct Parsed {
    /// Where a new segment goes: after SOI, or after the JFIF segment when there is one.
    insert_at: usize,
    exif: Option<ExifSegment>,
    /// The payloads (`MPF\0` and the index) of the index-of-pictures segments of the headers.
    pub(super) mpf: Vec<Range<usize>>,
    /// One past the end of image marker of the first picture.
    pub(super) primary_end: usize,
}

struct ExifSegment {
    /// Where the length field is.
    length_at: usize,
    /// The value of the length field.
    length: usize,
    tiff_at: usize,
    tiff_len: usize,
}

fn be16(data: &[u8], at: usize) -> Option<usize> {
    let b: [u8; 2] = data.get(at..at.checked_add(2)?)?.try_into().ok()?;
    Some(usize::from(u16::from_be_bytes(b)))
}

/// The marker at `pos` (fill bytes skipped): its code, the position of its `0xFF` and the one after
/// the code.
fn marker_at(data: &[u8], pos: usize) -> Option<(u8, usize, usize)> {
    if *data.get(pos)? != 0xFF {
        return None;
    }
    let mut at = pos + 1;
    while *data.get(at)? == 0xFF {
        at += 1;
    }
    let code = data[at];
    (code != 0).then_some((code, pos, at + 1))
}

/// The end of the segment whose length field is at `at` (the position after its marker).
fn segment_end(data: &[u8], at: usize) -> Result<usize, SaveError> {
    let length = be16(data, at).ok_or(SaveError::Refused("a segment is cut"))?;
    let end = at + length;
    if length < 2 || end > data.len() {
        return Err(SaveError::Refused("a segment is damaged or cut"));
    }
    Ok(end)
}

/// Walks the first picture of the JPEG `data` from its start to its end of image: every segment
/// must fit in the file, a frame must come before the scan, and the scan must end.
pub(super) fn parse(data: &[u8]) -> Result<Parsed, SaveError> {
    if !data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Err(SaveError::Refused("not a JPEG"));
    }
    let mut pos = 2;
    let mut insert_at = 2;
    let mut mpf = Vec::new();
    let mut exif = None;
    let mut frame = false;
    loop {
        let (code, start, after) =
            marker_at(data, pos).ok_or(SaveError::Refused("a marker is missing"))?;
        match code {
            0x01 | 0xD0..=0xD7 => {
                pos = after;
                continue;
            }
            0xD8 => return Err(SaveError::Refused("a second start of image")),
            0xD9 => return Err(SaveError::Refused("no scan")),
            _ => {}
        }
        let end = segment_end(data, after)?;
        let payload = &data[after + 2..end];
        if code == 0xE0 && start == 2 && payload.starts_with(b"JFIF\0") {
            insert_at = end;
        }
        if code == 0xE2 && payload.starts_with(MPF_NAME) {
            mpf.push(after + 2..end);
        }
        if code == 0xE1 && exif.is_none() && payload.starts_with(EXIF_HEADER) {
            exif = Some(ExifSegment {
                length_at: after,
                length: end - after,
                tiff_at: after + 2 + EXIF_HEADER.len(),
                tiff_len: payload.len() - EXIF_HEADER.len(),
            });
        }
        if matches!(code, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
            frame = true;
        }
        pos = end;
        if code == 0xDA {
            if !frame {
                return Err(SaveError::Refused("a scan without a frame"));
            }
            break;
        }
    }
    // The entropy-coded data, and the segments between the scans of a progressive picture.
    let mut i = pos;
    let primary_end = loop {
        let off = data[i..]
            .iter()
            .position(|b| *b == 0xFF)
            .ok_or(SaveError::Refused("the picture has no end"))?;
        i += off;
        let code = *data
            .get(i + 1)
            .ok_or(SaveError::Refused("the picture has no end"))?;
        match code {
            0x00 | 0x01 | 0xD0..=0xD7 => i += 2,
            0xFF => i += 1,
            0xD9 => break i + 2,
            0xD8 => return Err(SaveError::Refused("a second start of image")),
            _ => i = segment_end(data, i + 2)?,
        }
    };
    Ok(Parsed {
        insert_at,
        exif,
        mpf,
        primary_end,
    })
}

/// Where the size the index of pictures `payload` (at `data[range]`) gives for its first picture is
/// in the file, that size and the byte order of the index.
pub(super) fn mpf_first_size(data: &[u8], range: &Range<usize>) -> Option<(usize, u32, bool)> {
    let tiff_at = range.start + MPF_NAME.len();
    let tiff = data.get(tiff_at..range.end)?;
    let big = match tiff.get(..2)? {
        b"MM" => true,
        b"II" => false,
        _ => return None,
    };
    let u16_at = |at: usize| -> Option<u16> {
        let b: [u8; 2] = tiff.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if big {
            u16::from_be_bytes(b)
        } else {
            u16::from_le_bytes(b)
        })
    };
    let u32_at = |at: usize| -> Option<u32> {
        let b: [u8; 4] = tiff.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if big {
            u32::from_be_bytes(b)
        } else {
            u32::from_le_bytes(b)
        })
    };
    if u16_at(2)? != 42 {
        return None;
    }
    let ifd = usize::try_from(u32_at(4)?).ok()?;
    for i in 0..usize::from(u16_at(ifd)?).min(64) {
        let entry = ifd + 2 + i * 12;
        if u16_at(entry)? != MPF_TAG_ENTRIES {
            continue;
        }
        // One entry is 16 bytes: its attributes, then its size.
        if u32_at(entry + 4)? < 16 {
            return None;
        }
        let size_at = usize::try_from(u32_at(entry + 8)?).ok()?.checked_add(4)?;
        return Some((tiff_at + size_at, u32_at(size_at)?, big));
    }
    None
}

/// The bytes of the indexes of pictures that a rewrite has to change, as (position in `data`, new
/// bytes), when `added` bytes are put in front of `data[tail_from..]`. An index counts its offsets
/// from its own header: before the change that header does not move while the pictures after it do,
/// so such a file is refused. After it everything moves together, and only the size an index gives
/// for the first picture, when it is the real one, has to grow.
fn mpf_patches(
    data: &[u8],
    parsed: &Parsed,
    tail_from: usize,
    added: usize,
) -> Result<Vec<Patch>, SaveError> {
    let mut patches = Vec::new();
    for range in &parsed.mpf {
        if range.start < tail_from {
            return Err(SaveError::Refused(
                "an index of pictures lies before the change",
            ));
        }
        let Some((at, size, big)) = mpf_first_size(data, range) else {
            continue;
        };
        if size as usize != parsed.primary_end {
            continue;
        }
        let new = u32::try_from(parsed.primary_end + added)
            .map_err(|_| SaveError::Refused("the first picture is too big for its index"))?;
        let bytes = if big {
            new.to_be_bytes()
        } else {
            new.to_le_bytes()
        };
        patches.push(Patch {
            at: at as u64,
            old: data[at..at + 4].to_vec(),
            new: bytes.to_vec(),
        });
    }
    Ok(patches)
}

/// What a save has to do to the bytes.
enum Change {
    Nothing,
    InPlace(Patch),
    /// The file becomes `prefix` and then `data[tail_from..]`. Before `tail_from` the file differs
    /// from `data` in the `changed` ranges and in the bytes of `prefix` after it.
    Rewrite {
        prefix: Vec<u8>,
        tail_from: usize,
        changed: Vec<Range<usize>>,
    },
}

/// How the bytes of the picture are changed so that it says `new`.
fn change(data: &[u8], parsed: &Parsed, new: u8) -> Result<Change, SaveError> {
    let Some(exif) = &parsed.exif else {
        // A picture without EXIF is upright: nothing to say for orientation 1.
        if new == 1 {
            return Ok(Change::Nothing);
        }
        return Ok(add_exif(data, parsed.insert_at, new));
    };
    let tiff = &data[exif.tiff_at..exif.tiff_at + exif.tiff_len];
    let ifd = Ifd0::read(tiff)?;
    if ifd.shown(tiff) == new {
        return Ok(Change::Nothing);
    }
    match ifd.orientation {
        Some(entry) => {
            if !ifd.is_one_short(tiff, entry) {
                return Err(SaveError::Refused("the Orientation tag is not a short"));
            }
            let at = exif.tiff_at + entry + 8;
            Ok(Change::InPlace(Patch {
                at: at as u64,
                old: data[at..at + 2].to_vec(),
                new: ifd.order.u16_bytes(u16::from(new)).to_vec(),
            }))
        }
        None => add_tag(data, exif, tiff, &ifd, new),
    }
}

/// A minimal EXIF segment inserted at `at`.
fn add_exif(data: &[u8], at: usize, new: u8) -> Change {
    let tiff = exif_tiff(new);
    let mut segment = vec![0xFF, 0xE1];
    segment.extend_from_slice(&((2 + EXIF_HEADER.len() + tiff.len()) as u16).to_be_bytes());
    segment.extend_from_slice(EXIF_HEADER);
    segment.extend_from_slice(&tiff);
    let mut prefix = data[..at].to_vec();
    prefix.extend_from_slice(&segment);
    Change::Rewrite {
        prefix,
        tail_from: at,
        changed: Vec::new(),
    }
}

/// A new IFD0 put after the block, and the header and the segment length made to say so. The old
/// IFD0 stays where it is, unused, so every offset of the block keeps its meaning.
fn add_tag(
    data: &[u8],
    exif: &ExifSegment,
    tiff: &[u8],
    ifd: &Ifd0,
    new: u8,
) -> Result<Change, SaveError> {
    let end = exif.tiff_at + exif.tiff_len;
    let pad = exif.tiff_len % 2;
    let mut block = vec![0u8; pad];
    block.extend(ifd.with_orientation(tiff, ifd.first_after_orientation(tiff), new)?);
    let length = exif.length + block.len();
    let new_ifd = u32::try_from(exif.tiff_len + pad)
        .map_err(|_| SaveError::Refused("the EXIF block is too big"))?;
    if length > MAX_SEGMENT_LENGTH {
        return Err(SaveError::Refused("the EXIF block is full"));
    }
    let mut prefix = data[..end].to_vec();
    prefix[exif.length_at..exif.length_at + 2].copy_from_slice(&(length as u16).to_be_bytes());
    prefix[exif.tiff_at + 4..exif.tiff_at + 8].copy_from_slice(&ifd.order.u32_bytes(new_ifd));
    prefix.extend_from_slice(&block);
    Ok(Change::Rewrite {
        prefix,
        tail_from: end,
        changed: vec![
            exif.length_at..exif.length_at + 2,
            exif.tiff_at + 4..exif.tiff_at + 8,
        ],
    })
}
