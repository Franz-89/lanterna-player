use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::Instant;

use super::jpeg::{EXIF_HEADER, MAX_SEGMENT_LENGTH, mpf_first_size, parse};
use super::*;
use crate::image::hdr::find_gain_map;
use crate::image::meta;
use crate::image::motion::{MotionSource, find_motion};
use crate::image::orientation::jpeg_orientation;

#[allow(dead_code, clippy::duplicate_mod)]
#[path = "../../../tests/common/ultra_hdr.rs"]
mod ultra_hdr;
use ultra_hdr::{Announce, Numbers, Photo, build};

const APPLE_ID: &str = "6E8C1A2B-3D4F-4A5B-8C7D-9E0F1A2B3C4D";
const XMP_HEADER: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const FRAME: [u8; 13] = [0xFF, 0xC0, 0, 11, 8, 0, 1, 0, 1, 1, 1, 0x11, 0];
const SCAN: [u8; 10] = [0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 0x3F, 0];
/// Entropy-coded bytes with a stuffed `0xFF` and a restart marker, then the end of image.
const SCAN_DATA: [u8; 10] = [0x12, 0x34, 0xFF, 0x00, 0x56, 0xFF, 0xD0, 0x78, 0xFF, 0xD9];

fn segment(code: u8, payload: &[u8]) -> Vec<u8> {
    let mut v = vec![0xFF, code];
    v.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    v.extend_from_slice(payload);
    v
}

