//! ISO base media files: the items of HEIF and AVIF, the boxes of JPEG XL and of Canon CR3.

use std::collections::HashMap;
use std::io::{Read, Seek};

use super::Blocks;
use crate::image::meta::exif::Root;
use crate::image::meta::io::{Budget, MAX_BLOCK, MAX_ITEMS, be16, be32, be64};

/// The `uuid` box of a CR3 `moov` that holds the `CMT` boxes with the IFDs.
const CANON_UUID: &[u8] = b"\x85\xc0\xb6\x87\x82\x0f\x11\xe0\x81\x11\xf4\xce\x46\x2b\x6a\x48";
/// The `uuid` box of a CR3 that holds the XMP packet.
const XMP_UUID: &[u8] = b"\xbe\x7a\xcf\xcb\x97\xa9\x42\xe8\x9c\x71\x99\x94\x91\xe3\xaf\xac";
/// An item of a HEIF file is never made of more extents than this.
const MAX_EXTENTS: u16 = 256;

/// A box of the file: its type and where its payload lies.
struct BoxAt {
    kind: [u8; 4],
    data: u64,
    end: u64,
}

/// The boxes that follow each other in the file from `pos` to `end`.
fn file_boxes<R: Read + Seek>(
    r: &mut R,
    budget: &mut Budget,
    mut pos: u64,
    end: u64,
) -> Vec<BoxAt> {
    let mut found = Vec::new();
    while pos + 8 <= end && budget.item() {
        let Some(head) = budget.read_at(r, pos, 8) else {
            break;
        };
        let kind = [head[4], head[5], head[6], head[7]];
        let (header, box_end) = match be32(&head).map(u64::from) {
            Some(0) => (8, end),
            Some(1) => match budget.read_at(r, pos + 8, 8).as_deref().and_then(be64) {
                Some(size) => (16, pos.saturating_add(size)),
                None => break,
            },
            Some(size) => (8, pos + size),
            None => break,
        };
        if box_end < pos + header || box_end > end {
            break;
        }
        found.push(BoxAt {
            kind,
            data: pos + header,
            end: box_end,
        });
        pos = box_end;
    }
    found
}

fn payload<R: Read + Seek>(r: &mut R, budget: &mut Budget, b: &BoxAt) -> Option<Vec<u8>> {
    budget.read_at(r, b.data, b.end - b.data)
}

/// The boxes that follow each other in `data`.
fn mem_boxes(data: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut found = Vec::new();
    let mut rest = data;
    while rest.len() >= 8 && found.len() < MAX_ITEMS {
        let kind = [rest[4], rest[5], rest[6], rest[7]];
        let (header, size) = match be32(rest) {
            Some(0) => (8, rest.len() as u64),
            Some(1) => match rest.get(8..).and_then(be64) {
                Some(size) => (16, size),
                None => break,
            },
            Some(size) => (8, u64::from(size)),
            None => break,
        };
        let Ok(size) = usize::try_from(size) else {
            break;
        };
        if size < header || size > rest.len() {
            break;
        }
        found.push((kind, &rest[header..size]));
        rest = &rest[size..];
    }
    found
}

/// The TIFF payload of an `Exif` item or box: a 4 byte offset (from its own end) and the data.
fn exif_of_item(data: &[u8]) -> Option<&[u8]> {
    let skip = usize::try_from(be32(data)?).ok()?;
    data.get(4usize.checked_add(skip)?..)
}

pub(in crate::image::meta) fn read_jxl<R: Read + Seek>(
    r: &mut R,
    budget: &mut Budget,
    out: &mut Blocks,
) {
    let end = budget.len();
    // `brob` boxes hold the same two kinds compressed with Brotli: skipped.
    for b in file_boxes(r, budget, 0, end) {
        match &b.kind {
            b"Exif" => {
                if let Some(data) = payload(r, budget, &b)
                    && let Some(tiff) = exif_of_item(&data)
                {
                    out.set_exif(tiff.to_vec());
                }
            }
            b"xml " => {
                if let Some(data) = payload(r, budget, &b) {
                    out.xmp.push(data);
                }
            }
            _ => {}
        }
    }
}

