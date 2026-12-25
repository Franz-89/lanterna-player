use std::fs::File;
use std::io::{BufReader, Cursor};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::common::binary::bytes::Endian;
use crate::engine::mpv::MpvLib;
use crate::image::decoder::{self, Which};
use crate::image::orientation::tiff_file_orientation;
use crate::image::rotate_file::{FileIdentity, SaveError, Saved, compose, save_orientation};

const SIZE: (u32, u32) = (6, 4);

/// How a test TIFF is laid out.
#[derive(Debug, Clone, Copy)]
struct Shape {
    order: Endian,
    orientation: Option<u16>,
    /// The directory right after the header, else after the pixels.
    directory_first: bool,
    pages: u8,
}

fn pixel_bytes(page: u8) -> Vec<u8> {
    (0..SIZE.0 * SIZE.1 * 3)
        .map(|i| (i * 7 + 13 + u32::from(page) * 101) as u8)
        .collect()
}

/// The entries of a directory: tag, type, count and the value or offset.
type Entry = (u16, u16, u32, u32);

fn directory(order: Endian, entries: &[Entry], next: u32) -> Vec<u8> {
    let mut d = order.u16_bytes(entries.len() as u16).to_vec();
    for &(tag, kind, count, value) in entries {
        d.extend(order.u16_bytes(tag));
        d.extend(order.u16_bytes(kind));
        d.extend(order.u32_bytes(count));
        if kind == 3 && count == 1 {
            d.extend(order.u16_bytes(value as u16));
            d.extend([0, 0]);
        } else {
            d.extend(order.u32_bytes(value));
        }
    }
    d.extend(order.u32_bytes(next));
    d
}

fn header(order: Endian, magic: u16, first: u32) -> Vec<u8> {
    let mut h = match order {
        Endian::Big => b"MM".to_vec(),
        Endian::Little => b"II".to_vec(),
    };
    h.extend(order.u16_bytes(magic));
    h.extend(order.u32_bytes(first));
    h
}

/// One page at `at`: its pixels, the bit counts and its directory; where the directory is.
fn page(shape: Shape, number: u8, at: usize, next: u32) -> (Vec<u8>, u32) {
    let pixels = pixel_bytes(number);
    let orientation = shape.orientation.filter(|_| number == 0);
    let count = 9 + u32::from(orientation.is_some());
    let directory_len = 2 + 12 * count as usize + 4;
    let (directory_at, bits_at, pixels_at) = if shape.directory_first {
        (at, at + directory_len, at + directory_len + 6)
    } else {
        (at + pixels.len() + 6, at + pixels.len(), at)
    };
    let mut entries = vec![
        (256, 3, 1, SIZE.0),
        (257, 3, 1, SIZE.1),
        (258, 3, 3, bits_at as u32),
        (259, 3, 1, 1),
        (262, 3, 1, 2),
        (273, 4, 1, pixels_at as u32),
    ];
    if let Some(o) = orientation {
        entries.push((274, 3, 1, u32::from(o)));
    }
    entries.extend([
        (277, 3, 1, 3),
        (278, 3, 1, SIZE.1),
        (279, 4, 1, pixels.len() as u32),
    ]);
    let bits: Vec<u8> = [8u16; 3]
        .iter()
        .flat_map(|b| shape.order.u16_bytes(*b))
        .collect();
    let directory = directory(shape.order, &entries, next);
    let bytes = if shape.directory_first {
        [directory, bits, pixels].concat()
    } else {
        [pixels, bits, directory].concat()
    };
    (bytes, directory_at as u32)
}

fn tiff(shape: Shape) -> Vec<u8> {
    let mut file = header(shape.order, 42, 0);
    let mut next = 0;
    // From the last page to the first, so that each knows where the next directory is.
    for number in (0..shape.pages).rev() {
        let (bytes, at) = page(shape, number, file.len(), next);
        file.extend(bytes);
        next = at;
    }
    file[4..8].copy_from_slice(&shape.order.u32_bytes(next));
    file
}

fn shapes(orientation: Option<u16>) -> impl Iterator<Item = Shape> {
    [Endian::Little, Endian::Big]
        .into_iter()
        .flat_map(move |order| {
            [(true, 1), (false, 1), (false, 2), (true, 2)].map(move |(directory_first, pages)| {
                Shape {
                    order,
                    orientation,
                    directory_first,
                    pages,
                }
            })
        })
}