fn jfif() -> Vec<u8> {
    segment(0xE0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0")
}

/// A JPEG with `head` after its start marker, one frame and one scan.
fn picture(head: &[Vec<u8>]) -> Vec<u8> {
    [&[0xFF, 0xD8][..], &head.concat(), &FRAME, &SCAN, &SCAN_DATA].concat()
}

fn short(big: bool, v: u16) -> [u8; 4] {
    let b = if big {
        v.to_be_bytes()
    } else {
        v.to_le_bytes()
    };
    [b[0], b[1], 0, 0]
}

fn u16_in(big: bool, v: u16) -> [u8; 2] {
    if big {
        v.to_be_bytes()
    } else {
        v.to_le_bytes()
    }
}

fn u32_in(big: bool, v: u32) -> [u8; 4] {
    if big {
        v.to_be_bytes()
    } else {
        v.to_le_bytes()
    }
}

/// The entries of an IFD0 as `(tag, type, count, value)`, the value being its four bytes.
type Entry = (u16, u16, u32, [u8; 4]);

fn orientation_entry(big: bool, orientation: u16) -> Entry {
    (0x0112, 3, 1, short(big, orientation))
}

fn ascii(tag: u16) -> Entry {
    (tag, 2, 4, *b"abc\0")
}

/// A TIFF block with `entries` in IFD0, an IFD1 with a thumbnail after it when `thumbnail`, and
/// `extra` bytes at the end.
fn tiff(big: bool, entries: &[Entry], thumbnail: bool, extra: usize) -> Vec<u8> {
    let mut t = if big {
        b"MM\0\x2A".to_vec()
    } else {
        b"II\x2A\0".to_vec()
    };
    t.extend_from_slice(&u32_in(big, 8));
    t.extend_from_slice(&u16_in(big, entries.len() as u16));
    for (tag, kind, count, value) in entries {
        t.extend_from_slice(&u16_in(big, *tag));
        t.extend_from_slice(&u16_in(big, *kind));
        t.extend_from_slice(&u32_in(big, *count));
        t.extend_from_slice(value);
    }
    let ifd1 = t.len() as u32 + 4;
    t.extend_from_slice(&u32_in(big, if thumbnail { ifd1 } else { 0 }));
    if thumbnail {
        let data = ifd1 + 2 + 12 + 4;
        t.extend_from_slice(&u16_in(big, 1));
        t.extend_from_slice(&u16_in(big, 0x0201));
        t.extend_from_slice(&u16_in(big, 4));
        t.extend_from_slice(&u32_in(big, 1));
        t.extend_from_slice(&u32_in(big, data));
        t.extend_from_slice(&u32_in(big, 0));
        t.extend_from_slice(b"THUMBNAIL");
    }
    t.extend_from_slice(&vec![0x55; extra]);
    t
}

fn exif(big: bool, entries: &[Entry], thumbnail: bool, extra: usize) -> Vec<u8> {
    segment(
        0xE1,
        &[EXIF_HEADER, &tiff(big, entries, thumbnail, extra)].concat(),
    )
}

fn with_orientation(big: bool, orientation: u16) -> Vec<u8> {
    picture(&[exif(big, &[orientation_entry(big, orientation)], false, 0)])
}

/// The Make, Model, DateTime and ExifIFD entries of a camera: no orientation among them.
fn camera_entries(big: bool) -> Vec<Entry> {
    vec![
        ascii(0x010F),
        ascii(0x0110),
        ascii(0x0132),
        (0x8769, 4, 1, u32_in(big, 0)),
    ]
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn orientation_of(path: &Path) -> u8 {
    jpeg_orientation(&mut BufReader::new(File::open(path).unwrap()))
}

fn save(path: &Path, new: u8) -> Result<Saved, SaveError> {
    save_orientation(path, FileIdentity::of(path).unwrap(), new)
}

fn differing(a: &[u8], b: &[u8]) -> Vec<usize> {
    (0..a.len().min(b.len()))
        .filter(|i| a[*i] != b[*i])
        .collect()
}

fn only_the_file(dir: &Path) {
    let names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names.len(), 1, "a copy was left behind: {names:?}");
}

/// The picture of the file as pixels, from a real decoder.
fn pixels(bytes: &[u8]) -> Vec<u8> {
    image::load_from_memory(bytes).unwrap().to_rgb8().into_raw()
}

/// The entries, the offset of the next directory and the IFD0 offset of the EXIF block in `bytes`.
fn read_back(bytes: &[u8]) -> (Vec<Entry>, [u8; 4], usize, Vec<u8>) {
    let at = bytes.windows(6).position(|w| w == EXIF_HEADER).unwrap() + 6;
    let length = u16::from_be_bytes([bytes[at - 8], bytes[at - 7]]) as usize;
    let block = bytes[at..at + length - 8].to_vec();
    let big = &block[..2] == b"MM";
    let u16_at = |o: usize| {
        let b = [block[o], block[o + 1]];
        if big {
            u16::from_be_bytes(b)
        } else {
            u16::from_le_bytes(b)
        }
    };
    let u32_at = |o: usize| {
        let b = [block[o], block[o + 1], block[o + 2], block[o + 3]];
        if big {
            u32::from_be_bytes(b)
        } else {
            u32::from_le_bytes(b)
        }
    };
    let ifd = u32_at(4) as usize;
    let n = u16_at(ifd) as usize;
    let entries = (0..n)
        .map(|k| {
            let e = ifd + 2 + k * 12;
            let value = [block[e + 8], block[e + 9], block[e + 10], block[e + 11]];
            (u16_at(e), u16_at(e + 2), u32_at(e + 4), value)
        })
        .collect();
    let end = ifd + 2 + n * 12;
    let next = [block[end], block[end + 1], block[end + 2], block[end + 3]];
    (entries, next, ifd, block)
}

// Orientation arithmetic, checked against pixels.

type Grid = Vec<Vec<u8>>;

fn rotated(g: &Grid) -> Grid {
    // A quarter turn clockwise: the left column, from the bottom up, becomes the top row.
    let (h, w) = (g.len(), g[0].len());
    (0..w)
        .map(|y| (0..h).map(|x| g[h - 1 - x][y]).collect())
        .collect()
}

fn flipped(g: &Grid) -> Grid {
    g.iter()
        .map(|r| r.iter().rev().copied().collect())
        .collect()
}

/// What the viewer shows for `orientation`, from the definition of each one in the EXIF standard.
fn shown(orientation: u8, g: &Grid) -> Grid {
    let turn = |g: &Grid, n: usize| (0..n).fold(g.clone(), |g, _| rotated(&g));
    match orientation {
        1 => g.clone(),
        2 => flipped(g),
        3 => turn(g, 2),
        4 => turn(&flipped(g), 2),
        5 => turn(&flipped(g), 3),
        6 => turn(g, 1),
        7 => turn(&flipped(g), 1),
        8 => turn(g, 3),
        _ => unreachable!(),
    }
}

#[test]
fn turning_a_shown_picture_gives_the_orientation_of_the_turned_pixels() {
    let grid: Grid = vec![vec![1, 2, 3], vec![4, 5, 6]];
    for orientation in 1..=8u8 {
        let mut expected = shown(orientation, &grid);
        for turns in 0..8u32 {
            assert_eq!(
                shown(compose(orientation, turns), &grid),
                expected,
                "orientation {orientation} turned {turns} times"
            );
            expected = rotated(&expected);
        }
    }
    assert_eq!(compose(1, 1), 6);
    assert_eq!(compose(1, 2), 3);
    assert_eq!(compose(1, 3), 8);
    assert_eq!(compose(6, 3), 1);
    assert_eq!(compose(0, 1), 6, "no orientation is the upright one");
    assert_eq!(compose(9, 0), 1);
}

#[test]
fn the_orientation_table_agrees_with_the_one_mpv_was_measured_with() {
    // A turn of 90 or 270 swaps width and height, in the table of `orientation::rotation`.
    for o in 1..=8u8 {
        let swaps = |o: u8| crate::image::orientation::rotation(o) % 180 == 90;
        let g: Grid = vec![vec![1, 2, 3], vec![4, 5, 6]];
        assert_eq!(shown(o, &g).len() == 3, swaps(o), "orientation {o}");
    }
}

// An orientation tag that is there: two bytes.

#[test]
fn a_tag_is_overwritten_in_place_in_both_byte_orders() {
    let dir = tempfile::tempdir().unwrap();
    for big in [false, true] {
        for start in 1..=8u8 {
            for turns in 0..=3u32 {
                let bytes = with_orientation(big, u16::from(start));
                let path = write(dir.path(), "a.jpg", &bytes);
                let new = compose(start, turns);
                let saved = save(&path, new).unwrap();
                let after = std::fs::read(&path).unwrap();
                assert_eq!(orientation_of(&path), new);
                assert_eq!(after.len(), bytes.len());
                assert!(differing(&bytes, &after).len() <= 2);
                assert_eq!(saved.unchanged, new == start);
                assert_eq!((saved.inserted_at, saved.inserted), (0, 0));
                assert_eq!(saved.identity, FileIdentity::of(&path).unwrap());
            }
        }
    }
    only_the_file(dir.path());
}

#[test]
fn an_overwrite_keeps_every_other_byte_and_the_picture() {
    let dir = tempfile::tempdir().unwrap();
    let mut data = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut data, 90)
        .encode(
            &[10, 200, 30, 40, 50, 160, 70, 80, 90, 5, 5, 250],
            2,
            2,
            image::ExtendedColorType::Rgb8,
        )
        .unwrap();
    // The same picture with an EXIF block that holds a tag, after its start marker.
    let bytes = [
        &data[..2],
        &exif(true, &[orientation_entry(true, 1)], true, 3),
        &data[2..],
    ]
    .concat();
    let path = write(dir.path(), "a.jpg", &bytes);
    save(&path, 6).unwrap();
    let after = std::fs::read(&path).unwrap();
    assert_eq!(orientation_of(&path), 6);
    assert_eq!(pixels(&after), pixels(&bytes), "the pixels are not touched");
    assert_eq!(differing(&bytes, &after).len(), 1);
}

