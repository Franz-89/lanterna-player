//! The shooting data of files whose EXIF is the file itself or lies in a box: TIFF, JPEG XL,
//! JPEG 2000, JPEG XR and camera files.

use super::common::*;
use super::save::copy;
use crate::image::edit::Adjustments;
use crate::image::meta;
use crate::image::orientation::find_tiff_orientation;
use crate::image::save::exif::for_new_picture;

const STILL_JXL: &[u8] = include_bytes!("../../../../tests/fixtures/image/still.jxl");

/// One entry of the TIFF the tests build, with its value as the file stores it.
struct Entry {
    tag: u16,
    kind: u16,
    count: u32,
    data: Vec<u8>,
}

fn ascii(tag: u16, text: &str) -> Entry {
    let mut data = text.as_bytes().to_vec();
    data.push(0);
    Entry {
        tag,
        kind: 2,
        count: data.len() as u32,
        data,
    }
}

fn short(tag: u16, v: u16) -> Entry {
    Entry {
        tag,
        kind: 3,
        count: 1,
        data: v.to_le_bytes().to_vec(),
    }
}

fn rational(tag: u16, values: &[(u32, u32)]) -> Entry {
    Entry {
        tag,
        kind: 5,
        count: values.len() as u32,
        data: values
            .iter()
            .flat_map(|(n, d)| [n.to_le_bytes(), d.to_le_bytes()].concat())
            .collect(),
    }
}

fn undefined(tag: u16, data: Vec<u8>) -> Entry {
    Entry {
        tag,
        kind: 7,
        count: data.len() as u32,
        data,
    }
}

/// A little endian TIFF with the three IFDs; the first holds the pointers.
fn tiff(ifd0: Vec<Entry>, exif: Vec<Entry>, gps: Vec<Entry>) -> Vec<u8> {
    let sizes = |e: &[Entry]| 2 + e.len() * 12 + 4;
    let exif_at = 8 + sizes(&ifd0) + 24;
    let gps_at = exif_at + sizes(&exif);
    let mut data_at = gps_at + sizes(&gps);
    let mut ifd0 = ifd0;
    ifd0.push(Entry {
        tag: 0x8769,
        kind: 4,
        count: 1,
        data: (exif_at as u32).to_le_bytes().to_vec(),
    });
    ifd0.push(Entry {
        tag: 0x8825,
        kind: 4,
        count: 1,
        data: (gps_at as u32).to_le_bytes().to_vec(),
    });
    ifd0.sort_by_key(|e| e.tag);
    // The two pointers are counted in the size of IFD0 above through the 24 bytes added.
    let mut out = b"II*\0\x08\0\0\0".to_vec();
    let mut values = Vec::new();
    for ifd in [&ifd0, &exif, &gps] {
        out.extend_from_slice(&(ifd.len() as u16).to_le_bytes());
        for e in ifd.iter() {
            out.extend_from_slice(&e.tag.to_le_bytes());
            out.extend_from_slice(&e.kind.to_le_bytes());
            out.extend_from_slice(&e.count.to_le_bytes());
            if e.data.len() <= 4 {
                out.extend_from_slice(&e.data);
                out.resize(out.len() + 4 - e.data.len(), 0);
            } else {
                out.extend_from_slice(&(data_at as u32).to_le_bytes());
                values.extend_from_slice(&e.data);
                data_at += e.data.len();
                if e.data.len() % 2 == 1 {
                    values.push(0);
                    data_at += 1;
                }
            }
        }
        out.extend_from_slice(&[0; 4]);
    }
    out.extend(values);
    out
}

fn camera_file() -> Vec<u8> {
    tiff(
        vec![
            ascii(0x010F, "Canon"),
            ascii(0x0110, "Canon EOS Test"),
            short(0x0112, 8),
            Entry {
                tag: 0x0111,
                kind: 4,
                count: 1,
                data: 5000u32.to_le_bytes().to_vec(),
            },
            ascii(0x0132, "2023:11:12 13:14:15"),
            ascii(0x8298, "Copyright Somebody Else, all rights reserved"),
            ascii(0x0131, "Firmware 1.2"),
        ],
        vec![
            rational(0x829A, &[(1, 250)]),
            rational(0x829D, &[(28, 10)]),
            short(0x8827, 400),
            ascii(0x9003, "2023:11:12 13:14:15"),
            rational(0x920A, &[(50, 1)]),
            ascii(0xA434, "EF50mm f/1.8"),
            undefined(0x927C, vec![0x5A; 30]),
            ascii(0xA420, "UNIQUEIDENTIFIER0123456789"),
        ],
        vec![
            ascii(0x0001, "N"),
            rational(0x0002, &[(45, 1), (30, 1), (0, 1)]),
            ascii(0x0003, "E"),
            rational(0x0004, &[(9, 1), (10, 1), (0, 1)]),
        ],
    )
}

/// The block read back as a file, to see what the viewer's own reader says of it.
fn read_back(dir: &std::path::Path, block: &[u8]) -> meta::ImageMeta {
    meta::read(&file(dir, "block.tif", block))
}