fn write(dir: &Path, bytes: &[u8]) -> PathBuf {
    let path = dir.join("a.tif");
    std::fs::write(&path, bytes).unwrap();
    path
}

fn save(path: &Path, new: u8) -> Result<Saved, SaveError> {
    save_orientation(path, FileIdentity::of(path).unwrap(), new)
}

fn orientation_of(path: &Path) -> u8 {
    tiff_file_orientation(&mut BufReader::new(File::open(path).unwrap()))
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

/// The tags and values of the directory at the offset the header gives, and the next offset.
fn read_directory(bytes: &[u8]) -> (Vec<(u16, Vec<u8>)>, u32, usize) {
    let order = Endian::of_tiff(bytes).unwrap();
    let at = order.u32(bytes, 4).unwrap() as usize;
    let count = order.u16(bytes, at).unwrap() as usize;
    let entries = (0..count)
        .map(|k| {
            let e = at + 2 + 12 * k;
            (order.u16(bytes, e).unwrap(), bytes[e..e + 12].to_vec())
        })
        .collect();
    (entries, order.u32(bytes, at + 2 + 12 * count).unwrap(), at)
}

#[test]
fn a_tiff_tag_is_overwritten_in_place_for_every_orientation() {
    let dir = tempfile::tempdir().unwrap();
    for start in 1..=8u8 {
        for shape in shapes(Some(u16::from(start))) {
            for turns in 0..=3u32 {
                let bytes = tiff(shape);
                let path = write(dir.path(), &bytes);
                assert_eq!(orientation_of(&path), start);
                let new = compose(start, turns);
                let saved = save(&path, new).unwrap();
                let after = std::fs::read(&path).unwrap();
                assert_eq!(orientation_of(&path), new, "{shape:?}");
                assert_eq!(after.len(), bytes.len());
                assert!(differing(&bytes, &after).len() <= 2, "{shape:?}");
                assert_eq!(saved.unchanged, turns == 0);
                assert_eq!((saved.inserted_at, saved.inserted), (0, 0));
                assert_eq!(saved.identity, FileIdentity::of(&path).unwrap());
            }
        }
    }
    only_the_file(dir.path());
}

#[test]
fn a_tiff_without_the_tag_gets_a_new_directory_at_its_end() {
    let dir = tempfile::tempdir().unwrap();
    for shape in shapes(None) {
        for new in 1..=8u8 {
            // An odd length too: the directory goes on an even offset.
            for extra in [0, 1] {
                let mut bytes = tiff(shape);
                bytes.extend(std::iter::repeat_n(0xAB, extra));
                let path = write(dir.path(), &bytes);
                let saved = save(&path, new).unwrap();
                let after = std::fs::read(&path).unwrap();
                if new == 1 {
                    assert!(saved.unchanged);
                    assert_eq!(after, bytes);
                    continue;
                }
                assert_eq!(orientation_of(&path), new, "{shape:?}");
                let (old_entries, old_next, _) = read_directory(&bytes);
                let (entries, next, at) = read_directory(&after);
                assert_eq!(at, bytes.len() + bytes.len() % 2);
                assert_eq!(next, old_next);
                assert_eq!(entries.len(), old_entries.len() + 1);
                assert!(entries.windows(2).all(|w| w[0].0 < w[1].0), "sorted");
                let others: Vec<_> = entries.iter().filter(|e| e.0 != 0x0112).cloned().collect();
                assert_eq!(others, old_entries);
                assert_eq!(saved.inserted_at as usize, bytes.len());
                assert_eq!(saved.inserted as usize, after.len() - bytes.len());
                // Only the offset of the directory changed in what was there.
                assert!(differing(&bytes, &after).iter().all(|i| (4..8).contains(i)));
                assert_eq!(saved.identity, FileIdentity::of(&path).unwrap());
            }
        }
    }
    only_the_file(dir.path());
}

#[test]
fn every_turn_of_a_tiff_keeps_its_pixels_for_a_real_decoder() {
    let Some(dll) = std::env::var_os("LANTERNA_MPV_DLL") else {
        eprintln!("SKIPPED: no libmpv (LANTERNA_MPV_DLL)");
        return;
    };
    let lib = MpvLib::load(Path::new(&dll)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let cancel = AtomicBool::new(false);
    let pixels = |path: &Path| {
        let sniffed = crate::image::sniff(path).unwrap();
        let decoded = decoder::decode(
            &lib,
            path,
            &sniffed,
            Which::Main,
            false,
            work.path(),
            &cancel,
        )
        .unwrap();
        (decoded.pixels.width(), decoded.pixels.height())
    };
    for shape in shapes(None).chain(shapes(Some(3))).filter(|s| s.pages == 1) {
        let path = write(dir.path(), &tiff(shape));
        let before = pixels(&path);
        let mut current = orientation_of(&path);
        for turns in [1, 1, 1, 1] {
            current = compose(current, turns);
            save(&path, current).unwrap();
            assert_eq!(orientation_of(&path), current);
            assert_eq!(pixels(&path), before);
        }
    }
}

fn refused(dir: &Path, bytes: &[u8], what: &str) {
    let path = write(dir, bytes);
    let saved = save(&path, 6);
    assert!(
        matches!(saved, Err(SaveError::Refused(_))),
        "{what}: {saved:?}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "{what}");
    only_the_file(dir);
}

#[test]
fn a_tiff_that_is_not_safe_to_change_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    for order in [Endian::Little, Endian::Big] {
        let base = [(256, 3, 1, 1), (257, 3, 1, 1)];
        let file =
            |entries: &[Entry]| [header(order, 42, 8), directory(order, entries, 0)].concat();
        let with = |extra: &[Entry]| file(&[&base[..], extra].concat());
        refused(
            dir.path(),
            &with(&[(274, 4, 1, 1)]),
            "the tag is not a short",
        );
        refused(dir.path(), &with(&[(274, 3, 2, 1)]), "two values");
        refused(
            dir.path(),
            &with(&[(274, 3, 1, 1), (274, 3, 1, 1)]),
            "two tags",
        );
        refused(
            dir.path(),
            &file(&[(277, 3, 1, 1), (256, 3, 1, 1)]),
            "unsorted: where the tag goes is not known",
        );
        // BigTIFF.
        let big = [header(order, 43, 8), directory(order, &base, 0)].concat();
        refused(dir.path(), &big, "BigTIFF");
        for first in [0, 4, 1000, u32::MAX] {
            let out = [header(order, 42, first), directory(order, &base, 0)].concat();
            refused(dir.path(), &out, "the directory is not in the file");
        }
        let mut many = file(&base);
        many[8..10].copy_from_slice(&order.u16_bytes(500));
        refused(dir.path(), &many, "more entries than the file holds");
        let mut cut = file(&base);
        cut.truncate(cut.len() - 1);
        refused(dir.path(), &cut, "the next offset is cut");
    }
}

#[test]
fn a_tiff_cut_or_damaged_anywhere_never_panics_and_is_left_alone_when_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = 0x2545_F491_4F6C_DD1Du64;
    let mut random = move |n: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % n as u64) as usize
    };
    for shape in [None, Some(3)].into_iter().flat_map(shapes) {
        let whole = tiff(shape);
        let mut cases: Vec<Vec<u8>> = (0..whole.len()).map(|n| whole[..n].to_vec()).collect();
        for _ in 0..60 {
            let mut damaged = whole.clone();
            for _ in 0..=random(3) {
                let at = random(damaged.len());
                damaged[at] = random(256) as u8;
            }
            cases.push(damaged);
        }
        for bytes in cases {
            let path = write(dir.path(), &bytes);
            match save(&path, 6) {
                Ok(_) => assert_eq!(crate::image::sniff(&path).map(|s| s.orientation), Some(6)),
                Err(_) => assert_eq!(std::fs::read(&path).unwrap(), bytes),
            }
            only_the_file(dir.path());
        }
    }
}

#[test]
fn a_tag_in_a_huge_tiff_is_overwritten_but_a_missing_one_is_not_added() {
    let dir = tempfile::tempdir().unwrap();
    for (orientation, saved) in [(Some(1), true), (None, false)] {
        let shape = Shape {
            order: Endian::Little,
            orientation,
            directory_first: true,
            pages: 1,
        };
        let path = write(dir.path(), &tiff(shape));
        let len = 260 * 1024 * 1024;
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(len)
            .unwrap();
        assert_eq!(save(&path, 6).is_ok(), saved);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), len);
        let mut head = [0u8; 8];
        std::io::Read::read_exact(&mut File::open(&path).unwrap(), &mut head).unwrap();
        assert_eq!(tiff_file_orientation(&mut Cursor::new(&tiff(shape))), 1);
        assert_eq!(orientation_of(&path), if saved { 6 } else { 1 });
    }
}