#[test]
fn a_tag_that_is_not_a_single_short_is_not_touched() {
    let dir = tempfile::tempdir().unwrap();
    for entry in [(0x0112, 4, 1, [0, 0, 0, 6]), (0x0112, 3, 2, [0, 6, 0, 1])] {
        let bytes = picture(&[exif(true, &[entry], false, 0)]);
        let path = write(dir.path(), "a.jpg", &bytes);
        assert!(matches!(save(&path, 3), Err(SaveError::Refused(_))));
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
    // Two tags: which one a reader takes is not known.
    let entries = [orientation_entry(true, 1), orientation_entry(true, 1)];
    let bytes = picture(&[exif(true, &entries, false, 0)]);
    let path = write(dir.path(), "b.jpg", &bytes);
    assert!(matches!(save(&path, 3), Err(SaveError::Refused(_))));
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

// EXIF without the tag: a new IFD0 at the end of the block.

#[test]
fn a_block_without_the_tag_gets_a_new_ifd0_at_its_end() {
    let dir = tempfile::tempdir().unwrap();
    for big in [false, true] {
        for extra in [0, 1] {
            let entries = camera_entries(big);
            let head = [
                jfif(),
                exif(big, &entries, true, extra),
                segment(0xFE, b"note"),
            ];
            let bytes = picture(&head);
            let path = write(dir.path(), "a.jpg", &bytes);
            let (old_entries, old_next, old_ifd, old_block) = read_back(&bytes);
            let saved = save(&path, 8).unwrap();
            let after = std::fs::read(&path).unwrap();
            assert_eq!(orientation_of(&path), 8);
            let (new_entries, new_next, new_ifd, new_block) = read_back(&after);

            let mut expected = old_entries.clone();
            expected.insert(2, orientation_entry(big, 8));
            assert_eq!(new_entries, expected, "sorted, the others as they were");
            assert_eq!(
                new_next, old_next,
                "the thumbnail's directory is still next"
            );
            assert_eq!(new_ifd % 2, 0, "on an even offset");
            assert_eq!(new_ifd, old_block.len() + old_block.len() % 2);
            assert_ne!(new_ifd, old_ifd);
            // The old block is there as it was, but for the offset of IFD0.
            assert_eq!(&new_block[8..old_block.len()], &old_block[8..]);
            assert_eq!(&new_block[..4], &old_block[..4]);

            // Everything after the block is the same bytes, moved.
            let segment_end = bytes.windows(2).position(|w| w == [0xFF, 0xFE]).unwrap();
            let moved = after.len() - bytes.len();
            assert_eq!(saved.inserted as usize, moved);
            assert_eq!(saved.inserted_at as usize, segment_end);
            assert_eq!(&after[segment_end + moved..], &bytes[segment_end..]);
            assert_eq!(saved.identity, FileIdentity::of(&path).unwrap());
            // Only the length of the segment and the offset of IFD0 changed before the block's end.
            assert!(differing(&bytes[..segment_end], &after[..segment_end]).len() <= 6);
        }
    }
    only_the_file(dir.path());
}

#[test]
fn the_tag_goes_before_the_first_entry_with_a_greater_tag() {
    let dir = tempfile::tempdir().unwrap();
    for (tags, at) in [
        (vec![0x0100u16, 0x0101], 2),
        (vec![0x0132, 0x8769], 0),
        (vec![0x0110, 0x0213, 0x8769], 1),
        (vec![], 0),
    ] {
        let entries: Vec<Entry> = tags.iter().map(|t| ascii(*t)).collect();
        let bytes = picture(&[exif(true, &entries, false, 0)]);
        let path = write(dir.path(), "a.jpg", &bytes);
        save(&path, 6).unwrap();
        let (new_entries, ..) = read_back(&std::fs::read(&path).unwrap());
        assert_eq!(
            new_entries.iter().position(|e| e.0 == 0x0112),
            Some(at),
            "{tags:x?}"
        );
        assert_eq!(new_entries.len(), entries.len() + 1);
    }
}

#[test]
fn a_full_exif_block_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    // Room for 20 more bytes only: the new IFD0 needs 2 + 12 + 12 * 4 + 4 more.
    let room = MAX_SEGMENT_LENGTH - (2 + 6 + 8 + 2 + 12 * 4 + 4) - 20;
    let bytes = picture(&[exif(true, &camera_entries(true), false, room)]);
    let path = write(dir.path(), "a.jpg", &bytes);
    assert!(matches!(
        save(&path, 6),
        Err(SaveError::Refused("the EXIF block is full"))
    ));
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    only_the_file(dir.path());
}

#[test]
fn a_damaged_exif_block_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let good = tiff(true, &camera_entries(true), false, 0);
    let mut cases: Vec<Vec<u8>> = vec![
        good[..20].to_vec(),
        b"MM\0\x2B\0\0\0\x08\0\0\0\0\0\0".to_vec(),
        b"XX\0\x2A\0\0\0\x08\0\0\0\0\0\0".to_vec(),
        b"MM\0".to_vec(),
    ];
    // An IFD0 offset past the block.
    let mut far = good.clone();
    far[4..8].copy_from_slice(&u32::MAX.to_be_bytes());
    cases.push(far);
    // More entries than the block holds.
    let mut many = good;
    many[8..10].copy_from_slice(&100u16.to_be_bytes());
    cases.push(many);
    for block in cases {
        let bytes = picture(&[segment(0xE1, &[EXIF_HEADER, &block].concat())]);
        let path = write(dir.path(), "a.jpg", &bytes);
        assert!(matches!(save(&path, 6), Err(SaveError::Refused(_))));
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
}

// No EXIF: a segment after the start marker or the JFIF segment.

#[test]
fn a_picture_without_exif_gets_a_segment_after_its_start_or_its_jfif() {
    let dir = tempfile::tempdir().unwrap();
    for (head, at) in [
        (vec![], 2),
        (vec![jfif()], 2 + jfif().len()),
        (
            vec![segment(0xE1, b"http://ns.adobe.com/xap/1.0/\0<x/>")],
            2,
        ),
        (vec![jfif(), segment(0xFE, b"note")], 2 + jfif().len()),
    ] {
        let bytes = picture(&head);
        let path = write(dir.path(), "a.jpg", &bytes);
        let saved = save(&path, 6).unwrap();
        let after = std::fs::read(&path).unwrap();
        assert_eq!(orientation_of(&path), 6);
        assert_eq!((saved.inserted_at as usize, saved.inserted), (at, 36));
        assert_eq!(&after[..at], &bytes[..at]);
        assert_eq!(&after[at + 36..], &bytes[at..]);
        assert_eq!(&after[at..at + 4], [0xFF, 0xE1, 0, 34]);
        assert_eq!(saved.identity, FileIdentity::of(&path).unwrap());
    }
    only_the_file(dir.path());
}

#[test]
fn an_upright_picture_without_exif_is_not_written() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = picture(&[jfif()]);
    let path = write(dir.path(), "a.jpg", &bytes);
    let before = FileIdentity::of(&path).unwrap();
    let saved = save(&path, 1).unwrap();
    assert!(saved.unchanged);
    assert_eq!(saved.identity, before);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    // A block without the tag says 1 already.
    let bytes = picture(&[exif(true, &camera_entries(true), false, 0)]);
    let path = write(dir.path(), "b.jpg", &bytes);
    assert!(save(&path, 1).unwrap().unchanged);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[test]
fn every_turn_of_every_picture_reads_back_through_a_real_decoder() {
    let dir = tempfile::tempdir().unwrap();
    let mut data = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut data, 90)
        .encode(
            &[10, 200, 30, 40, 50, 160, 70, 80, 90, 5, 5, 250],
            2,
            2,
            image::ExtendedColorType::Rgb8,
        )
        .unwrap();
    let plain = data.clone();
    let without_tag = [
        &data[..2],
        &exif(false, &camera_entries(false), true, 1),
        &data[2..],
    ]
    .concat();
    let with_tag = [
        &data[..2],
        &exif(true, &[orientation_entry(true, 5)], false, 0),
        &data[2..],
    ]
    .concat();
    for bytes in [plain, without_tag, with_tag] {
        let expected = pixels(&bytes);
        let path = write(dir.path(), "a.jpg", &bytes);
        let mut current = orientation_of(&path);
        for turns in [1, 1, 1, 1, 2, 3] {
            let new = compose(current, turns);
            save(&path, new).unwrap();
            current = new;
            assert_eq!(orientation_of(&path), new);
            assert_eq!(pixels(&std::fs::read(&path).unwrap()), expected);
        }
    }
    only_the_file(dir.path());
}

