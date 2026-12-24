//! What `iinf` and `iloc` of a HEIF or AVIF file say of its items: their type, and where their data
//! is. Read by the information panel and by the save of a turn, which also needs to know where each
//! number is written.

use crate::common::binary::bmff;
use crate::common::binary::bytes::{be16, be32};

/// Boxes, entries and items looked at in one list.
const MAX_ITEMS: usize = 4096;
/// An item of a HEIF file is never made of more extents than this.
const MAX_EXTENTS: u16 = 256;

/// What `iinf` says of an item.
pub(in crate::image) struct Item {
    pub(in crate::image) id: u32,
    pub(in crate::image) kind: [u8; 4],
    /// The content type of a `mime` item.
    pub(in crate::image) mime: Option<String>,
}

/// One piece of an item.
pub(in crate::image) struct Extent {
    pub(in crate::image) offset: u64,
    pub(in crate::image) length: u64,
    /// Where the offset is written, in the content of `iloc`.
    pub(in crate::image) offset_at: usize,
}

/// Where `iloc` says an item is.
pub(in crate::image) struct Location {
    pub(in crate::image) id: u32,
    /// 0: offsets in the file, 1: offsets in the `idat` box.
    pub(in crate::image) method: u16,
    pub(in crate::image) data_reference: u16,
    pub(in crate::image) base: u64,
    /// Where the base is written, in the content of `iloc`, and in how many bytes.
    pub(in crate::image) base_at: usize,
    pub(in crate::image) base_size: usize,
    /// The bytes an offset is written in.
    pub(in crate::image) offset_size: usize,
    pub(in crate::image) extents: Vec<Extent>,
}

/// `iinf`: a full box with the number of entries, then one `infe` box each (versions 2 and 3).
pub(in crate::image) fn parse_iinf(data: &[u8]) -> Vec<Item> {
    let (header, version) = (4, data.first().copied().unwrap_or(0));
    let skip = header + if version == 0 { 2 } else { 4 };
    let Some(rest) = data.get(skip..) else {
        return Vec::new();
    };
    bmff::mem_boxes(rest, MAX_ITEMS)
        .into_iter()
        .filter(|(kind, _)| kind == b"infe")
        .filter_map(|(_, infe)| parse_infe(infe))
        .collect()
}

/// The number of items `iinf` says it lists.
pub(in crate::image) fn iinf_count(data: &[u8]) -> Option<u32> {
    match data.first()? {
        0 => be16(data, 4).map(u32::from),
        _ => be32(data, 4),
    }
}

fn parse_infe(data: &[u8]) -> Option<Item> {
    let (id, kind_at) = match data.first()? {
        2 => (u32::from(be16(data, 4)?), 8),
        3 => (be32(data, 4)?, 10),
        _ => return None,
    };
    let kind: [u8; 4] = data.get(kind_at..kind_at + 4)?.try_into().ok()?;
    let mime = if &kind == b"mime" {
        // Item name, then the content type.
        let (_, rest) = cstr(data.get(kind_at + 4..)?)?;
        cstr(rest).map(|(t, _)| String::from_utf8_lossy(t).into_owned())
    } else {
        None
    };
    Some(Item { id, kind, mime })
}

/// The text up to a NUL, and what follows it.
fn cstr(data: &[u8]) -> Option<(&[u8], &[u8])> {
    let n = data.iter().position(|b| *b == 0)?;
    Some((&data[..n], &data[n + 1..]))
}

/// A reader of big-endian numbers of 0 to 8 bytes.
struct Fields<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Fields<'_> {
    fn uint(&mut self, size: usize) -> Option<u64> {
        let bytes = self.data.get(self.pos..self.pos.checked_add(size)?)?;
        if size > 8 {
            return None;
        }
        self.pos += size;
        Some(bytes.iter().fold(0, |acc, b| acc << 8 | u64::from(*b)))
    }
}

/// What `iloc` says, versions 0 to 2.
pub(in crate::image) struct Locations {
    pub(in crate::image) version: u8,
    pub(in crate::image) locations: Vec<Location>,
    /// Every entry it counts was read with all its pieces, and nothing follows them.
    pub(in crate::image) complete: bool,
}

/// What was read before a damaged entry is kept.
pub(in crate::image) fn parse_iloc(data: &[u8]) -> Locations {
    let version = data.first().copied().unwrap_or(0);
    let mut found = Locations {
        version,
        locations: Vec::new(),
        complete: false,
    };
    let mut f = Fields { data, pos: 4 };
    let (Some(sizes), Some(more)) = (f.uint(1), f.uint(1)) else {
        return found;
    };
    let sizes = Sizes {
        offset: (sizes >> 4) as usize,
        length: (sizes & 15) as usize,
        base: (more >> 4) as usize,
        index: if version >= 1 {
            (more & 15) as usize
        } else {
            0
        },
    };
    let count = if version < 2 { f.uint(2) } else { f.uint(4) };
    let Some(count) = count else {
        return found;
    };
    let mut whole = true;
    for _ in 0..count.min(MAX_ITEMS as u64) {
        let Some((location, all)) = parse_location(&mut f, version, &sizes) else {
            return found;
        };
        whole &= all;
        found.locations.push(location);
    }
    found.complete = whole && count <= MAX_ITEMS as u64 && f.pos == data.len();
    found
}

/// The sizes of the numbers of an `iloc`.
struct Sizes {
    offset: usize,
    length: usize,
    base: usize,
    index: usize,
}

/// One entry, and whether all its pieces are kept.
fn parse_location(f: &mut Fields<'_>, version: u8, sizes: &Sizes) -> Option<(Location, bool)> {
    let id = f.uint(if version < 2 { 2 } else { 4 })? as u32;
    let method = if version >= 1 {
        f.uint(2)? as u16 & 15
    } else {
        0
    };
    let data_reference = f.uint(2)? as u16;
    let base_at = f.pos;
    let base = f.uint(sizes.base)?;
    let count = f.uint(2)? as u16;
    let mut extents = Vec::new();
    for _ in 0..count {
        f.uint(sizes.index)?;
        let offset_at = f.pos;
        let offset = f.uint(sizes.offset)?;
        let length = f.uint(sizes.length)?;
        if extents.len() < usize::from(MAX_EXTENTS) {
            extents.push(Extent {
                offset,
                length,
                offset_at,
            });
        }
    }
    // An item in more pieces than that is none of the two we read.
    let whole = count <= MAX_EXTENTS;
    if !whole {
        extents.clear();
    }
    let location = Location {
        id,
        method,
        data_reference,
        base,
        base_at,
        base_size: sizes.base,
        offset_size: sizes.offset,
        extents,
    };
    Some((location, whole))
}
