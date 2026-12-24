//! Pictures, EXIF blocks and files the tests of saving share.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::image::edit::{PixelBuf, Samples};

pub(super) const UUID: &[u8; 37] = b"0123456789ABCDEF0123456789ABCDEF0123\0";

pub(super) fn running() -> AtomicBool {
    AtomicBool::new(false)
}

/// A picture that tells every pixel from its neighbours and has no symmetry.
pub(super) fn gradient(width: u32, height: u32) -> PixelBuf {
    let data = (0..height)
        .flat_map(|y| {
            (0..width).flat_map(move |x| {
                [
                    (x * 255 / width.max(1)) as u8,
                    (y * 255 / height.max(1)) as u8,
                    ((x + y) * 255 / (width + height).max(1)) as u8,
                ]
            })
        })
        .collect();
    PixelBuf::new(width, height, 3, Samples::Eight(data)).unwrap()
}

/// Which maker note the EXIF fixture has.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Maker {
    Plain,
    Apple,
}

/// What the EXIF fixture holds.
#[derive(Clone, Copy)]
pub(super) struct Fixture {
    pub(super) big: bool,
    pub(super) orientation: u16,
    pub(super) maker: Maker,
    pub(super) thumbnail: bool,
    /// The size the original says.
    pub(super) size: (u32, u32),
}

impl Default for Fixture {
    fn default() -> Self {
        Self {
            big: true,
            orientation: 6,
            maker: Maker::Plain,
            thumbnail: true,
            size: (4000, 3000),
        }
    }
}

/// How long the thumbnail of the fixture is: its bytes are the last of the block.
pub(super) const THUMBNAIL_LEN: usize = 1000;

struct Out {
    big: bool,
    bytes: Vec<u8>,
}

enum Value {
    Short(u16),
    Long(u32),
    Bytes(Vec<u8>),
}

impl Out {
    fn u16(&mut self, v: u16) {
        self.bytes.extend(if self.big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        });
    }

    fn u32(&mut self, v: u32) {
        self.bytes.extend(if self.big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        });
    }

    fn entry(&mut self, tag: u16, kind: u16, count: u32, value: Value) {
        self.u16(tag);
        self.u16(kind);
        self.u32(count);
        match value {
            Value::Short(v) => {
                self.u16(v);
                self.u16(0);
            }
            Value::Long(v) => self.u32(v),
            Value::Bytes(b) => {
                self.bytes.extend_from_slice(&b);
                self.bytes.extend(std::iter::repeat_n(0, 4 - b.len()));
            }
        }
    }
}

fn apple_note(big: bool) -> Vec<u8> {
    let mut o = Out {
        big,
        bytes: Vec::new(),
    };
    o.bytes.extend_from_slice(b"Apple iOS\0\0\x01");
    o.bytes.extend_from_slice(if big { b"MM" } else { b"II" });
    // Three entries: a number before the identifier, the identifier, a number after it.
    o.u16(3);
    o.entry(0x0001, 3, 1, Value::Short(7));
    o.entry(0x0011, 2, 37, Value::Long(14 + 2 + 36 + 4));
    o.entry(0x0003, 3, 1, Value::Short(9));
    o.u32(0);
    o.bytes.extend_from_slice(UUID);
    o.bytes
}

