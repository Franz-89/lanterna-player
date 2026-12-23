//! PNG: the `eXIf` chunk and the `iTXt` chunk that holds XMP.

use std::io::{Read, Seek};

use flate2::read::ZlibDecoder;

use super::Blocks;
use crate::common::binary::bytes::be32;
use crate::image::meta::io::{Budget, MAX_BLOCK};

const XMP_KEYWORD: &[u8] = b"XML:com.adobe.xmp\0";
/// Chunk header (length and type) and the CRC that ends a chunk.
const HEADER: u64 = 8;
const CRC: u64 = 4;
/// Picture data chunks that do not count as items (a file of 800 MB in chunks of 8 KB).
const MAX_DATA_CHUNKS: u32 = 100_000;

pub(in crate::image::meta) fn read<R: Read + Seek>(
    r: &mut R,
    budget: &mut Budget,
    out: &mut Blocks,
) {
    let mut pos = 8;
    let mut data_chunks = 0u32;
    while budget.item() {
        let Some(head) = budget.read_at(r, pos, HEADER) else {
            break;
        };
        let Some(len) = be32(&head, 0).map(u64::from) else {
            break;
        };
        let data = pos + HEADER;
        match &head[4..8] {
            b"IEND" => break,
            // Picture data comes in many chunks: they must not use up the item budget before a
            // metadata chunk that follows the data.
            b"IDAT" => {
                data_chunks += 1;
                if data_chunks <= MAX_DATA_CHUNKS {
                    budget.uncount_item();
                }
            }
            b"IHDR" => {
                if let Some(size) = budget.read_at(r, data, 8.min(len)) {
                    out.size = be32(&size, 0)
                        .zip(be32(&size, 4))
                        .filter(|&(w, h)| w > 0 && h > 0);
                }
            }
            b"eXIf" => {
                if let Some(bytes) = budget.read_at(r, data, len) {
                    out.set_exif(bytes);
                }
            }
            b"iTXt" => {
                if let Some(xmp) = xmp_text(r, budget, data, len) {
                    out.xmp.push(xmp);
                }
            }
            _ => {}
        }
        pos = data + len + CRC;
    }
}

/// The text of an `iTXt` chunk of `len` bytes at `at` when its keyword is the XMP one: keyword,
/// compression flag and method, language and translated keyword (both ended by a NUL), text.
fn xmp_text<R: Read + Seek>(r: &mut R, budget: &mut Budget, at: u64, len: u64) -> Option<Vec<u8>> {
    if len <= XMP_KEYWORD.len() as u64 {
        return None;
    }
    let key = budget.read_at(r, at, XMP_KEYWORD.len() as u64)?;
    if key != XMP_KEYWORD {
        return None;
    }
    let chunk = budget.read_at(r, at, len)?;
    let rest = &chunk[XMP_KEYWORD.len()..];
    let (flag, rest) = (*rest.first()?, rest.get(2..)?);
    let skip = |data: &[u8]| {
        data.iter()
            .position(|b| *b == 0)
            .map(|n| data[n + 1..].to_vec())
    };
    let text = skip(&skip(rest)?)?;
    match flag {
        0 => Some(text),
        1 => {
            let mut inflated = Vec::new();
            ZlibDecoder::new(text.as_slice())
                .take(MAX_BLOCK + 1)
                .read_to_end(&mut inflated)
                .ok()?;
            (inflated.len() as u64 <= MAX_BLOCK).then_some(inflated)
        }
        _ => None,
    }
}