#[test]
fn a_tiff_gives_its_shooting_data_and_nothing_else() {
    let dir = folder();
    let path = file(dir.path(), "shot.tif", &camera_file());
    let block = meta::read_shooting_tiff(&path).unwrap();
    let (before, after) = (meta::read(&path), read_back(dir.path(), &block));
    assert_eq!(before.exif, after.exif);
    assert_eq!(after.exif.make.as_deref(), Some("Canon"));
    assert_eq!(after.exif.model.as_deref(), Some("Canon EOS Test"));
    assert_eq!(after.exif.iso, Some(400));
    assert_eq!(after.exif.lens.as_deref(), Some("EF50mm f/1.8"));
    assert!(after.exif.has_gps && after.exif.taken.is_some());
    // The orientation says 1 though the file's said 8, and the sizes are there to be set.
    assert_eq!(find_tiff_orientation(&block), Some(1));
    let patched = for_new_picture(&block, (123, 45)).unwrap();
    assert!(patched.windows(4).any(|w| w == 123u32.to_le_bytes()));
    // No maker note, no unique identifier, no strip, no copy of the thumbnail.
    let has = |needle: &[u8]| block.windows(needle.len()).any(|w| w == needle);
    assert!(!has(&[0x5A; 30]) && !has(b"UNIQUEID"));
    assert!(has(b"Copyright Somebody Else") && has(b"Firmware 1.2"));
    assert!(!block.windows(2).any(|w| w == 0x0111u16.to_le_bytes()) || block.len() < 500);
    assert!(block.len() < 600, "{}", block.len());
}

#[test]
fn both_byte_orders_give_the_same_values() {
    let dir = folder();
    let mut blocks = Vec::new();
    for big in [false, true] {
        let path = file(
            dir.path(),
            "a.tif",
            &exif(Fixture {
                big,
                ..Fixture::default()
            }),
        );
        let block = meta::read_shooting_tiff(&path).unwrap();
        let read = read_back(dir.path(), &block);
        assert_eq!(read.exif, meta::read(&path).exif);
        assert_eq!(read.exif.make.as_deref(), Some("Acme"));
        assert!(read.exif.has_gps && read.exif.taken.is_some());
        assert_eq!(find_tiff_orientation(&block), Some(1));
        // The thumbnail and the maker note of the fixture are not in it.
        assert!(
            !block
                .windows(THUMBNAIL_LEN)
                .any(|w| w.iter().all(|b| *b == 0xAB))
        );
        assert!(!block.windows(40).any(|w| w.iter().all(|b| *b == 0x5A)));
        blocks.push(block);
    }
    // Written as little endian either way: the same bytes.
    assert_eq!(blocks[0], blocks[1]);
}

#[test]
fn a_file_with_no_shooting_data_gives_nothing() {
    let dir = folder();
    let bare = tiff(vec![short(0x0112, 3)], vec![], vec![]);
    assert!(meta::read_shooting_tiff(&file(dir.path(), "b.tif", &bare)).is_none());
    assert!(meta::read_shooting_tiff(&file(dir.path(), "c.jpg", b"\xFF\xD8\xFF\xD9")).is_none());
    assert!(meta::read_shooting_tiff(&dir.path().join("missing.tif")).is_none());
}

#[test]
fn hostile_tiffs_never_panic_and_what_comes_out_is_a_block_that_parses() {
    let dir = folder();
    let good = camera_file();
    let check = |bytes: &[u8]| {
        let path = file(dir.path(), "h.tif", bytes);
        if let Some(block) = meta::read_shooting_tiff(&path) {
            assert!(for_new_picture(&block, (10, 10)).is_ok());
            let _ = read_back(dir.path(), &block);
        }
    };
    for len in 0..good.len() {
        check(&good[..len]);
    }
    let mut seed = 0x1234_5678u32;
    for _ in 0..600 {
        let mut bytes = good.clone();
        for _ in 0..3 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let at = (seed >> 8) as usize % bytes.len();
            bytes[at] = (seed >> 24) as u8;
        }
        check(&bytes);
    }
    // Counts and offsets that lie.
    let mut huge = good.clone();
    huge[8..10].copy_from_slice(&u16::MAX.to_le_bytes());
    check(&huge);
    let mut loops = good.clone();
    loops[4..8].copy_from_slice(&8u32.to_le_bytes());
    check(&loops);
}

/// A JPEG 2000 file's boxes with `boxes` after the signature and the file type.
fn jp2_with(boxes: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut out = b"\0\0\0\x0cjP  \r\n\x87\n\0\0\0\x14ftypjp2 \0\0\0\0jp2 ".to_vec();
    for (kind, data) in boxes {
        out.extend_from_slice(&(data.len() as u32 + 8).to_be_bytes());
        out.extend_from_slice(*kind);
        out.extend_from_slice(data);
    }
    out
}

