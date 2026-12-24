//! What mpv does not get from a HEIC or AVIF file: the turn and the mirror of the main picture (the item
//! properties `irot` and `imir`; the orientation in the EXIF block only informs and is not read) and,
//! for one in tiles, its colours (`colr`).

use std::io::{Read, Seek};

use crate::common::binary::bmff::{BoxHdr, children, mem_boxes};
use crate::common::binary::bytes::{be16, be32};
use crate::common::binary::read_at;
use crate::image::edit::{ColorSpace, Transfer};

/// Boxes looked at in one list.
const MAX_BOXES: usize = 4096;
/// A list of items or of their properties is never read past this size.
const MAX_LIST: u64 = 1024 * 1024;

/// How far a number of a profile's matrix may be from the one of the space it is taken for.
const SAME_MATRIX: f32 = 0.01;

/// The colours of a picture in tiles, as the code points of ITU-T H.273; 2 is "not said".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileColours {
    pub primaries: u8,
    pub transfer: u8,
}

impl TileColours {
    const NOT_SAID: Self = Self {
        primaries: 2,
        transfer: 2,
    };

    /// The code points of an ICC profile that is one of sRGB or Display P3; mpv's filter can name no
    /// other space a profile may describe.
    fn of_profile(icc: &[u8]) -> Self {
        let Ok(space) = ColorSpace::from_icc(icc) else {
            return Self::NOT_SAID;
        };
        if space.transfer() != Transfer::Srgb {
            return Self::NOT_SAID;
        }
        let is = |known: ColorSpace| {
            let (a, b) = (space.to_srgb(), known.to_srgb());
            let mut pairs = a.as_flattened().iter().zip(b.as_flattened());
            pairs.all(|(a, b)| (a - b).abs() < SAME_MATRIX)
        };
        let primaries = if is(ColorSpace::srgb()) {
            1
        } else if is(ColorSpace::display_p3()) {
            12
        } else {
            return Self::NOT_SAID;
        };
        Self {
            primaries,
            transfer: 13,
        }
    }

    /// mpv's name of the primaries.
    pub(crate) const fn primaries_name(self) -> Option<&'static str> {
        Some(match self.primaries {
            1 => "bt.709",
            5 => "bt.601-625",
            6 | 7 => "bt.601-525",
            9 => "bt.2020",
            11 => "dci-p3",
            12 => "display-p3",
            _ => return None,
        })
    }

    /// mpv's name of the transfer curve.
    const fn gamma_name(self) -> Option<&'static str> {
        Some(match self.transfer {
            1 | 6 | 14 | 15 => "bt.1886",
            4 => "gamma2.2",
            5 => "gamma2.8",
            8 => "linear",
            13 => "srgb",
            16 => "pq",
            18 => "hlg",
            _ => return None,
        })
    }

    /// mpv's filter that says the turn of the picture, in degrees, and its colours. What is not said
    /// gets the defaults a whole picture without tags gets.
    pub(crate) fn filter(self, degrees: u32) -> String {
        let mut filter = format!("format:rotate={degrees}");
        for (option, name) in [
            ("primaries", self.primaries_name()),
            ("gamma", self.gamma_name()),
        ] {
            if let Some(name) = name {
                filter.extend([":", option, "=", name]);
            }
        }
        filter
    }
}

/// What the file says of its main picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Main {
    /// The turn and the mirror as an EXIF orientation.
    pub(super) orientation: u8,
    /// The colours of a picture put together from others (`grid`, `iovl`).
    pub(super) tiles: Option<TileColours>,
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
    let mut properties = |r: &mut R, id| {
        find(b"iprp")
            .and_then(|b| properties_of(r, b, id, len, &mut steps))
            .unwrap_or_default()
    };
    let own = properties(r, id);
    let tiles = matches!(kind.as_ref(), Some(b"grid" | b"iovl")).then(|| {
        // Older iPhones write the profile on the tiles only.
        let mut of_tile = |r: &mut R| {
            let iref = payload(r, find(b"iref")?, len)?;
            let tile = properties(r, first_tile(&iref, id)?);
            colours(r, &tile, len)
        };
        colours(r, &own, len)
            .or_else(|| of_tile(r))
            .unwrap_or(TileColours::NOT_SAID)
    });
    Some(Main {
        orientation: turn_and_mirror(r, &own, len),
        tiles,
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

/// The first of the items `iref` says the picture `id` is put together from.
fn first_tile(iref: &[u8], id: u32) -> Option<u32> {
    let wide = *iref.first()? != 0;
    let number = |b: &[u8], at: usize| {
        if wide {
            be32(b, at)
        } else {
            be16(b, at).map(u32::from)
        }
    };
    let size = if wide { 4 } else { 2 };
    mem_boxes(iref.get(4..)?, MAX_BOXES)
        .into_iter()
        .filter(|(kind, _)| kind == b"dimg")
        .filter(|(_, from)| number(from, 0) == Some(id) && be16(from, size) > Some(0))
        .find_map(|(_, from)| number(from, size + 2))
}

/// The properties the item `id` has, in its order.
fn properties_of<R: Read + Seek>(
    r: &mut R,
    iprp: &BoxHdr,
    id: u32,
    len: u64,
    steps: &mut usize,
) -> Option<Vec<BoxHdr>> {
    let parts = children(r, iprp.content(), iprp.end(), len, steps, 16);
    let part = |kind: &[u8; 4]| parts.iter().find(|b| &b.kind == kind);
    let ipma = payload(r, part(b"ipma")?, len)?;
    let ipco = part(b"ipco")?;
    let properties = children(r, ipco.content(), ipco.end(), len, steps, MAX_BOXES);
    // Numbers start at 1; 0 stands for none.
    let property = |number: usize| properties.get(number.checked_sub(1)?).copied();
    let numbers = numbers_of(&ipma, id)?;
    Some(numbers.into_iter().filter_map(property).collect())
}

/// The turn and the mirror `properties` ask for, as an EXIF orientation.
fn turn_and_mirror<R: Read + Seek>(r: &mut R, properties: &[BoxHdr], len: u64) -> u8 {
    let (mut left_turns, mut mirror) = (0, None);
    for property in properties {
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
    orientation(left_turns, mirror)
}

/// The colours `properties` say, if they say any: a profile counts before code points.
fn colours<R: Read + Seek>(r: &mut R, properties: &[BoxHdr], len: u64) -> Option<TileColours> {
    let mut said = None;
    for property in properties.iter().filter(|b| &b.kind == b"colr") {
        let Some(colr) = payload(r, property, len) else {
            continue;
        };
        match colr.split_at_checked(4) {
            Some((b"prof" | b"rICC", icc)) => return Some(TileColours::of_profile(icc)),
            Some((b"nclx", points)) => {
                let point = |at| be16(points, at).and_then(|p| u8::try_from(p).ok());
                said = Some(TileColours {
                    primaries: point(0).unwrap_or(2),
                    transfer: point(2).unwrap_or(2),
                });
            }
            _ => {}
        }
    }
    said
}

/// The numbers of the properties `ipma` gives the item `id`.
fn numbers_of(ipma: &[u8], id: u32) -> Option<Vec<usize>> {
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
