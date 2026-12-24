//! Readers of binary containers shared by images, video and casting: byte order helpers and the ISO
//! base media box walker (MP4, MOV, HEIF, AVIF, JPEG XL, CR3).
//!
//! These read files that may be damaged or made to cause harm, so every walk has an explicit limit
//! (boxes, header reads, bytes per read) and every length is checked against the file.

use std::io::{Read, Seek, SeekFrom};

pub(crate) mod bmff;
pub(crate) mod bytes;
pub(crate) mod ebml;
pub(crate) mod jpeg;

/// Reads exactly `n` bytes at `pos`, `None` when they are not all inside the file (`len` bytes).
pub(crate) fn read_at<R: Read + Seek>(r: &mut R, pos: u64, n: u64, len: u64) -> Option<Vec<u8>> {
    if pos.checked_add(n)? > len {
        return None;
    }
    r.seek(SeekFrom::Start(pos)).ok()?;
    let mut buf = vec![0u8; usize::try_from(n).ok()?];
    r.read_exact(&mut buf).ok()?;
    Some(buf)
}

#[cfg(test)]
mod tests;
