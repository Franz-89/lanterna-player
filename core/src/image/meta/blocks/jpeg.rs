//! JPEG: the APP1 segments before the scan.

use std::collections::BTreeMap;
use std::io::{Read, Seek};

use super::Blocks;
use crate::image::meta::io::{Budget, MAX_BLOCK, be16, be32};

const EXIF_HEADER: &[u8] = b"Exif\0\0";
const XMP_HEADER: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
/// The names of the APP2 segments kept: the index of the pictures of the file (MPF), the colour
/// profile (in chunks) and the gain map metadata of ISO 21496-1.
const APP2_NAMES: [&[u8]; 3] = [b"MPF\0", b"ICC_PROFILE\0", b"urn:iso:std:iso:ts:21496:-1\0"];
const XMP_EXTENSION_HEADER: &[u8] = b"http://ns.adobe.com/xmp/extension/\0";
/// The extension header is followed by a 32 character GUID, the length of the whole extended
/// packet and the offset of this part in it.
const GUID_LEN: usize = 32;
/// Different extended packets kept apart (a file has one).
const MAX_GUIDS: usize = 4;

type Guid = [u8; GUID_LEN];

/// One packet being put together from its parts.
struct Extended {
    total: u32,
    parts: BTreeMap<u32, Vec<u8>>,
    /// Two parts disagreed on the length, or one is missing: the packet is unusable.
    damaged: bool,
}

/// Reads the segments of the JPEG that starts at `base`, up to the scan.
pub(in crate::image::meta) fn read<R: Read + Seek>(
    r: &mut R,
    budget: &mut Budget,
    base: u64,
    out: &mut Blocks,
) {
    let mut pos = base + 2;
    let mut extended: BTreeMap<Guid, Extended> = BTreeMap::new();
    while budget.item() {
        let Some(head) = budget.read_at(r, pos, 4) else {
            break;
        };
        if head[0] != 0xFF {
            break;
        }
        match head[1] {
            // Fill byte before the marker.
            0xFF => {
                pos += 1;
                continue;
            }
            // Markers without a length: TEM, RSTn, SOI.
            0x01 | 0xD0..=0xD8 => {
                pos += 2;
                continue;
            }
            // Stuffed byte, end of image, start of scan.
            0x00 | 0xD9 | 0xDA => break,
            _ => {}
        }
        let Some(segment) = be16(&head[2..]).filter(|n| *n >= 2) else {
            break;
        };
        let payload = u64::from(segment) - 2;
        // A start of frame (not the table or arithmetic-conditioning markers that sit among them):
        // precision, then height and width. The size of an embedded JPEG is not the file's.
        if base == 0
            && out.size.is_none()
            && matches!(head[1], 0xC0..=0xCF)
            && !matches!(head[1], 0xC4 | 0xC8 | 0xCC)
            && let Some(frame) = budget.read_at(r, pos + 4, 5.min(payload))
            && let (Some(h), Some(w)) =
                (frame.get(1..).and_then(be16), frame.get(3..).and_then(be16))
        {
            out.size = Some((u32::from(w), u32::from(h))).filter(|&(w, h)| w > 0 && h > 0);
        }
        if head[1] == 0xE1
            && let Some(data) = budget.read_at(r, pos + 4, payload)
        {
            take_app1(data, out, &mut extended);
        }
        if head[1] == 0xE2
            && let Some(data) = budget.read_at(r, pos + 4, payload)
            && APP2_NAMES.iter().any(|name| data.starts_with(name))
        {
            out.app2.push((pos + 4, data));
        }
        pos += 2 + u64::from(segment);
    }
    for (_, packet) in extended {
        if let Some(bytes) = assemble(packet) {
            out.xmp.push(bytes);
        }
    }
}

fn take_app1(data: Vec<u8>, out: &mut Blocks, extended: &mut BTreeMap<Guid, Extended>) {
    if let Some(tiff) = data.strip_prefix(EXIF_HEADER) {
        out.set_exif(tiff.to_vec());
    } else if let Some(xmp) = data.strip_prefix(XMP_HEADER) {
        out.xmp.push(xmp.to_vec());
    } else if let Some(rest) = data.strip_prefix(XMP_EXTENSION_HEADER)
        && let Some(guid) = rest.get(..GUID_LEN)
        && let (Some(total), Some(offset)) = (
            rest.get(GUID_LEN..).and_then(be32),
            rest.get(GUID_LEN + 4..).and_then(be32),
        )
    {
        let guid: Guid = guid.try_into().expect("slice of GUID_LEN bytes");
        if !extended.contains_key(&guid) && extended.len() >= MAX_GUIDS {
            return;
        }
        let packet = extended.entry(guid).or_insert(Extended {
            total,
            parts: BTreeMap::new(),
            damaged: false,
        });
        packet.damaged |= packet.total != total;
        packet.parts.insert(offset, rest[GUID_LEN + 8..].to_vec());
    }
}

/// The packet when its parts follow each other from 0 to the announced length, else nothing: a
/// packet with a hole is no XML.
fn assemble(packet: Extended) -> Option<Vec<u8>> {
    if packet.damaged || u64::from(packet.total) > MAX_BLOCK {
        return None;
    }
    let mut bytes = Vec::with_capacity(packet.total as usize);
    for (offset, part) in packet.parts {
        if offset as usize != bytes.len() {
            return None;
        }
        bytes.extend_from_slice(&part);
        if bytes.len() > packet.total as usize {
            return None;
        }
    }
    (bytes.len() == packet.total as usize).then_some(bytes)
}
