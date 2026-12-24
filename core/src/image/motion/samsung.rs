//! Samsung's motion photos: a JPEG that ends with the Samsung Extended Format trailer. Its
//! directory (`SEFH`) lists blocks that lie before it, each with a name; the one called
//! `MotionPhoto_Data` holds the clip.

use std::io::{Read, Seek};

use super::Budget;
use crate::common::binary::bytes::le32 as le32_at;

const MOTION_BLOCK: &[u8] = b"MotionPhoto_Data";
/// Entries and name bytes read: a real trailer lists a handful.
const MAX_ENTRIES: u64 = 64;
const MAX_NAME: u64 = 64;
/// Bytes of the end of the file: the length of the directory, and `SEFT`.
const TAIL: u64 = 8;
/// Bytes of a block before its name's text: two reserved, the type, the length of the name.
const BLOCK_HEAD: u64 = 8;

fn le32(b: &[u8]) -> Option<u64> {
    le32_at(b, 0).map(u64::from)
}

/// `(offset, len)` of the clip behind the trailer of the file `r`.
pub(super) fn find<R: Read + Seek>(r: &mut R, budget: &mut Budget) -> Option<(u64, u64)> {
    let tail = budget.read_at(r, budget.len().checked_sub(TAIL)?, TAIL)?;
    if &tail[4..] != b"SEFT" {
        return None;
    }
    let directory = budget.len().checked_sub(TAIL)?.checked_sub(le32(&tail)?)?;
    let head = budget.read_at(r, directory, 12)?;
    let count = le32(&head[8..])?;
    if &head[..4] != b"SEFH" || count > MAX_ENTRIES {
        return None;
    }
    let entries = budget.read_at(r, directory + 12, count * 12)?;
    entries.as_chunks::<12>().0.iter().find_map(|entry| {
        // Two reserved bytes and the type, then how far before the directory the block starts, and
        // how long it is.
        let (back, size) = (le32(&entry[4..])?, le32(&entry[8..])?);
        let start = directory.checked_sub(back)?;
        let block = budget.read_at(r, start, BLOCK_HEAD)?;
        let name = le32(&block[4..])?;
        if name > MAX_NAME || size < BLOCK_HEAD + name || start + size > directory {
            return None;
        }
        let text = budget.read_at(r, start + BLOCK_HEAD, name)?;
        (text == MOTION_BLOCK).then_some((start + BLOCK_HEAD + name, size - BLOCK_HEAD - name))
    })
}