// What is not safe.

#[test]
fn files_that_are_not_whole_jpegs_are_refused_with_their_bytes_as_they_were() {
    let dir = tempfile::tempdir().unwrap();
    let whole = picture(&[jfif(), exif(true, &camera_entries(true), false, 0)]);
    let scan_at = whole.windows(2).position(|w| w == [0xFF, 0xDA]).unwrap();
    let mut cases: Vec<(&str, Vec<u8>)> = vec![
        ("empty", vec![]),
        ("one byte", vec![0xFF]),
        ("start only", vec![0xFF, 0xD8, 0xFF]),
        ("text", b"this is not a picture at all".to_vec()),
        ("png", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec()),
        ("no end of image", whole[..whole.len() - 2].to_vec()),
        ("cut in the scan", whole[..whole.len() - 5].to_vec()),
        ("cut after the header", whole[..scan_at].to_vec()),
        ("cut in a segment", whole[..20].to_vec()),
        ("garbage", (0..300u32).map(|i| (i * 7 + 3) as u8).collect()),
    ];
    let mut no_frame = whole.clone();
    let frame_at = no_frame.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap();
    no_frame[frame_at + 1] = 0xFE;
    cases.push(("scan without a frame", no_frame));
    let mut short_length = whole.clone();
    short_length[5] = 1;
    cases.push(("a length under 2", short_length));
    let mut past_end = whole.clone();
    past_end[4] = 0xFF;
    past_end[5] = 0xFF;
    cases.push(("a length past the file", past_end));
    let mut two = whole.clone();
    two.splice(2..2, [0xFF, 0xD8]);
    cases.push(("start twice", two));
    for (what, bytes) in cases {
        for new in [1, 6] {
            let path = write(dir.path(), "a.jpg", &bytes);
            let saved = save(&path, new);
            assert!(saved.is_err(), "{what}: {saved:?}");
            assert_eq!(std::fs::read(&path).unwrap(), bytes, "{what}");
        }
    }
    only_the_file(dir.path());
}

#[test]
fn a_file_that_changed_since_it_was_read_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = with_orientation(true, 1);
    let path = write(dir.path(), "a.jpg", &bytes);
    let read = FileIdentity::of(&path).unwrap();
    // Another size.
    std::fs::write(&path, [&bytes[..], b"x"].concat()).unwrap();
    assert!(matches!(
        save_orientation(&path, read, 6),
        Err(SaveError::Changed)
    ));
    // The same size, written later.
    let path = write(dir.path(), "b.jpg", &bytes);
    let read = FileIdentity::of(&path).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(50));
    std::fs::write(&path, &bytes).unwrap();
    assert_ne!(FileIdentity::of(&path).unwrap(), read);
    assert!(matches!(
        save_orientation(&path, read, 6),
        Err(SaveError::Changed)
    ));
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    // The file is gone.
    std::fs::remove_file(&path).unwrap();
    assert!(save_orientation(&path, read, 6).is_err());
}