/// The `uuid` box of a JPEG 2000 file that holds an EXIF block.
const JP2_EXIF_UUID: &[u8] = b"JpgTiffExif->JP2";

/// The EXIF block and the XMP packet that the `uuid` boxes of a JPEG 2000 file hold.
pub(in crate::image::meta) fn read_jp2<R: Read + Seek>(
    r: &mut R,
    budget: &mut Budget,
    out: &mut Blocks,
) {
    let end = budget.len();
    for b in file_boxes(r, budget, 0, end) {
        if &b.kind != b"uuid" || b.end - b.data < 16 {
            continue;
        }
        let Some(data) = payload(r, budget, &b) else {
            continue;
        };
        if let Some(tiff) = data.strip_prefix(JP2_EXIF_UUID) {
            out.set_exif(tiff.to_vec());
        } else if let Some(xmp) = data.strip_prefix(XMP_UUID) {
            out.xmp.push(xmp.to_vec());
        }
    }
}

pub(in crate::image::meta) fn read_cr3<R: Read + Seek>(
    r: &mut R,
    budget: &mut Budget,
    out: &mut Blocks,
) {
    let end = budget.len();
    for b in file_boxes(r, budget, 0, end) {
        match &b.kind {
            b"moov" => {
                let Some(moov) = payload(r, budget, &b) else {
                    continue;
                };
                for (kind, data) in mem_boxes(&moov) {
                    if &kind != b"uuid" || !data.starts_with(CANON_UUID) {
                        continue;
                    }
                    // Each CMT box is a TIFF of its own: IFD0, the EXIF IFD, the GPS IFD.
                    for (kind, tiff) in mem_boxes(&data[CANON_UUID.len()..]) {
                        match &kind {
                            b"CMT1" => out.push_exif(Root::Ifd0, tiff.to_vec()),
                            b"CMT2" => out.push_exif(Root::Exif, tiff.to_vec()),
                            b"CMT4" => out.push_exif(Root::Gps, tiff.to_vec()),
                            _ => {}
                        }
                    }
                }
            }
            b"uuid" => {
                let named = budget.read_at(r, b.data, XMP_UUID.len() as u64);
                if named.as_deref() == Some(XMP_UUID)
                    && let Some(xmp) = budget.read_at(
                        r,
                        b.data + XMP_UUID.len() as u64,
                        b.end - b.data - XMP_UUID.len() as u64,
                    )
                {
                    out.xmp.push(xmp);
                }
            }
            _ => {}
        }
    }
}

/// What `iinf` says of an item.
struct Item {
    id: u32,
    kind: [u8; 4],
    /// The content type of a `mime` item.
    mime: Option<String>,
}

/// Where `iloc` says an item is.
struct Location {
    /// 0: offsets in the file, 1: offsets in the `idat` box.
    method: u16,
    base: u64,
    extents: Vec<(u64, u64)>,
}

pub(in crate::image::meta) fn read_heif<R: Read + Seek>(
    r: &mut R,
    budget: &mut Budget,
    out: &mut Blocks,
) {
    let end = budget.len();
    let Some(meta) = file_boxes(r, budget, 0, end)
        .into_iter()
        .find(|b| &b.kind == b"meta")
    else {
        return;
    };
    let Some(meta) = payload(r, budget, &meta) else {
        return;
    };
    // `meta` is a full box: version and flags come first.
    let Some(body) = meta.get(4..) else {
        return;
    };
    let (mut items, mut locations, mut idat) = (Vec::new(), HashMap::new(), &[][..]);
    for (kind, data) in mem_boxes(body) {
        match &kind {
            b"iinf" => items = parse_iinf(data),
            b"iloc" => locations = parse_iloc(data),
            b"idat" => idat = data,
            _ => {}
        }
    }
    let mut has_exif = false;
    for item in &items {
        let wanted = match &item.kind {
            b"Exif" => !has_exif,
            b"mime" => item
                .mime
                .as_deref()
                .is_some_and(|m| m.eq_ignore_ascii_case("application/rdf+xml")),
            _ => false,
        };
        let Some(location) = locations.get(&item.id).filter(|_| wanted) else {
            continue;
        };
        let Some(data) = item_data(r, budget, location, idat) else {
            continue;
        };
        if &item.kind == b"Exif" {
            if let Some(tiff) = exif_of_item(&data) {
                out.set_exif(tiff.to_vec());
                has_exif = true;
            }
        } else {
            out.xmp.push(data);
        }
    }
}

