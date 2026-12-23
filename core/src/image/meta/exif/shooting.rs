//! The shooting data of a picture as a small TIFF block of its own: what a camera file, a TIFF, a
//! JPEG XL, a JPEG XR or a JPEG 2000 file says about the camera, the moment and the place, copied
//! tag by tag from an allow-list. Nothing else comes along: no maker note, no strips, no
//! sub-images, no thumbnail, no pointer that leads elsewhere.
//!
//! The values of a file nobody vouches for are copied bounded and are never followed: a tag that is
//! not on the list, has an unknown type, an empty or a long value is left out.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Seek};

use super::{MAX_ENTRIES, Root, TAG_EXIF_IFD, TAG_GPS_IFD, Tiff, open, type_size};
use crate::common::binary::bytes::Endian;
use crate::image::meta::blocks::{Data, ExifBlock};
use crate::image::meta::io::Budget;

/// The tags of IFD0 that are copied: description, make, model, resolution, software, date, artist,
/// copyright.
const IFD0_TAGS: [u16; 10] = [
    0x010E, 0x010F, 0x0110, 0x011A, 0x011B, 0x0128, 0x0131, 0x0132, 0x013B, 0x8298,
];
/// The tags of the EXIF IFD that are copied: exposure, aperture, ISO, dates and offsets, metering,
/// flash, focal lengths, white balance, lens and the settings of the camera.
const EXIF_TAGS: [u16; 53] = [
    0x829A, 0x829D, 0x8822, 0x8827, 0x8830, 0x8831, 0x8832, 0x8833, 0x9000, 0x9003, 0x9004, 0x9010,
    0x9011, 0x9012, 0x9201, 0x9202, 0x9203, 0x9204, 0x9205, 0x9206, 0x9207, 0x9208, 0x9209, 0x920A,
    0x9290, 0x9291, 0x9292, 0xA001, 0xA217, 0xA300, 0xA301, 0xA401, 0xA402, 0xA403, 0xA404, 0xA405,
    0xA406, 0xA407, 0xA408, 0xA409, 0xA40A, 0xA40C, 0xA430, 0xA431, 0xA432, 0xA433, 0xA434, 0xA435,
    0x9214, 0xA20B, 0xA20E, 0xA20F, 0xA210,
];
/// The texts of IFD0 the user wrote: description, artist, copyright.
const IFD0_TEXTS: [u16; 3] = [0x010E, 0x013B, 0x8298];
/// The texts of the EXIF IFD the user wrote: the comment.
const EXIF_TEXTS: [u16; 1] = [0x9286];
/// The GPS tags are all copied: 0 (version) to 0x1F.
const GPS_LAST: u16 = 0x001F;
/// Longest value copied.
const MAX_COPIED: u64 = 1024;
const TAG_ORIENTATION: u16 = 0x0112;
const TAG_WIDTH: u16 = 0x0100;
const TAG_HEIGHT: u16 = 0x0101;
const TAG_PIXEL_X: u16 = 0xA002;
const TAG_PIXEL_Y: u16 = 0xA003;
const TYPE_SHORT: u16 = 3;
const TYPE_LONG: u16 = 4;

struct Value {
    kind: u16,
    count: u32,
    /// In little endian.
    bytes: Vec<u8>,
}

type Ifd = BTreeMap<u16, Value>;

/// `bytes` of a value of `kind`, which a file of the byte order `order` wrote, as little endian.
fn little_endian(kind: u16, mut bytes: Vec<u8>, order: Endian) -> Vec<u8> {
    if order == Endian::Big {
        let unit = match kind {
            3 | 8 => 2,
            4 | 9 | 11 | 13 | 5 | 10 | 12 => 4,
            _ => 1,
        };
        bytes.chunks_exact_mut(unit).for_each(<[u8]>::reverse);
    }
    bytes
}

/// The entries of the IFD at `at` that `allowed` lets through, put in `into` unless they are there.
fn copy_ifd<R: Read + Seek>(
    tiff: &mut Tiff<R>,
    at: u64,
    allowed: impl Fn(u16) -> bool,
    into: &mut Ifd,
) {
    let Some(entries) = tiff.ifd(at) else { return };
    for e in entries.iter().take(MAX_ENTRIES).filter(|e| allowed(e.tag)) {
        let Some(size) = type_size(e.kind).and_then(|s| s.checked_mul(u64::from(e.count))) else {
            continue;
        };
        if size == 0 || size > MAX_COPIED || into.contains_key(&e.tag) {
            continue;
        }
        if let Some(bytes) = tiff.value(e, MAX_COPIED) {
            into.insert(
                e.tag,
                Value {
                    kind: e.kind,
                    count: e.count,
                    bytes: little_endian(e.kind, bytes, tiff.order),
                },
            );
        }
    }
}

/// Whether the IFD at `at` has one of `texts` that is not in `copied`.
fn text_missing<R: Read + Seek>(tiff: &mut Tiff<R>, at: u64, texts: &[u16], copied: &Ifd) -> bool {
    tiff.ifd(at).is_some_and(|entries| {
        entries
            .iter()
            .any(|e| texts.contains(&e.tag) && !copied.contains_key(&e.tag))
    })
}