#[test]
fn a_read_only_file_is_refused_and_stays_read_only() {
    let dir = tempfile::tempdir().unwrap();
    for bytes in [with_orientation(true, 1), picture(&[])] {
        let path = write(dir.path(), "a.jpg", &bytes);
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&path, permissions).unwrap();
        let saved = save(&path, 6);
        assert!(matches!(saved, Err(SaveError::ReadOnly)), "{saved:?}");
        assert!(std::fs::metadata(&path).unwrap().permissions().readonly());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        std::fs::set_permissions(&path, permissions).unwrap();
    }
    only_the_file(dir.path());
}

#[test]
fn an_orientation_out_of_range_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = with_orientation(true, 1);
    let path = write(dir.path(), "a.jpg", &bytes);
    for new in [0, 9, 255] {
        assert!(matches!(save(&path, new), Err(SaveError::Refused(_))));
    }
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[cfg(windows)]
#[test]
fn a_reader_that_stops_the_replacement_leaves_the_file_and_no_copy() {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().unwrap();
    let bytes = picture(&[jfif()]);
    let path = write(dir.path(), "a.jpg", &bytes);
    // Open for reading and writing by others, but not for deleting or renaming.
    let held = OpenOptions::new()
        .read(true)
        .share_mode(3)
        .open(&path)
        .unwrap();
    let saved = save(&path, 6);
    assert!(saved.is_err(), "{saved:?}");
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    only_the_file(dir.path());
    drop(held);
    assert!(save(&path, 6).is_ok());
    assert_eq!(orientation_of(&path), 6);
    only_the_file(dir.path());
}

#[cfg(unix)]
#[test]
fn a_link_is_followed_and_stays_a_link() {
    let dir = tempfile::tempdir().unwrap();
    let target = write(dir.path(), "target.jpg", &picture(&[jfif()]));
    let link = dir.path().join("link.jpg");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    save(&link, 6).unwrap();
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(orientation_of(&target), 6);
    assert_eq!(orientation_of(&link), 6);
}

#[test]
fn a_rewrite_keeps_the_attributes_of_the_file() {
    // The hidden and archive attributes, and the name, are the original's after a replacement.
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "a.jpg", &picture(&[jfif()]));
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        let set = std::process::Command::new("attrib")
            .arg("+H")
            .arg(&path)
            .status()
            .unwrap();
        assert!(set.success());
        let before = std::fs::metadata(&path).unwrap().file_attributes();
        let created = std::fs::metadata(&path).unwrap().created().unwrap();
        save(&path, 6).unwrap();
        let after = std::fs::metadata(&path).unwrap();
        assert_eq!(after.file_attributes() & 0x2, before & 0x2, "hidden");
        assert_eq!(after.created().unwrap(), created, "creation time");
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        save(&path, 6).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
    }
    assert_eq!(orientation_of(&path), 6);
}

// What counts from the header or from the end moves together.

fn xmp_segment(attributes: &str) -> Vec<u8> {
    let xml = format!(
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF><rdf:Description {attributes}/></rdf:RDF></x:xmpmeta>"
    );
    segment(0xE1, &[XMP_HEADER, xml.as_bytes()].concat())
}

fn clip() -> Vec<u8> {
    let mut c = 20u32.to_be_bytes().to_vec();
    c.extend_from_slice(b"ftypisom\0\0\0\0isom");
    c
}

/// What a file looks like with a different head: the head chosen for the case.
fn heads() -> Vec<(&'static str, Vec<Vec<u8>>)> {
    vec![
        ("without exif", vec![]),
        ("with jfif", vec![jfif()]),
        (
            "exif without the tag",
            vec![exif(false, &camera_entries(false), true, 0)],
        ),
        (
            "exif with odd size",
            vec![exif(true, &camera_entries(true), false, 1)],
        ),
        (
            "exif with the tag",
            vec![exif(true, &[orientation_entry(true, 1)], false, 0)],
        ),
    ]
}

fn expect_moved(before: &MotionSource, after: Option<MotionSource>, saved: Saved) {
    let (
        MotionSource::Embedded { offset, len },
        Some(MotionSource::Embedded { offset: o, len: l }),
    ) = (before, after.clone())
    else {
        panic!("the clip is not found after the save: {after:?}");
    };
    assert_eq!(l, *len);
    assert_eq!(o, offset + saved.inserted, "offset of the clip");
}

#[test]
fn the_clip_of_a_google_photo_is_found_after_the_save() {
    let dir = tempfile::tempdir().unwrap();
    let clip = clip();
    let older = format!(
        "GCamera:MicroVideo=\"1\" GCamera:MicroVideoOffset=\"{}\"",
        clip.len()
    );
    let item = |semantic: &str, length: usize| {
        format!(
            "<rdf:li rdf:parseType=\"Resource\"><Container:Item Item:Mime=\"x/y\" \
             Item:Semantic=\"{semantic}\" Item:Length=\"{length}\" Item:Padding=\"0\"/></rdf:li>"
        )
    };
    let newer = format!(
        "GCamera:MotionPhoto=\"1\"><Container:Directory><rdf:Seq>{}{}</rdf:Seq></Container:Directory></rdf:Description><rdf:Description x=\"",
        item("Primary", 0),
        item("MotionPhoto", clip.len())
    );
    for xmp in [older, newer] {
        for (what, head) in heads() {
            let head = [head, vec![xmp_segment(&xmp)]].concat();
            let bytes = [picture(&head), clip.clone()].concat();
            let path = write(dir.path(), "g.jpg", &bytes);
            let before = find_motion(&path, &meta::read(&path)).unwrap();
            let saved = save(&path, 6).unwrap();
            let after = find_motion(&path, &meta::read(&path));
            expect_moved(&before, after.clone(), saved);
            let now = std::fs::read(&path).unwrap();
            let Some(MotionSource::Embedded { offset, len }) = after else {
                unreachable!()
            };
            assert_eq!(
                &now[offset as usize..(offset + len) as usize],
                &clip[..],
                "{what}"
            );
            assert_eq!(orientation_of(&path), 6, "{what}");
        }
    }
}