fn item_data<R: Read + Seek>(
    r: &mut R,
    budget: &mut Budget,
    location: &Location,
    idat: &[u8],
) -> Option<Vec<u8>> {
    let mut bytes: Vec<u8> = Vec::new();
    for &(offset, length) in &location.extents {
        let start = location.base.checked_add(offset)?;
        let part = match location.method {
            0 => {
                // A length of 0 means the rest of the file.
                let length = if length == 0 {
                    budget.len().checked_sub(start)?
                } else {
                    length
                };
                budget.read_at(r, start, length)?
            }
            1 => {
                let from = usize::try_from(start).ok()?;
                let to = from.checked_add(usize::try_from(length).ok()?)?;
                idat.get(from..to)?.to_vec()
            }
            _ => return None,
        };
        if (bytes.len() + part.len()) as u64 > MAX_BLOCK {
            return None;
        }
        bytes.extend_from_slice(&part);
    }
    Some(bytes)
}

/// The text up to a NUL, and what follows it.
fn cstr(data: &[u8]) -> Option<(&[u8], &[u8])> {
    let n = data.iter().position(|b| *b == 0)?;
    Some((&data[..n], &data[n + 1..]))
}

/// `iinf`: a full box with the number of entries, then one `infe` box each (versions 2 and 3).
fn parse_iinf(data: &[u8]) -> Vec<Item> {
    let (header, version) = (4, data.first().copied().unwrap_or(0));
    let skip = header + if version == 0 { 2 } else { 4 };
    let Some(rest) = data.get(skip..) else {
        return Vec::new();
    };
    mem_boxes(rest)
        .into_iter()
        .filter(|(kind, _)| kind == b"infe")
        .filter_map(|(_, infe)| parse_infe(infe))
        .collect()
}

fn parse_infe(data: &[u8]) -> Option<Item> {
    let (id, kind_at) = match data.first()? {
        2 => (u32::from(be16(data.get(4..)?)?), 8),
        3 => (be32(data.get(4..)?)?, 10),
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

/// `iloc`, versions 0 to 2. What was read before a damaged entry is kept.
fn parse_iloc(data: &[u8]) -> HashMap<u32, Location> {
    let mut found = HashMap::new();
    let version = data.first().copied().unwrap_or(0);
    let mut f = Fields { data, pos: 4 };
    let (Some(sizes), Some(more)) = (f.uint(1), f.uint(1)) else {
        return found;
    };
    let (offset_size, length_size) = ((sizes >> 4) as usize, (sizes & 15) as usize);
    let base_size = (more >> 4) as usize;
    let index_size = if version >= 1 {
        (more & 15) as usize
    } else {
        0
    };
    let count = if version < 2 { f.uint(2) } else { f.uint(4) };
    for _ in 0..count.unwrap_or(0).min(MAX_ITEMS as u64) {
        let Some(location) = parse_location(
            &mut f,
            version,
            base_size,
            index_size,
            (offset_size, length_size),
        ) else {
            break;
        };
        found.insert(location.0, location.1);
    }
    found
}

fn parse_location(
    f: &mut Fields<'_>,
    version: u8,
    base_size: usize,
    index_size: usize,
    (offset_size, length_size): (usize, usize),
) -> Option<(u32, Location)> {
    let id = f.uint(if version < 2 { 2 } else { 4 })? as u32;
    let method = if version >= 1 {
        f.uint(2)? as u16 & 15
    } else {
        0
    };
    f.uint(2)?; // data reference index
    let base = f.uint(base_size)?;
    let count = f.uint(2)? as u16;
    let mut extents = Vec::new();
    for _ in 0..count {
        f.uint(index_size)?;
        let offset = f.uint(offset_size)?;
        let length = f.uint(length_size)?;
        if extents.len() < usize::from(MAX_EXTENTS) {
            extents.push((offset, length));
        }
    }
    // An item in more pieces than that is none of the two we read.
    if count > MAX_EXTENTS {
        extents.clear();
    }
    Some((
        id,
        Location {
            method,
            base,
            extents,
        },
    ))
}