/// A TIFF payload of EXIF: IFD0 (make, orientation, size, pointers), the EXIF IFD (date, maker
/// note, pixel size), GPS, and IFD1 with a thumbnail that ends the block.
pub(super) fn exif(f: Fixture) -> Vec<u8> {
    let note = match f.maker {
        Maker::Apple => apple_note(f.big),
        Maker::Plain => vec![0x5A; 40],
    };
    let ifd0_at = 8usize;
    let ifd0_len = 2 + 6 * 12 + 4;
    let exif_at = ifd0_at + ifd0_len;
    let exif_len = 2 + 4 * 12 + 4;
    let gps_at = exif_at + exif_len;
    let gps_len = 2 + 4 * 12 + 4;
    let ifd1_at = gps_at + gps_len;
    let ifd1_len = 2 + 3 * 12 + 4;
    let data_at = ifd1_at + ifd1_len;
    let make = b"Acme\0".to_vec();
    let date = b"2024:05:06 07:08:09\0".to_vec();
    let latitude = [45u32, 1, 30, 1, 0, 1]
        .into_iter()
        .flat_map(|v| {
            if f.big {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            }
        })
        .collect::<Vec<u8>>();
    let longitude = latitude.clone();
    let make_at = data_at;
    let date_at = make_at + make.len();
    let note_at = date_at + date.len();
    let gps_value_at = note_at + note.len();
    let longitude_at = gps_value_at + latitude.len();
    let thumbnail_at = longitude_at + longitude.len();
    let mut o = Out {
        big: f.big,
        bytes: Vec::new(),
    };
    o.bytes.extend_from_slice(if f.big { b"MM" } else { b"II" });
    o.u16(42);
    o.u32(ifd0_at as u32);
    o.u16(6);
    o.entry(0x0100, 4, 1, Value::Long(f.size.0));
    o.entry(0x0101, 4, 1, Value::Long(f.size.1));
    o.entry(0x010F, 2, make.len() as u32, Value::Long(make_at as u32));
    o.entry(0x0112, 3, 1, Value::Short(f.orientation));
    o.entry(0x8769, 4, 1, Value::Long(exif_at as u32));
    o.entry(0x8825, 4, 1, Value::Long(gps_at as u32));
    o.u32(if f.thumbnail { ifd1_at as u32 } else { 0 });
    o.u16(4);
    o.entry(0x9003, 2, date.len() as u32, Value::Long(date_at as u32));
    o.entry(0x927C, 7, note.len() as u32, Value::Long(note_at as u32));
    o.entry(0xA002, 4, 1, Value::Long(f.size.0));
    o.entry(0xA003, 4, 1, Value::Long(f.size.1));
    o.u32(0);
    o.u16(4);
    o.entry(0x0001, 2, 2, Value::Bytes(b"N\0".to_vec()));
    o.entry(0x0002, 5, 3, Value::Long(gps_value_at as u32));
    o.entry(0x0003, 2, 2, Value::Bytes(b"E\0".to_vec()));
    o.entry(0x0004, 5, 3, Value::Long(longitude_at as u32));
    o.u32(0);
    o.u16(3);
    o.entry(0x0103, 3, 1, Value::Short(6));
    o.entry(0x0201, 4, 1, Value::Long(thumbnail_at as u32));
    o.entry(0x0202, 4, 1, Value::Long(THUMBNAIL_LEN as u32));
    o.u32(0);
    assert_eq!(o.bytes.len(), data_at);
    for part in [&make, &date, &note, &latitude, &longitude] {
        o.bytes.extend_from_slice(part);
    }
    if f.thumbnail {
        o.bytes.extend(std::iter::repeat_n(0xAB, THUMBNAIL_LEN));
    }
    o.bytes
}

/// A new, empty folder.
pub(super) fn folder() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

/// The names of the files in `dir`, sorted.
pub(super) fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// `dir/name` with `bytes` in it.
pub(super) fn file(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

/// A PNG of `pixels` at `path`, with no chunks beyond the colour description and the EXIF block.
pub fn encode_png(
    pixels: &PixelBuf,
    profile: &crate::image::save::profile::Profile,
    exif: Option<&[u8]>,
    path: &Path,
) -> crate::error::Result<()> {
    crate::image::save::png_out::encode_png(
        pixels,
        profile,
        exif,
        crate::image::convert::png_out::Ancillary::default(),
        path,
    )
}

/// The PNG `bytes` with every chunk called `name` moved to just before `IEND`.
pub(super) fn chunk_after_the_data(bytes: &[u8], name: &[u8; 4]) -> Vec<u8> {
    let mut head = bytes[..8].to_vec();
    let (mut moved, mut tail) = (Vec::new(), Vec::new());
    let mut at = 8;
    while at < bytes.len() {
        let len = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        let chunk = &bytes[at..at + 12 + len];
        match &chunk[4..8] {
            n if n == name => moved.extend_from_slice(chunk),
            b"IEND" => tail.extend_from_slice(chunk),
            _ => head.extend_from_slice(chunk),
        }
        at += 12 + len;
    }
    head.extend(moved);
    head.extend(tail);
    head
}
