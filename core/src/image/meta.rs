//! What an image file says about itself: its EXIF and its XMP packets, read without decoding it.

use std::fs::File;
use std::io::{Cursor, Read, Seek};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use blocks::{Data, read_blocks};
pub(crate) use io::Budget;

mod apple;
mod blocks;
mod exif;
mod io;
#[cfg(test)]
mod tests;

use exif::Root;
pub use exif::{Exif, Taken};

/// The TIFF payload of the first EXIF block of `path` that is a block of its own: a JPEG, PNG, WebP
/// or HEIF file's, not a TIFF or camera file, whose EXIF is the file itself. Bounded like [`read`];
/// `None` when there is none or the file cannot be read.
pub(crate) fn read_exif_tiff(path: &Path) -> Option<Vec<u8>> {
    catch_unwind(AssertUnwindSafe(|| {
        let mut file = File::open(path).ok()?;
        let mut budget = Budget::new(file.metadata().ok()?.len());
        let found = read_blocks(&mut file, &mut budget);
        found.exif.into_iter().find_map(|block| match block.data {
            Data::Bytes(bytes) if block.root == Root::Tiff => Some(bytes),
            _ => None,
        })
    }))
    .unwrap_or_default()
}

/// The shooting data of a picture as a TIFF block of its own.
pub(crate) struct Shooting {
    pub(crate) block: Vec<u8>,
    /// A text of the user (comment, description, artist, copyright) is not in the block.
    pub(crate) text_left_out: bool,
}

/// The shooting data of the picture of `path` as a TIFF block of its own, for a file whose EXIF is
/// the file itself or lies in a box: a TIFF or camera file, JPEG XL, JPEG XR, JPEG 2000. Camera,
/// moment, exposure and place are copied from an allow-list, with no maker note and no thumbnail;
/// orientation says 1. Bounded like [`read`]; `None` when there is nothing or the file cannot be read.
pub(crate) fn read_shooting(path: &Path) -> Option<Shooting> {
    catch_unwind(AssertUnwindSafe(|| {
        let mut file = File::open(path).ok()?;
        let mut budget = Budget::new(file.metadata().ok()?.len());
        let found = read_blocks(&mut file, &mut budget);
        exif::shooting_block(&mut file, &mut budget, &found.exif).map(|(block, text_left_out)| {
            Shooting {
                block,
                text_left_out,
            }
        })
    }))
    .unwrap_or_default()
}

/// The block of [`read_shooting`] alone.
#[cfg(test)]
pub(crate) fn read_shooting_tiff(path: &Path) -> Option<Vec<u8>> {
    read_shooting(path).map(|s| s.block)
}

/// The metadata of one image file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImageMeta {
    pub exif: Exif,
    /// Every XMP packet of the file as text, in file order (a file with extended XMP has two).
    pub xmp: Vec<String>,
    /// The size of the picture in pixels, when the file's header gives it cheaply (JPEG and PNG).
    pub size: Option<(u32, u32)>,
    /// The identifier an iPhone writes in its photos and in the clip of their Live Photo (the
    /// MakerNote tag 0x0011).
    pub content_id: Option<String>,
    /// How many times brighter an iPhone's HDR gain map makes the picture at most, from the
    /// numbers of its MakerNote (at least 1).
    pub apple_headroom: Option<f64>,
}

/// Reads the metadata of `path`. Never fails and never panics: a file that cannot be read, has
/// none, or is damaged gives what was read before the damage. Every read is bounded (16 MiB a
/// block, 64 MiB and 4096 boxes, chunks or markers in all).
pub fn read(path: &Path) -> ImageMeta {
    catch_unwind(AssertUnwindSafe(|| read_file(path))).unwrap_or_default()
}

fn read_file(path: &Path) -> ImageMeta {
    let mut meta = ImageMeta::default();
    let Ok(mut file) = File::open(path) else {
        return meta;
    };
    let Ok(len) = file.metadata().map(|m| m.len()) else {
        return meta;
    };
    let mut budget = Budget::new(len);
    let found = read_blocks(&mut file, &mut budget);
    meta.size = found.size;
    let mut packets = found.xmp;
    for block in found.exif {
        let parsed = match block.data {
            Data::File { start, len } => {
                exif::parse(&mut file, &mut budget, start, len, block.root)
            }
            // Already counted when it was read: a budget of its own bounds the parse.
            Data::Bytes(bytes) => {
                let size = bytes.len() as u64;
                exif::parse(
                    &mut Cursor::new(bytes),
                    &mut Budget::new(size),
                    0,
                    size,
                    block.root,
                )
            }
        };
        if let Some(parsed) = parsed {
            meta.exif.fill_from(parsed.exif);
            if meta.content_id.is_none() {
                meta.content_id = parsed.content_id;
            }
            if meta.apple_headroom.is_none() {
                meta.apple_headroom = parsed.apple_headroom;
            }
            packets.extend(parsed.xmp);
        }
    }
    meta.xmp = xmp_texts(&packets);
    meta
}

fn xmp_texts(packets: &[Vec<u8>]) -> Vec<String> {
    packets
        .iter()
        .map(|p| {
            String::from_utf8_lossy(p)
                .trim_matches(|c: char| c.is_whitespace() || c == '\0')
                .to_owned()
        })
        .filter(|text| !text.is_empty())
        .collect()
}

/// What the HDR code reads from one JPEG of a file, the primary one or a picture inside it.
#[derive(Debug, Default)]
pub(crate) struct JpegParts {
    pub(crate) xmp: Vec<String>,
    /// The payloads of the APP2 segments that hold the index of pictures (`MPF`), a colour profile
    /// chunk or ISO 21496-1 metadata, each with where it starts in the file.
    pub(crate) app2: Vec<(u64, Vec<u8>)>,
}

/// The XMP packets and the APP2 segments of interest of the JPEG that starts at byte `base` of
/// `r`, inside the limits of `budget`. Never panics on a damaged file; gives what came before.
pub(crate) fn read_jpeg_parts<R: Read + Seek>(
    r: &mut R,
    budget: &mut Budget,
    base: u64,
) -> JpegParts {
    let mut blocks = blocks::Blocks::default();
    blocks::read_jpeg(r, budget, base, &mut blocks);
    JpegParts {
        xmp: xmp_texts(&blocks.xmp),
        app2: blocks.app2,
    }
}
