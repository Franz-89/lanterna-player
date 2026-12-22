//! PNG: the `eXIf` chunk and the `iTXt` chunk that holds XMP.

use std::io::{Read, Seek};

use flate2::read::ZlibDecoder;

use super::Blocks;
use crate::image::meta::io::{Budget, MAX_BLOCK, be32};

const XMP_KEYWORD: &[u8] = b"XML:com.adobe.xmp\0";
/// Chunk header (length and type) and the CRC that ends a chunk.
const HEADER: u64 = 8;
const CRC: u64 = 4;

pub(in crate::image::meta) fn read<R: Read + Seek>(
    r: &mut R,
    budget: &mut Budget,
    out: &mut Blocks,
) {
    let mut pos = 8;
    while budget.item() {
        let Some(head) = budget.read_at(r, pos, HEADER) else {
            break;
        };
        let Some(len) = be32(&head).map(u64::from) else {
            break;
        };
        let data = pos + HEADER;
        match &head[4..8] {
            b"IEND" => break,
            b"IHDR" => {
                if let Some(size) = budget.read_at(r, data, 8.min(len)) {
                    out.size = be32(&size)
                        .zip(size.get(4..).and_then(be32))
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