/// A Samsung trailer after `body`: a block called `name` holding `clip`, its directory and the end.
fn samsung_file(body: &[u8], clip: &[u8]) -> Vec<u8> {
    let name = "MotionPhoto_Data";
    let mut block = vec![0, 0, 0x30, 0x0A];
    block.extend_from_slice(&(name.len() as u32).to_le_bytes());
    block.extend_from_slice(name.as_bytes());
    block.extend_from_slice(clip);
    let mut file = body.to_vec();
    let start = file.len();
    file.extend_from_slice(&block);
    let directory = file.len();
    file.extend_from_slice(b"SEFH");
    file.extend_from_slice(&107u32.to_le_bytes());
    file.extend_from_slice(&1u32.to_le_bytes());
    file.extend_from_slice(&[0, 0, 0x30, 0x0A]);
    file.extend_from_slice(&((directory - start) as u32).to_le_bytes());
    file.extend_from_slice(&(block.len() as u32).to_le_bytes());
    let size = (file.len() - directory) as u32;
    file.extend_from_slice(&size.to_le_bytes());
    file.extend_from_slice(b"SEFT");
    file
}

#[test]
fn the_clip_of_a_samsung_photo_is_found_after_the_save() {
    let dir = tempfile::tempdir().unwrap();
    let clip = clip();
    for (what, head) in heads() {
        let bytes = samsung_file(&picture(&head), &clip);
        let path = write(dir.path(), "s.jpg", &bytes);
        let before = find_motion(&path, &meta::read(&path)).unwrap();
        let saved = save(&path, 3).unwrap();
        let after = find_motion(&path, &meta::read(&path));
        expect_moved(&before, after.clone(), saved);
        let now = std::fs::read(&path).unwrap();
        let Some(MotionSource::Embedded { offset, len }) = after else {
            unreachable!()
        };
        assert_eq!(
            &now[offset as usize..(offset + len) as usize],
            &clip[..],
            "{what}"
        );
    }
}

fn xmp_numbers(max: f32) -> Numbers {
    Numbers::Xmp {
        min: 0.0,
        max,
        capacity_min: 0.0,
        capacity_max: max,
    }
}

#[test]
fn the_gain_map_is_found_after_the_save_and_is_the_same_picture() {
    let dir = tempfile::tempdir().unwrap();
    for announce in [Announce::Mpf, Announce::Directory] {
        for orientation in [1u8, 6] {
            for turns in [1, 2, 3] {
                let mut photo = Photo::flat(188, 255, xmp_numbers(2.0));
                photo.announce = announce;
                photo.orientation = orientation;
                if announce == Announce::Mpf {
                    photo.trailer = clip();
                }
                let bytes = build(&photo);
                let path = write(dir.path(), "h.jpg", &bytes);
                let before = find_gain_map(&path, &meta::read(&path)).unwrap();
                let saved = save(&path, compose(orientation, turns)).unwrap();
                let now = std::fs::read(&path).unwrap();
                let after = find_gain_map(&path, &meta::read(&path))
                    .expect("the gain map is found after the save");
                assert_eq!(jpeg_place(&after).0, jpeg_place(&before).0 + saved.inserted);
                assert_eq!(jpeg_place(&after).1, jpeg_place(&before).1);
                assert_eq!(after.params, before.params);
                assert_eq!(after.to_bt2020, before.to_bt2020);
                let map = |b: &[u8], s: &crate::image::GainMapSource| {
                    b[jpeg_place(s).0 as usize..(jpeg_place(s).0 + jpeg_place(s).1) as usize]
                        .to_vec()
                };
                assert_eq!(map(&now, &after), map(&bytes, &before));
                // Everything after the primary picture is the same bytes.
                assert_eq!(
                    &now[jpeg_place(&before).0 as usize + saved.inserted as usize..],
                    &bytes[jpeg_place(&before).0 as usize..]
                );
                assert_eq!(orientation_of(&path), compose(orientation, turns));
                assert_eq!(
                    pixels(&now[..jpeg_place(&after).0 as usize]),
                    pixels(&bytes[..jpeg_place(&before).0 as usize])
                );
            }
        }
    }
}

/// An EXIF block whose MakerNote is an iPhone's, naming `id`: the offsets inside are counted from
/// the TIFF header.
fn exif_with_apple_note(id: &str) -> Vec<u8> {
    let value = [id.as_bytes(), b"\0"].concat();
    let mut note = b"Apple iOS\0\0\x01MM".to_vec();
    note.extend_from_slice(&1u16.to_be_bytes());
    let at = 14 + 2 + 12 + 4;
    note.extend_from_slice(&0x0011u16.to_be_bytes());
    note.extend_from_slice(&2u16.to_be_bytes());
    note.extend_from_slice(&(value.len() as u32).to_be_bytes());
    note.extend_from_slice(&(at as u32).to_be_bytes());
    note.extend_from_slice(&[0; 4]);
    note.extend_from_slice(&value);
    let ifd0_at = 8u32;
    let exif_at = ifd0_at + 2 + 12 + 4;
    let note_at = exif_at + 2 + 12 + 4;
    let mut t = b"MM\0\x2A".to_vec();
    t.extend_from_slice(&ifd0_at.to_be_bytes());
    t.extend_from_slice(&1u16.to_be_bytes());
    t.extend_from_slice(&0x8769u16.to_be_bytes());
    t.extend_from_slice(&4u16.to_be_bytes());
    t.extend_from_slice(&1u32.to_be_bytes());
    t.extend_from_slice(&exif_at.to_be_bytes());
    t.extend_from_slice(&[0; 4]);
    t.extend_from_slice(&1u16.to_be_bytes());
    t.extend_from_slice(&0x927Cu16.to_be_bytes());
    t.extend_from_slice(&7u16.to_be_bytes());
    t.extend_from_slice(&(note.len() as u32).to_be_bytes());
    t.extend_from_slice(&note_at.to_be_bytes());
    t.extend_from_slice(&[0; 4]);
    t.extend_from_slice(&note);
    segment(0xE1, &[EXIF_HEADER, &t].concat())
}