/// Reads the allowed tags of one TIFF payload into the three IFDs. `text_left_out` is set when a
/// text of the user was not copied.
fn collect<R: Read + Seek>(
    r: &mut R,
    budget: &mut Budget,
    (start, len): (u64, u64),
    root: Root,
    ifds: &mut [Ifd; 3],
    text_left_out: &mut bool,
) {
    let Some((mut tiff, first)) = open(r, budget, start, len) else {
        return;
    };
    let [ifd0, exif, gps] = ifds;
    match root {
        Root::Tiff | Root::Ifd0 => {
            let (mut exif_at, mut gps_at) = (None, None);
            if let Some(entries) = tiff.ifd(first) {
                for e in &entries {
                    match e.tag {
                        TAG_EXIF_IFD => exif_at = tiff.pointer(e),
                        TAG_GPS_IFD => gps_at = tiff.pointer(e),
                        _ => {}
                    }
                }
            }
            copy_ifd(&mut tiff, first, |t| IFD0_TAGS.contains(&t), ifd0);
            *text_left_out |= text_missing(&mut tiff, first, &IFD0_TEXTS, ifd0);
            if root == Root::Tiff {
                // The pointers are followed once, and never back to IFD0.
                if let Some(at) = exif_at.filter(|a| *a != first) {
                    copy_ifd(&mut tiff, at, |t| EXIF_TAGS.contains(&t), exif);
                    *text_left_out |= text_missing(&mut tiff, at, &EXIF_TEXTS, exif);
                }
                if let Some(at) = gps_at.filter(|a| *a != first && Some(*a) != exif_at) {
                    copy_ifd(&mut tiff, at, |t| t <= GPS_LAST, gps);
                }
            }
        }
        Root::Exif => {
            copy_ifd(&mut tiff, first, |t| EXIF_TAGS.contains(&t), exif);
            *text_left_out |= text_missing(&mut tiff, first, &EXIF_TEXTS, exif);
        }
        Root::Gps => copy_ifd(&mut tiff, first, |t| t <= GPS_LAST, gps),
    }
}

fn number(kind: u16, value: u32) -> Value {
    Value {
        kind,
        count: 1,
        bytes: if kind == TYPE_SHORT {
            (value as u16).to_le_bytes().to_vec()
        } else {
            value.to_le_bytes().to_vec()
        },
    }
}

/// The three IFDs as one little endian TIFF block: IFD0, then the EXIF and GPS IFDs it points to,
/// then the values that do not fit their entries.
fn serialize(mut ifd0: Ifd, exif: Ifd, gps: Ifd) -> Vec<u8> {
    let pointer = |tag: u16, ifd0: &mut Ifd| {
        ifd0.insert(tag, number(TYPE_LONG, 0));
    };
    if !exif.is_empty() {
        pointer(TAG_EXIF_IFD, &mut ifd0);
    }
    if !gps.is_empty() {
        pointer(TAG_GPS_IFD, &mut ifd0);
    }
    let size = |ifd: &Ifd| {
        if ifd.is_empty() {
            0
        } else {
            2 + ifd.len() * 12 + 4
        }
    };
    let exif_at = 8 + size(&ifd0);
    let gps_at = exif_at + size(&exif);
    let data_at = gps_at + size(&gps);
    if !exif.is_empty() {
        ifd0.insert(TAG_EXIF_IFD, number(TYPE_LONG, exif_at as u32));
    }
    if !gps.is_empty() {
        ifd0.insert(TAG_GPS_IFD, number(TYPE_LONG, gps_at as u32));
    }
    let mut out = b"II*\0\x08\0\0\0".to_vec();
    let mut data = Vec::new();
    for ifd in [&ifd0, &exif, &gps].into_iter().filter(|i| !i.is_empty()) {
        out.extend_from_slice(&(ifd.len() as u16).to_le_bytes());
        for (tag, v) in ifd {
            out.extend_from_slice(&tag.to_le_bytes());
            out.extend_from_slice(&v.kind.to_le_bytes());
            out.extend_from_slice(&v.count.to_le_bytes());
            if v.bytes.len() <= 4 {
                out.extend_from_slice(&v.bytes);
                out.resize(out.len() + 4 - v.bytes.len(), 0);
            } else {
                out.extend_from_slice(&((data_at + data.len()) as u32).to_le_bytes());
                data.extend_from_slice(&v.bytes);
                if data.len() % 2 == 1 {
                    data.push(0);
                }
            }
        }
        out.extend_from_slice(&[0; 4]);
    }
    out.extend_from_slice(&data);
    out
}

/// The shooting data of the EXIF `blocks` of a file read through `file`, as one TIFF block that says
/// orientation 1 and sizes of 0 (the saver puts the real ones in), and whether a text of the user
/// (comment, description, artist, copyright) was left out. `None` when there is nothing to carry.
pub(in crate::image::meta) fn build<R: Read + Seek>(
    file: &mut R,
    budget: &mut Budget,
    blocks: &[ExifBlock],
) -> Option<(Vec<u8>, bool)> {
    let mut ifds: [Ifd; 3] = Default::default();
    let mut text_left_out = false;
    for block in blocks {
        match &block.data {
            Data::File { start, len } => {
                collect(
                    file,
                    budget,
                    (*start, *len),
                    block.root,
                    &mut ifds,
                    &mut text_left_out,
                );
            }
            Data::Bytes(bytes) => {
                let len = bytes.len() as u64;
                collect(
                    &mut Cursor::new(bytes),
                    &mut Budget::new(len),
                    (0, len),
                    block.root,
                    &mut ifds,
                    &mut text_left_out,
                );
            }
        }
    }
    let [mut ifd0, mut exif, gps] = ifds;
    if ifd0.is_empty() && exif.is_empty() && gps.is_empty() {
        return None;
    }
    ifd0.insert(TAG_ORIENTATION, number(TYPE_SHORT, 1));
    ifd0.insert(TAG_WIDTH, number(TYPE_LONG, 0));
    ifd0.insert(TAG_HEIGHT, number(TYPE_LONG, 0));
    if !exif.is_empty() {
        exif.insert(TAG_PIXEL_X, number(TYPE_LONG, 0));
        exif.insert(TAG_PIXEL_Y, number(TYPE_LONG, 0));
    }
    Some((serialize(ifd0, exif, gps), text_left_out))
}
