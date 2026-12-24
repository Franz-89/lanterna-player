//! The turn and the mirror of the main picture of a HEIC or AVIF file: the item properties `irot` and
//! `imir`. The orientation in the EXIF block of such a file only informs and is not read.

use std::io::{Read, Seek};

use crate::common::binary::bmff::{BoxHdr, children, mem_boxes};
use crate::common::binary::bytes::{be16, be32};
use crate::common::binary::read_at;

/// Boxes looked at in one list.
const MAX_BOXES: usize = 4096;
/// A list of items or of their properties is never read past this size.
const MAX_LIST: u64 = 1024 * 1024;

/// What the file says of its main picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Main {
    /// The turn and the mirror as an EXIF orientation.
    pub(super) orientation: u8,
    /// The picture is put together from others (`grid`, `iovl`).
    pub(super) tiled: bool,
}

/// `None` when the file has no main picture that can be read.
pub(super) fn main_picture<R: Read + Seek>(r: &mut R, len: u64) -> Option<Main> {
    let mut steps = 0;
    let meta = child(r, 0, len, len, &mut steps, b"meta")?;
    // A full box: version and flags come first.
    let boxes = children(
        r,
        meta.content() + 4,
        meta.end(),
        len,
        &mut steps,
        MAX_BOXES,
    );
    let find = |kind: &[u8; 4]| boxes.iter().find(|b| &b.kind == kind);
    let pitm = payload(r, find(b"pitm")?, len)?;
    let id = match pitm.first()? {
        0 => u32::from(be16(&pitm, 4)?),
        _ => be32(&pitm, 4)?,
    };
    let kind = find(b"iinf")
        .and_then(|b| payload(r, b, len))
        .and_then(|b| item_kind(&b, id));
    let orientation = find(b"iprp")
        .and_then(|b| turn_and_mirror(r, b, id, len, &mut steps))
        .unwrap_or(1);
    Some(Main {
        orientation,
        tiled: matches!(kind.as_ref(), Some(b"grid" | b"iovl")),
    })
}

fn child<R: Read + Seek>(
    r: &mut R,
    start: u64,
    end: u64,
    len: u64,
    steps: &mut usize,
    kind: &[u8; 4],
) -> Option<BoxHdr> {
    let boxes = children(r, start, end, len, steps, MAX_BOXES);
    boxes.into_iter().find(|b| &b.kind == kind)
}

fn payload<R: Read + Seek>(r: &mut R, b: &BoxHdr, len: u64) -> Option<Vec<u8>> {
    let size = b.end() - b.content();
    (size <= MAX_LIST)
        .then(|| read_at(r, b.content(), size, len))
        .flatten()
}

/// The type `iinf` gives the item `id`.
fn item_kind(iinf: &[u8], id: u32) -> Option<[u8; 4]> {
    let entries = iinf.get(if *iinf.first()? == 0 { 6 } else { 8 }..)?;
    mem_boxes(entries, MAX_BOXES)
        .into_iter()
        .filter(|(kind, _)| kind == b"infe")
        .find_map(|(_, infe)| {
            let (item, kind_at) = match infe.first()? {
                2 => (u32::from(be16(infe, 4)?), 8),
                3 => (be32(infe, 4)?, 10),
                _ => return None,
            };
            let kind = infe.get(kind_at..kind_at + 4)?;
            (item == id).then(|| kind.try_into().ok()).flatten()
        })
}

fn turn_and_mirror<R: Read + Seek>(
    r: &mut R,
    iprp: &BoxHdr,
    id: u32,
    len: u64,
    steps: &mut usize,
) -> Option<u8> {
    let parts = children(r, iprp.content(), iprp.end(), len, steps, 16);
    let part = |kind: &[u8; 4]| parts.iter().find(|b| &b.kind == kind);
    let ipma = payload(r, part(b"ipma")?, len)?;
    let ipco = part(b"ipco")?;
    let properties = children(r, ipco.content(), ipco.end(), len, steps, MAX_BOXES);
    let (mut left_turns, mut mirror) = (0, None);
    for number in properties_of(&ipma, id)? {
        // Numbers start at 1; 0 stands for none.
        let Some(property) = number.checked_sub(1).and_then(|n| properties.get(n)) else {
            continue;
        };
        if !matches!(&property.kind, b"irot" | b"imir") {
            continue;
        }
        let Some(value) = read_at(r, property.content(), 1, property.end().min(len)) else {
            continue;
        };
        if &property.kind == b"irot" {
            left_turns = value[0] & 3;
        } else {
            mirror = Some(value[0] & 1);
        }
    }
    Some(orientation(left_turns, mirror))
}

/// The numbers of the properties `ipma` gives the item `id`.
fn properties_of(ipma: &[u8], id: u32) -> Option<Vec<usize>> {
    let (version, wide) = (*ipma.first()?, ipma.get(3)? & 1 == 1);
    let entries = be32(ipma, 4)?;
    let mut at = 8;
    for _ in 0..entries {
        let item = if version == 0 {
            at += 2;
            u32::from(be16(ipma, at - 2)?)
        } else {
            at += 4;
            be32(ipma, at - 4)?
        };
        let count = usize::from(*ipma.get(at)?);
        at += 1;
        let size = count * if wide { 2 } else { 1 };
        let numbers = ipma.get(at..at + size)?;
        at += size;
        if item == id {
            // The first bit says that the property must be understood.
            return Some(if wide {
                let pairs = numbers.as_chunks::<2>().0;
                pairs
                    .iter()
                    .map(|n| usize::from(u16::from_be_bytes(*n) & 0x7FFF))
                    .collect()
            } else {
                numbers.iter().map(|n| usize::from(n & 0x7F)).collect()
            });
        }
    }
    None
}

/// The EXIF orientation of a picture turned to the left `left_turns` times and then mirrored: `Some(0)`
/// top and bottom change places, `Some(1)` left and right.
const fn orientation(left_turns: u8, mirror: Option<u8>) -> u8 {
    match (left_turns, mirror) {
        (0, None) => 1,
        (1, None) => 8,
        (2, None) => 3,
        (_, None) => 6,
        (0, Some(0)) | (2, Some(1)) => 4,
        (0, Some(_)) | (2, Some(_)) => 2,
        (1, Some(0)) | (3, Some(1)) => 5,
        (_, Some(_)) => 7,
    }
}

#[cfg(test)]
mod tests;