#[test]
fn the_content_identifier_of_an_apple_photo_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = picture(&[exif_with_apple_note(APPLE_ID)]);
    let path = write(dir.path(), "a.jpg", &bytes);
    assert_eq!(meta::read(&path).content_id.as_deref(), Some(APPLE_ID));
    save(&path, 6).unwrap();
    assert_eq!(orientation_of(&path), 6);
    assert_eq!(meta::read(&path).content_id.as_deref(), Some(APPLE_ID));
    save(&path, 3).unwrap();
    assert_eq!(meta::read(&path).content_id.as_deref(), Some(APPLE_ID));
}

#[test]
fn the_real_photos_of_the_repository_are_turned_and_keep_their_clip_and_identifier() {
    let dir = tempfile::tempdir().unwrap();
    for (name, bytes) in [
        (
            "live.jpg",
            &include_bytes!("../../../tests/fixtures/image/motion-live.jpg")[..],
        ),
        (
            "still.jpg",
            &include_bytes!("../../../tests/fixtures/image/motion-still.jpg")[..],
        ),
    ] {
        let path = write(dir.path(), name, bytes);
        let meta_before = meta::read(&path);
        let moved_before = find_motion(&path, &meta_before);
        let pixels_before = pixels(bytes);
        let mut current = orientation_of(&path);
        for turns in [1, 1, 1, 1] {
            current = compose(current, turns);
            let saved = save(&path, current).unwrap();
            assert_eq!(orientation_of(&path), current, "{name}");
            let now = std::fs::read(&path).unwrap();
            assert_eq!(pixels(&now), pixels_before, "{name}");
            let meta_after = meta::read(&path);
            assert_eq!(meta_after.content_id, meta_before.content_id, "{name}");
            assert_eq!(meta_after.exif, meta_before.exif, "{name}");
            if let Some(MotionSource::Embedded { len, .. }) = moved_before {
                let found = find_motion(&path, &meta_after);
                assert!(
                    matches!(found, Some(MotionSource::Embedded { len: l, .. }) if l == len),
                    "{name} {saved:?}"
                );
            }
        }
    }
}

#[test]
fn a_real_apple_hdr_photo_is_turned_and_keeps_its_gain_map() {
    let Some(folder) = std::env::var_os("LANTERNA_HDR_SAMPLES") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let original = PathBuf::from(folder).join("apple_gainmap_new.jpg");
    let path = dir.path().join("apple.jpg");
    std::fs::copy(&original, &path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let before = find_gain_map(&path, &meta::read(&path)).unwrap();
    let id = meta::read(&path).content_id;
    let mut current = orientation_of(&path);
    for turns in [1, 1, 1, 1] {
        current = compose(current, turns);
        let saved = save(&path, current).unwrap();
        assert_eq!(orientation_of(&path), current);
        let after = find_gain_map(&path, &meta::read(&path)).unwrap();
        assert_eq!(jpeg_place(&after).1, jpeg_place(&before).1);
        assert_eq!(after.params, before.params);
        assert_eq!(meta::read(&path).content_id, id);
        let now = std::fs::read(&path).unwrap();
        assert_eq!(
            &now[jpeg_place(&after).0 as usize
                ..(jpeg_place(&after).0 + jpeg_place(&after).1) as usize],
            &bytes[jpeg_place(&before).0 as usize
                ..(jpeg_place(&before).0 + jpeg_place(&before).1) as usize]
        );
        eprintln!("{saved:?}");
    }
    // The file we copied from was not touched.
    assert_eq!(std::fs::read(&original).unwrap(), bytes);
}

// Time.

/// A JPEG of `size` bytes, the head being `head`.
fn big_picture(head: &[Vec<u8>], size: usize) -> Vec<u8> {
    let mut p = picture(head);
    p.truncate(p.len() - SCAN_DATA.len());
    p.extend(std::iter::repeat_n(0x55, size));
    p.extend_from_slice(&[0xFF, 0xD9]);
    p
}

#[test]
fn what_a_save_costs_for_a_big_photo() {
    let dir = tempfile::tempdir().unwrap();
    for (what, head) in [
        (
            "in place",
            vec![exif(true, &[orientation_entry(true, 1)], false, 0)],
        ),
        (
            "exif without the tag",
            vec![exif(true, &camera_entries(true), true, 0)],
        ),
        ("no exif", vec![jfif()]),
    ] {
        let bytes = big_picture(&head, 12 * 1024 * 1024);
        let path = write(dir.path(), "big.jpg", &bytes);
        let began = Instant::now();
        let saved = save(&path, 6).unwrap();
        eprintln!(
            "{what}: {} bytes in {:?} ({} inserted)",
            bytes.len(),
            began.elapsed(),
            saved.inserted
        );
        assert_eq!(orientation_of(&path), 6);
        assert_eq!(
            std::fs::read(&path).unwrap().len() as u64,
            bytes.len() as u64 + saved.inserted
        );
    }
    only_the_file(dir.path());
}

// The index of pictures (MPF) counts from its own header.

fn mpf_segment() -> Vec<u8> {
    segment(0xE2, b"MPF\0MM\0\x2A\0\0\0\x08\0\0\0\0\0\0")
}

#[test]
fn an_index_of_pictures_before_the_change_makes_the_file_refused() {
    let dir = tempfile::tempdir().unwrap();
    // The change goes into the EXIF block, after the index: its header would stay while the
    // pictures after it move.
    let bytes = picture(&[mpf_segment(), exif(false, &camera_entries(false), false, 0)]);
    let path = write(dir.path(), "a.jpg", &bytes);
    assert!(matches!(save(&path, 6), Err(SaveError::Refused(_))));
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    only_the_file(dir.path());
    // With the index after the block the same save is made.
    let bytes = picture(&[exif(false, &camera_entries(false), false, 0), mpf_segment()]);
    let path = write(dir.path(), "b.jpg", &bytes);
    save(&path, 6).unwrap();
    assert_eq!(orientation_of(&path), 6);
}

#[test]
fn the_size_an_index_gives_for_the_first_picture_follows_the_save() {
    let dir = tempfile::tempdir().unwrap();
    for turns in [1, 2, 3] {
        let mut photo = Photo::flat(188, 255, xmp_numbers(2.0));
        photo.announce = Announce::Mpf;
        let bytes = build(&photo);
        let path = write(dir.path(), "h.jpg", &bytes);
        let before = find_gain_map(&path, &meta::read(&path)).unwrap();
        let old = parse(&bytes).unwrap();
        let (at, size, big) = mpf_first_size(&bytes, &old.mpf[0]).unwrap();
        assert_eq!(size as usize, old.primary_end);
        let saved = save(&path, compose(1, turns)).unwrap();
        assert_eq!(saved.inserted, 36);
        let now = std::fs::read(&path).unwrap();
        let new = parse(&now).unwrap();
        let (new_at, new_size, new_big) = mpf_first_size(&now, &new.mpf[0]).unwrap();
        assert_eq!(
            new_size as usize, new.primary_end,
            "the index is consistent"
        );
        assert_eq!((new_at, new_big), (at + 36, big));
        // Only those four bytes of the index differ from the original's, apart from the insertion.
        let moved = [&now[..2], &now[2 + 36..]].concat();
        assert!(
            differing(&moved, &bytes)
                .iter()
                .all(|i| (at..at + 4).contains(i))
        );
        let after = find_gain_map(&path, &meta::read(&path)).unwrap();
        assert_eq!(jpeg_place(&after).0, jpeg_place(&before).0 + saved.inserted);
        assert_eq!(jpeg_place(&after).1, jpeg_place(&before).1);
        assert_eq!(after.params, before.params);
        assert_eq!(new.primary_end as u64, jpeg_place(&after).0);
    }
}

#[test]
fn a_size_that_is_not_the_real_one_is_left_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let mut photo = Photo::flat(188, 255, xmp_numbers(2.0));
    photo.announce = Announce::Mpf;
    let mut bytes = build(&photo);
    let old = parse(&bytes).unwrap();
    let (at, _, _) = mpf_first_size(&bytes, &old.mpf[0]).unwrap();
    bytes[at..at + 4].copy_from_slice(&[0, 0, 0, 0]);
    let path = write(dir.path(), "h.jpg", &bytes);
    save(&path, 6).unwrap();
    let now = std::fs::read(&path).unwrap();
    let new = parse(&now).unwrap();
    assert_eq!(mpf_first_size(&now, &new.mpf[0]).unwrap().1, 0);
}

