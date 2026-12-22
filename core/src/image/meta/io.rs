//! Bounded reads shared by the block readers and the EXIF reader.

use std::io::{Read, Seek, SeekFrom};

/// Largest block (EXIF, XMP, box) read into memory.
pub(super) const MAX_BLOCK: u64 = 16 * 1024 * 1024;
/// Most bytes read by one call of [`super::read`], whatever the file holds.
pub(super) const MAX_TOTAL: u64 = 64 * 1024 * 1024;
/// Most boxes, chunks or markers walked by one call.
pub(super) const MAX_ITEMS: usize = 4096;

/// What one read of a file may still cost: bytes read, items walked, and the length of the file
/// (a length field larger than the file is a lie, so nothing is allocated for it).
pub(crate) struct Budget {
    bytes_left: u64,
    items_left: usize,
    len: u64,
}

impl Budget {
    pub(crate) fn new(len: u64) -> Self {
        Self {
            bytes_left: MAX_TOTAL,
            items_left: MAX_ITEMS,
            len,
        }
    }

    pub(crate) fn len(&self) -> u64 {
        self.len
    }

    /// Counts one box, chunk or marker; false once there were too many.
    pub(crate) fn item(&mut self) -> bool {
        if self.items_left == 0 {
            return false;
        }
        self.items_left -= 1;
        true
    }

    /// Takes back the count of the last item: a run of equal chunks (the picture data of a PNG)
    /// is one item, and the bytes of its headers are still charged.
    pub(crate) fn uncount_item(&mut self) {
        self.items_left = (self.items_left + 1).min(MAX_ITEMS);
    }

    /// Reads `n` bytes at `pos`, or `None` when they would pass the end of the file or a limit.
    pub(crate) fn read_at<R: Read + Seek>(
        &mut self,
        r: &mut R,
        pos: u64,
        n: u64,
    ) -> Option<Vec<u8>> {
        if n > MAX_BLOCK || n > self.bytes_left || pos.checked_add(n)? > self.len {
            return None;
        }
        r.seek(SeekFrom::Start(pos)).ok()?;
        let mut buf = vec![0u8; usize::try_from(n).ok()?];
        r.read_exact(&mut buf).ok()?;
        self.bytes_left -= n;
        Some(buf)
    }
}

pub(super) fn be16(b: &[u8]) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(..2)?.try_into().ok()?))
}

pub(super) fn be32(b: &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(..4)?.try_into().ok()?))
}

pub(super) fn be64(b: &[u8]) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(..8)?.try_into().ok()?))
}
