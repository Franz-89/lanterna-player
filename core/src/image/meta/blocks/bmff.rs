//! ISO base media files: the items of HEIF and AVIF, the boxes of JPEG XL and of Canon CR3.

use std::collections::HashMap;
use std::io::{Read, Seek};

use super::Blocks;
use crate::common::binary::bmff::{self, children};
use crate::common::binary::bytes::be32;
use crate::image::heif::items::{Location, parse_iinf, parse_iloc};
use crate::image::meta::exif::Root;
use crate::image::meta::io::{Budget, MAX_BLOCK, MAX_ITEMS};

/// The `uuid` box of a CR3 `moov` that holds the `CMT` boxes with the IFDs.
const CANON_UUID: &[u8] = b"\x85\xc0\xb6\x87\x82\x0f\x11\xe0\x81\x11\xf4\xce\x46\x2b\x6a\x48";
/// The `uuid` box of a CR3 that holds the XMP packet.
const XMP_UUID: &[u8] = b"\xbe\x7a\xcf\xcb\x97\xa9\x42\xe8\x9c\x71\x99\x94\x91\xe3\xaf\xac";

/// A box of the file: its type and where its payload lies.
struct BoxAt {
    kind: [u8; 4],
    data: u64,
    end: u64,
}

/// The boxes that follow each other in the file from `pos` to `end`. Each one is an item of the
/// budget.
fn file_boxes<R: Read + Seek>(r: &mut R, budget: &mut Budget, pos: u64, end: u64) -> Vec<BoxAt> {
    let mut steps = 0;
    let mut found = Vec::new();
    for h in children(r, pos, end, budget.len(), &mut steps, MAX_ITEMS) {
        if !budget.item() {
            break;
        }
        found.push(BoxAt {
            kind: h.kind,
            data: h.content(),
            end: h.end(),
        });
    }
    found
}

fn payload<R: Read + Seek>(r: &mut R, budget: &mut Budget, b: &BoxAt) -> Option<Vec<u8>> {
    budget.read_at(r, b.data, b.end - b.data)
}

/// The boxes that follow each other in `data`.
fn mem_boxes(data: &[u8]) -> Vec<([u8; 4], &[u8])> {
    bmff::mem_boxes(data, MAX_ITEMS)
}

/// The TIFF payload of an `Exif` item or box: a 4 byte offset (from its own end) and the data.
fn exif_of_item(data: &[u8]) -> Option<&[u8]> {
    let skip = usize::try_from(be32(data, 0)?).ok()?;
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
            b"iloc" => {
                let parsed = parse_iloc(data).locations.into_iter();
                locations = parsed.map(|l| (l.id, l)).collect();
            }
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
    for extent in &location.extents {
        let length = extent.length;
        let start = location.base.checked_add(extent.offset)?;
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