#[cfg(target_os = "linux")]
#[test]
fn a_rewrite_keeps_the_extended_attributes_on_linux() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "a.jpg", &picture(&[jfif()]));
    let set = rustix::fs::setxattr(
        &path,
        "user.lanterna.test",
        b"kept",
        rustix::fs::XattrFlags::empty(),
    );
    if set.is_err() {
        eprintln!("the folder takes no user attributes: skipped");
        return;
    }
    save(&path, 6).unwrap();
    assert_eq!(orientation_of(&path), 6);
    let mut value = [0u8; 16];
    let len = rustix::fs::getxattr(&path, "user.lanterna.test", &mut value[..]).unwrap();
    assert_eq!(&value[..len], b"kept");
    only_the_file(dir.path());
}

#[cfg(target_os = "macos")]
#[test]
fn a_rewrite_keeps_the_extended_attributes_and_the_creation_date_on_macos() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "a.jpg", &picture(&[jfif()]));
    rustix::fs::setxattr(
        &path,
        "com.lanterna.test",
        b"kept",
        rustix::fs::XattrFlags::empty(),
    )
    .unwrap();
    let created = std::fs::metadata(&path).unwrap().created().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    save(&path, 6).unwrap();
    assert_eq!(orientation_of(&path), 6);
    let mut value = [0u8; 16];
    let len = rustix::fs::getxattr(&path, "com.lanterna.test", &mut value[..]).unwrap();
    assert_eq!(&value[..len], b"kept");
    let after = std::fs::metadata(&path).unwrap();
    assert_eq!(after.created().unwrap(), created, "creation date");
    assert!(after.modified().unwrap() > created, "modified now");
    only_the_file(dir.path());
}

/// A file locked in Finder has ordinary permissions. Its copy would get the lock too, and could then
/// be neither finished nor removed.
#[cfg(target_os = "macos")]
#[test]
fn a_file_locked_in_finder_is_refused_and_leaves_no_copy() {
    let chflags = |flag: &str, path: &Path| {
        let done = std::process::Command::new("/usr/bin/chflags")
            .arg(flag)
            .arg(path)
            .status()
            .unwrap();
        assert!(done.success(), "chflags {flag}");
    };
    let dir = tempfile::tempdir().unwrap();
    let bytes = picture(&[jfif()]);
    let path = write(dir.path(), "a.jpg", &bytes);
    chflags("uchg", &path);
    let saved = save(&path, 6);
    let left: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    // Unlocked before the checks, or a failure would leave the folder of the test behind.
    left.iter().for_each(|file| chflags("nouchg", file));
    assert!(matches!(saved, Err(SaveError::ReadOnly)), "{saved:?}");
    assert_eq!(left, std::slice::from_ref(&path));
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

/// Where the gain map JPEG of a photo is.
fn jpeg_place(source: &crate::image::GainMapSource) -> (u64, u64) {
    match source.place {
        crate::image::MapPlace::Jpeg { offset, len } => (offset, len),
        crate::image::MapPlace::Heif { .. } => panic!("a map of a HEIC"),
    }
}
