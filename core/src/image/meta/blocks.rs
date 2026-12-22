//! Finds the EXIF and XMP blocks of an image file without decoding it. Every container is walked
//! with seeks over its payloads, inside the limits of [`Budget`].

use std::io::{Read, Seek};

use super::exif::Root;
use super::io::{Budget, be32};

mod bmff;
mod jpeg;
mod png;
mod riff;

/// Where the bytes of a TIFF payload are.
#[derive(Debug, PartialEq)]
pub(super) enum Data {
    /// Read into memory.
    Bytes(Vec<u8>),
    /// Part of the file itself (a TIFF file is its own EXIF block): read where it lies.
    File { start: u64, len: u64 },
}

/// A TIFF payload with the kind of its first IFD.
#[derive(Debug, PartialEq)]
pub(super) struct ExifBlock {
    pub(super) root: Root,
    pub(super) data: Data,
}

/// What a file holds, undecoded.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Blocks {
    /// One block, except for a Canon CR3 that keeps its IFDs apart.
    pub(super) exif: Vec<ExifBlock>,
    /// Every XMP packet, in file order.
    pub(super) xmp: Vec<Vec<u8>>,
    /// The size of the picture in pixels, where the container's header says it (JPEG and PNG).
    pub(super) size: Option<(u32, u32)>,
    /// The APP2 segments of a JPEG that are named for something the HDR code reads (the index of
    /// its pictures, the colour profile, the gain map's own numbers): where each payload starts in
    /// the file, and the payload.
    pub(super) app2: Vec<(u64, Vec<u8>)>,
}

impl Blocks {
    pub(super) fn push_exif(&mut self, root: Root, bytes: Vec<u8>) {
        self.exif.push(ExifBlock {
            root,
            data: Data::Bytes(bytes),
        });
    }

    /// The EXIF of a JPEG, a PNG or a WebP: the first one found counts.
    pub(super) fn set_exif(&mut self, bytes: Vec<u8>) {
        if self.exif.is_empty() {
            self.push_exif(Root::Tiff, bytes);
        }
    }
}

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const JXL_SIGNATURE: &[u8] = b"\0\0\0\x0cJXL \r\n\x87\n";
const JP2_SIGNATURE: &[u8] = b"\0\0\0\x0cjP  \r\n\x87\n";
const RAF_SIGNATURE: &[u8] = b"FUJIFILMCCD-RAW";
/// Where a Fujifilm RAW file says where its JPEG is and how long.
const RAF_JPEG: usize = 84;

/// Reads the blocks of the file `r` (of the length `budget` was made with), whatever its kind.
/// A damaged file gives the blocks found before the damage.
pub(super) fn read_blocks<R: Read + Seek>(r: &mut R, budget: &mut Budget) -> Blocks {
    let mut out = Blocks::default();
    let len = budget.len();
    let Some(head) = budget.read_at(r, 0, len.min(96)) else {
        return out;
    };
    if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        jpeg::read(r, budget, 0, &mut out);
    } else if head.starts_with(PNG_SIGNATURE) {
        png::read(r, budget, &mut out);
    } else if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP") {
        riff::read_webp(r, budget, &mut out);
    } else if head.get(4..8) == Some(b"ftyp") {
        if head.get(8..12) == Some(b"crx ") {
            bmff::read_cr3(r, budget, &mut out);
        } else {
            bmff::read_heif(r, budget, &mut out);
        }
    } else if head.starts_with(JXL_SIGNATURE) {
        bmff::read_jxl(r, budget, &mut out);
    } else if head.starts_with(JP2_SIGNATURE) {
        bmff::read_jp2(r, budget, &mut out);
    } else if is_tiff_start(&head) {
        out.exif.push(ExifBlock {
            root: Root::Tiff,
            data: Data::File { start: 0, len },
        });
    } else if head.starts_with(RAF_SIGNATURE) {
        read_raf(r, budget, &head, &mut out);
    }
    out
}

/// Reads the segments of the JPEG that starts at byte `base` of `r` (a picture inside a file).
pub(super) fn read_jpeg<R: Read + Seek>(
    r: &mut R,
    budget: &mut Budget,
    base: u64,
    out: &mut Blocks,
) {
    jpeg::read(r, budget, base, out);
}

/// The headers of TIFF, of the Olympus (`IIRO`, `IIRS`, `MMOR`) and the Panasonic (`IIU\0`) files.
fn is_tiff_start(h: &[u8]) -> bool {
    h.starts_with(b"II\x2A\x00")
        || h.starts_with(b"MM\x00\x2A")
        || h.starts_with(b"IIRO")
        || h.starts_with(b"IIRS")
        || h.starts_with(b"MMOR")
        || h.starts_with(b"IIU\x00")
        // A JPEG XR file: TIFF-like, with its own number after the byte order.
        || h.starts_with(b"II\xBC\x01")
}

/// A Fujifilm RAW file keeps a JPEG whose offset and length are in its header.
fn read_raf<R: Read + Seek>(r: &mut R, budget: &mut Budget, head: &[u8], out: &mut Blocks) {
    let (Some(start), Some(len)) = (
        head.get(RAF_JPEG..).and_then(be32),
        head.get(RAF_JPEG + 4..).and_then(be32),
    ) else {
        return;
    };
    if u64::from(start) + u64::from(len) <= budget.len() {
        jpeg::read(r, budget, u64::from(start), out);
    }
}