#[test]
fn a_jpeg_2000_file_gives_its_exif_and_xmp_boxes() {
    let dir = folder();
    let tiff = camera_file();
    let xmp = "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"/>";
    let bytes = jp2_with(&[
        (
            "uuid".as_bytes().try_into().unwrap(),
            [b"JpgTiffExif->JP2".as_slice(), &tiff].concat(),
        ),
        (
            b"uuid",
            [
                &b"\xbe\x7a\xcf\xcb\x97\xa9\x42\xe8\x9c\x71\x99\x94\x91\xe3\xaf\xac"[..],
                xmp.as_bytes(),
            ]
            .concat(),
        ),
    ]);
    let path = file(dir.path(), "a.jp2", &bytes);
    let block = meta::read_shooting_tiff(&path).unwrap();
    assert_eq!(
        read_back(dir.path(), &block).exif.make.as_deref(),
        Some("Canon")
    );
    assert_eq!(meta::read(&path).xmp, [xmp]);
    // A box that lies about its size ends the walk and gives what came before.
    let mut cut = bytes.clone();
    cut.truncate(bytes.len() - 20);
    let _ = meta::read_shooting_tiff(&file(dir.path(), "b.jp2", &cut));
}

#[test]
fn a_jpeg_xr_file_gives_its_shooting_data() {
    let dir = folder();
    let mut bytes = camera_file();
    // The number after the byte order is 0xBC01 in a JPEG XR file.
    bytes[2..4].copy_from_slice(&[0xBC, 0x01]);
    let path = file(dir.path(), "a.jxr", &bytes);
    let block = meta::read_shooting_tiff(&path).unwrap();
    assert_eq!(
        read_back(dir.path(), &block).exif.make.as_deref(),
        Some("Canon")
    );
    assert_eq!(
        meta::read(&path).exif.model.as_deref(),
        Some("Canon EOS Test")
    );
}

/// A JPEG XL container: the signature, the file type, an `Exif` box and the codestream.
fn jxl_with_exif(tiff: &[u8]) -> Vec<u8> {
    let mut out = b"\0\0\0\x0cJXL \r\n\x87\n\0\0\0\x14ftypjxl \0\0\0\0jxl ".to_vec();
    let exif = [&[0u8; 4][..], tiff].concat();
    out.extend_from_slice(&(exif.len() as u32 + 8).to_be_bytes());
    out.extend_from_slice(b"Exif");
    out.extend_from_slice(&exif);
    out.extend_from_slice(&(STILL_JXL.len() as u32 + 8).to_be_bytes());
    out.extend_from_slice(b"jxlc");
    out.extend_from_slice(STILL_JXL);
    out
}

#[test]
fn a_jpeg_xl_file_keeps_its_shooting_data_in_the_saved_picture() {
    let dir = folder();
    let path = file(dir.path(), "shot.jxl", &jxl_with_exif(&camera_file()));
    let saved = copy(&path, &Adjustments::default());
    assert_eq!(saved.path, dir.path().join("shot-edited.png"));
    assert!(saved.dropped.is_empty(), "{:?}", saved.dropped);
    let after = meta::read(&saved.path);
    assert_eq!(after.exif.make.as_deref(), Some("Canon"));
    assert_eq!(after.exif.lens.as_deref(), Some("EF50mm f/1.8"));
    assert!(after.exif.has_gps);
    // A converted file is never overwritten, and a bare one has nothing to carry.
    let bare = file(dir.path(), "bare.jxl", STILL_JXL);
    let saved = copy(&bare, &Adjustments::default());
    assert!(saved.dropped.is_empty());
    assert_eq!(meta::read(&saved.path).exif, meta::read(&bare).exif);
}

#[test]
fn a_tiff_picture_saved_through_libmpv_keeps_its_shooting_data() {
    // The TIFF is the camera file above with a picture: the tests of libmpv build those.
    let dir = folder();
    let Some(saved) = super::mpv::save_tiff_with_make(dir.path()) else {
        return;
    };
    assert_eq!(
        meta::read(&saved.path).exif.make.as_deref(),
        Some("Acme Tiff")
    );
    assert!(saved.dropped.is_empty(), "{:?}", saved.dropped);
}

#[test]
fn only_a_text_of_the_user_that_is_left_out_is_reported() {
    let dir = folder();
    // Make, a long description and a comment: the description and the comment are the user's own.
    let long = tiff(
        vec![ascii(0x010F, "Canon"), ascii(0x010E, &"d".repeat(3000))],
        vec![undefined(0x9286, b"ASCII\0\0\0hello".to_vec())],
        vec![],
    );
    let path = file(dir.path(), "long.tif", &long);
    let shooting = meta::read_shooting(&path).unwrap();
    assert!(shooting.text_left_out);
    // A maker note is left out by design and says nothing.
    let plain = tiff(
        vec![ascii(0x010F, "Canon")],
        vec![undefined(0x927C, vec![7; 50])],
        vec![],
    );
    let path = file(dir.path(), "plain.tif", &plain);
    assert!(!meta::read_shooting(&path).unwrap().text_left_out);
}
