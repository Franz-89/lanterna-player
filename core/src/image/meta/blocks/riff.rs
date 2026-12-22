//! WebP: the `EXIF` and `XMP ` chunks of the RIFF file.

use std::io::{Read, Seek};

use super::Blocks;
use crate::image::meta::io::Budget;

/// Chunk header: type and little-endian length.
const HEADER: u64 = 8;

pub(in crate::image::meta) fn read_webp<R: Read + Seek>(
    r: &mut R,
    budget: &mut Budget,
    out: &mut Blocks,
) {
    let mut pos = 12;
    while budget.item() {
        let Some(head) = budget.read_at(r, pos, HEADER) else {
            break;
        };
        let len = u64::from(u32::from_le_bytes([head[4], head[5], head[6], head[7]]));
        let data = pos + HEADER;
        match &head[..4] {
            b"EXIF" => {
                if let Some(bytes) = budget.read_at(r, data, len) {
                    out.set_exif(bytes);
                }
            }
            b"XMP " => {
                if let Some(bytes) = budget.read_at(r, data, len) {
                    out.xmp.push(bytes);
                }
            }
            _ => {}
        }
        // Chunks are padded to an even length.
        pos = data + len + (len & 1);
    }
}
