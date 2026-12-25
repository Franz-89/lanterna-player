use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use crate::common::binary::bmff::mem_boxes;
use crate::engine::mpv::MpvLib;
use crate::image::decoder::{self, Which};
use crate::image::hdr::find_gain_map;
use crate::image::heif::items::{parse_iinf, parse_iloc};
use crate::image::heif::{apple_gain_map, main_picture, orientation};
use crate::image::meta;
use crate::image::motion::{MotionSource, find_motion};
use crate::image::rotate_file::{
    FileIdentity, Patch, SaveError, Saved, compose, save_orientation, write_in_place,
};

#[allow(dead_code, clippy::duplicate_mod)]
#[path = "../../../../tests/common/heif.rs"]
mod heif_files;
use heif_files::{Codec, GainMap, Turned, gain_map_heif, heif};

// A builder of the boxes a phone writes, for every shape of them. The data of the items is no
// picture: only the structure is looked at.

fn bx(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = ((payload.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend(kind);
    out.extend(payload);
    out
}

fn full(kind: &[u8; 4], version: u8, flags: u8, payload: &[u8]) -> Vec<u8> {
    bx(kind, &[&[version, 0, 0, flags], payload].concat())
}

#[derive(Debug, Clone)]
struct Item {
    id: u16,
    kind: [u8; 4],
    data: Vec<u8>,
    /// Numbers of the properties, from 1.
    properties: Vec<u16>,
    /// The data is in `idat`.
    in_idat: bool,
    data_reference: u16,
}

#[derive(Debug, Clone)]
struct File {
    items: Vec<Item>,
    properties: Vec<Vec<u8>>,
    references: Vec<([u8; 4], u16, Vec<u16>)>,
    primary: u16,
    /// Bytes `iloc` writes an offset and a base offset in.
    offset_size: u8,
    base_size: u8,
    wide: bool,
    meta_after_data: bool,
    /// Boxes after those of `meta` and at the top of the file.
    in_meta: Vec<Vec<u8>>,
    at_top: Vec<Vec<u8>>,
}

const ISPE: u16 = 1;

impl File {
    fn new() -> Self {
        Self {
            items: Vec::new(),
            properties: vec![full(b"ispe", 0, 0, &[0, 0, 4, 0, 0, 0, 3, 0])],
            references: Vec::new(),
            primary: 1,
            offset_size: 4,
            base_size: 0,
            wide: false,
            meta_after_data: false,
            in_meta: Vec::new(),
            at_top: Vec::new(),
        }
    }

    fn property(&mut self, kind: &[u8; 4], value: u8) -> u16 {
        self.properties.push(bx(kind, &[value]));
        self.properties.len() as u16
    }

    fn item(&mut self, id: u16, kind: &[u8; 4], properties: &[u16]) -> &mut Item {
        self.items.push(Item {
            id,
            kind: *kind,
            data: (0..40 + usize::from(id) * 3)
                .map(|i| (i as u8).wrapping_mul(31).wrapping_add(id as u8))
                .collect(),
            properties: [&[ISPE], properties].concat(),
            in_idat: false,
            data_reference: 0,
        });
        self.items.last_mut().unwrap()
    }

    fn reference(&mut self, kind: &[u8; 4], from: u16, to: &[u16]) {
        self.references.push((*kind, from, to.to_vec()));
    }

    /// An `Exif` item that describes the primary item and says `orientation`.
    fn exif(&mut self, id: u16, value: u16, big: bool) {
        let u16_b = |v: u16| {
            if big {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            }
        };
        let u32_b = |v: u32| {
            if big {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            }
        };
        let mut data = 6u32.to_be_bytes().to_vec();
        data.extend(b"Exif\0\0");
        data.extend(if big { b"MM" } else { b"II" });
        data.extend(u16_b(42));
        data.extend(u32_b(8));
        data.extend(u16_b(1));
        data.extend(u16_b(0x0112));
        data.extend(u16_b(3));
        data.extend(u32_b(1));
        data.extend(u16_b(value));
        data.extend([0, 0]);
        data.extend(u32_b(0));
        self.item(id, b"Exif", &[]).data = data;
        let primary = self.primary;
        self.reference(b"cdsc", id, &[primary]);
    }

    fn build(&self) -> Vec<u8> {
        let ftyp = bx(b"ftyp", b"heic\0\0\0\0heicmif1");
        let data: Vec<u8> = self
            .items
            .iter()
            .filter(|i| !i.in_idat)
            .flat_map(|i| i.data.clone())
            .collect();
        let mdat = bx(b"mdat", &data);
        let data_at = if self.meta_after_data {
            ftyp.len() + 8
        } else {
            ftyp.len() + self.meta(0).len() + 8
        };
        let meta = self.meta(data_at);
        let top = self.at_top.concat();
        if self.meta_after_data {
            [ftyp, mdat, meta, top].concat()
        } else {
            [ftyp, meta, mdat, top].concat()
        }
    }

    fn meta(&self, data_at: usize) -> Vec<u8> {
        let count = (self.items.len() as u16).to_be_bytes();
        let version = u8::from(self.items.iter().any(|i| i.in_idat));
        let mut iloc = vec![
            self.offset_size << 4 | 4,
            self.base_size << 4,
            count[0],
            count[1],
        ];
        let mut iinf = count.to_vec();
        let mut ipma = [&[0, 0], count.as_slice()].concat();
        let mut idat = Vec::new();
        let mut at = data_at as u64;
        let number = |v: u64, size: u8| v.to_be_bytes()[8 - usize::from(size)..].to_vec();
        for item in &self.items {
            let id = item.id.to_be_bytes();
            let position = if item.in_idat { idat.len() as u64 } else { at };
            iloc.extend(id);
            if version == 1 {
                iloc.extend([0, u8::from(item.in_idat)]);
            }
            iloc.extend(item.data_reference.to_be_bytes());
            // With a base, the offset is the part of the position it does not say.
            let (base, offset) = match (self.base_size, self.offset_size) {
                (0, _) => (0, position),
                (_, 0) => (position, 0),
                _ => (position.min(7), position - position.min(7)),
            };
            iloc.extend(number(base, self.base_size));
            iloc.extend([0, 1]);
            iloc.extend(number(offset, self.offset_size));
            iloc.extend((item.data.len() as u32).to_be_bytes());
            if item.in_idat {
                idat.extend(&item.data);
            } else {
                at += item.data.len() as u64;
            }
            iinf.extend(full(
                b"infe",
                2,
                0,
                &[id.as_slice(), &[0, 0], &item.kind, &[0]].concat(),
            ));
            ipma.extend(id);
            ipma.push(item.properties.len() as u8);
            for property in &item.properties {
                if self.wide {
                    ipma.extend((property | 0x8000).to_be_bytes());
                } else {
                    ipma.push(*property as u8 | 0x80);
                }
            }
        }
        let iprp = [
            bx(b"ipco", &self.properties.concat()),
            full(b"ipma", 0, u8::from(self.wide), &ipma),
        ]
        .concat();
        let mut iref = Vec::new();
        for (kind, from, to) in &self.references {
            let numbers: Vec<u8> = [*from, to.len() as u16]
                .iter()
                .chain(to)
                .flat_map(|n| n.to_be_bytes())
                .collect();
            iref.extend(bx(kind, &numbers));
        }
        let mut boxes = vec![
            full(b"hdlr", 0, 0, b"\0\0\0\0pict\0\0\0\0\0\0\0\0\0\0\0\0\0"),
            full(b"pitm", 0, 0, &self.primary.to_be_bytes()),
            full(b"iloc", version, 0, &iloc),
            full(b"iinf", 0, 0, &iinf),
            full(b"iref", 0, 0, &iref),
            bx(b"iprp", &iprp),
        ];
        if !idat.is_empty() {
            boxes.push(bx(b"idat", &idat));
        }
        boxes.extend(self.in_meta.clone());
        full(b"meta", 0, 0, &boxes.concat())
    }
}

/// A picture in four tiles with its thumbnail and gain map, as a phone writes them. `irot` of
/// the picture, the thumbnail and the map: `None` for no property; equal numbers in `shared`
/// make one property of them.
fn phone(irot: [Option<u8>; 3], shared: bool, imir: Option<u8>) -> File {
    let mut file = File::new();
    file.primary = 5;
    let mut made: Vec<(u8, u16)> = Vec::new();
    let mirror = imir.map(|axis| file.property(b"imir", axis));
    let lists: Vec<Vec<u16>> = irot
        .iter()
        .map(|value| {
            let turn = value.map(|v| match made.iter().find(|m| shared && m.0 == v) {
                Some(m) => m.1,
                None => {
                    let number = file.property(b"irot", v);
                    made.push((v, number));
                    number
                }
            });
            turn.into_iter().chain(mirror).collect()
        })
        .collect();
    for tile in 1..=4 {
        file.item(tile, b"hvc1", &[]);
    }
    file.item(5, b"grid", &lists[0]);
    file.item(6, b"hvc1", &lists[1]);
    file.item(7, b"hvc1", &lists[2]);
    file.reference(b"dimg", 5, &[1, 2, 3, 4]);
    file.reference(b"thmb", 6, &[5]);
    file.reference(b"auxl", 7, &[5]);
    file
}

// Reading a file back.

fn inner<'a>(data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    mem_boxes(data, 1000)
        .into_iter()
        .find(|b| &b.0 == kind)
        .map(|b| b.1)
}

/// The data of every item of the file, by its number.
fn item_data(bytes: &[u8]) -> BTreeMap<u32, Vec<u8>> {
    let meta = &inner(bytes, b"meta").unwrap()[4..];
    let idat = inner(meta, b"idat").unwrap_or_default();
    let iloc = parse_iloc(inner(meta, b"iloc").unwrap());
    assert!(iloc.complete);
    iloc.locations
        .iter()
        .map(|l| {
            let data = l
                .extents
                .iter()
                .flat_map(|e| {
                    let from = if l.method == 1 { idat } else { bytes };
                    let at = (l.base + e.offset) as usize;
                    from[at..at + e.length as usize].to_vec()
                })
                .collect();
            (l.id, data)
        })
        .collect()
}

/// The `irot` and `imir` of every item, in the order of its properties.
fn turns_of(bytes: &[u8]) -> BTreeMap<u32, Vec<([u8; 4], u8)>> {
    let meta = &inner(bytes, b"meta").unwrap()[4..];
    let iprp = inner(meta, b"iprp").unwrap();
    let properties = mem_boxes(inner(iprp, b"ipco").unwrap(), 1000);
    let ipma = inner(iprp, b"ipma").unwrap();
    crate::image::heif::associations(ipma)
        .map(|entry| {
            let list = entry
                .numbers
                .iter()
                .map(|n| properties[crate::image::heif::property_number(*n, ipma) - 1])
                .filter(|p| matches!(&p.0, b"irot" | b"imir"))
                .map(|p| (p.0, p.1[0]))
                .collect();
            (entry.item, list)
        })
        .collect()
}

/// The orientation of the item `id`.
fn item_orientation(bytes: &[u8], id: u32) -> u8 {
    let list = &turns_of(bytes)[&id];
    let value = |kind: &[u8; 4]| list.iter().find(|p| &p.0 == kind).map(|p| p.1);
    orientation(
        value(b"irot").unwrap_or(0) & 3,
        value(b"imir").map(|v| v & 1),
    )
}

fn primary_orientation(bytes: &[u8]) -> u8 {
    main_picture(&mut Cursor::new(bytes), bytes.len() as u64)
        .unwrap()
        .orientation
}

fn write(dir: &Path, bytes: &[u8]) -> PathBuf {
    let path = dir.join("a.heic");
    std::fs::write(&path, bytes).unwrap();
    path
}

fn save(path: &Path, new: u8) -> Result<Saved, SaveError> {
    save_orientation(path, FileIdentity::of(path).unwrap(), new)
}

fn only_the_file(dir: &Path) {
    let names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names.len(), 1, "a copy was left behind: {names:?}");
}

/// Saves `turns` quarter turns of `bytes`; the file after it and what the save did.
fn turned(dir: &Path, bytes: &[u8], turns: u32) -> (Vec<u8>, Saved) {
    let path = write(dir, bytes);
    let new = compose(primary_orientation(bytes), turns);
    let saved = save(&path, new).unwrap_or_else(|e| panic!("turn {turns}: {e}"));
    let after = std::fs::read(&path).unwrap();
    assert_eq!(primary_orientation(&after), new);
    assert_eq!(saved.identity, FileIdentity::of(&path).unwrap());
    assert_eq!(
        saved.inserted as usize,
        after.len() - bytes.len(),
        "what was inserted"
    );
    only_the_file(dir);
    (after, saved)
}

fn differing(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).filter(|(a, b)| a != b).count()
}

/// The items turned by the same quarter turns, each from its own orientation, and no data moved.
fn assert_turned(before: &[u8], after: &[u8], turns: u32, items: &[u32]) {
    let lists = turns_of(before);
    for id in lists.keys() {
        let old = item_orientation(before, *id);
        let expected = if items.contains(id) {
            compose(old, turns)
        } else {
            old
        };
        assert_eq!(item_orientation(after, *id), expected, "item {id}");
    }
    assert_eq!(item_data(before), item_data(after), "the data of the items");
}

const MIRRORS: [Option<u8>; 3] = [None, Some(0), Some(1)];

#[test]
fn a_shared_turn_of_a_phone_picture_is_one_byte_in_place() {
    let dir = tempfile::tempdir().unwrap();
    for value in 0..4u8 {
        for imir in MIRRORS {
            for turns in 0..4 {
                let bytes = phone([Some(value); 3], true, imir).build();
                let (after, saved) = turned(dir.path(), &bytes, turns);
                assert_eq!(differing(&bytes, &after), usize::from(turns > 0));
                assert_eq!(saved.unchanged, turns == 0);
                assert_turned(&bytes, &after, turns, &[5, 6, 7]);
            }
        }
    }
}

#[test]
fn separate_turns_of_thumbnail_and_map_each_turn_from_their_own_value() {
    let dir = tempfile::tempdir().unwrap();
    for values in [[1, 1, 1], [3, 0, 3], [0, 2, 1]] {
        for imir in MIRRORS {
            for turns in 1..4 {
                let bytes = phone(values.map(Some), false, imir).build();
                let (after, _) = turned(dir.path(), &bytes, turns);
                assert_eq!(differing(&bytes, &after), 3);
                assert_turned(&bytes, &after, turns, &[5, 6, 7]);
            }
        }
    }
}

#[test]
fn turning_four_times_gives_back_the_original_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let mut file = phone([Some(3), Some(3), Some(1)], true, Some(1));
    file.exif(8, u16::from(orientation(3, Some(1))), true);
    let bytes = file.build();
    let mut now = bytes.clone();
    for _ in 0..4 {
        now = turned(dir.path(), &now, 1).0;
    }
    assert_eq!(now, bytes);
}

#[test]
fn the_exif_orientation_follows_only_when_it_says_what_the_picture_did() {
    let dir = tempfile::tempdir().unwrap();
    for big in [false, true] {
        for left in [0u8, 3] {
            for same in [true, false] {
                let old = orientation(left, None);
                let said = if same { old } else { 3 };
                for meta_after_data in [false, true] {
                    let mut file = phone([Some(left); 3], true, None);
                    file.exif(8, u16::from(said), big);
                    file.meta_after_data = meta_after_data;
                    let bytes = file.build();
                    let (after, _) = turned(dir.path(), &bytes, 1);
                    let exif = item_data(&after)[&8].clone();
                    let value = &exif[exif.len() - 8..exif.len() - 6];
                    let value = if big {
                        u16::from_be_bytes([value[0], value[1]])
                    } else {
                        u16::from_le_bytes([value[0], value[1]])
                    };
                    let expected = if same { compose(old, 1) } else { said };
                    assert_eq!(value, u16::from(expected), "left {left} same {same}");
                    assert_eq!(differing(&bytes, &after), 1 + usize::from(same));
                }
            }
        }
    }
}

/// Every form of the positions of `iloc`, of the associations, and both places of `meta`.
fn forms(file: &File) -> Vec<File> {
    let mut all = Vec::new();
    for (offset_size, base_size) in [(4, 0), (4, 4), (0, 4), (8, 8), (8, 0)] {
        for wide in [false, true] {
            for meta_after_data in [false, true] {
                let mut form = file.clone();
                form.offset_size = offset_size;
                form.base_size = base_size;
                form.wide = wide;
                form.meta_after_data = meta_after_data;
                all.push(form);
            }
        }
    }
    all
}

#[test]
fn a_picture_without_a_turn_gets_one_in_a_copy() {
    let dir = tempfile::tempdir().unwrap();
    for imir in MIRRORS {
        let mut file = phone([None; 3], false, imir);
        file.exif(8, u16::from(orientation(0, imir)), false);
        // Data that does not move: inside `meta`, and a box after `meta` that is left alone.
        file.item(9, b"mime", &[]).in_idat = true;
        file.at_top.push(bx(b"free", &[0; 32]));
        for form in forms(&file) {
            let bytes = form.build();
            for turns in 1..4 {
                let (after, saved) = turned(dir.path(), &bytes, turns);
                // The box of the property and a number for each of the three items.
                let width = if form.wide { 2 } else { 1 };
                assert_eq!(saved.inserted, 9 + 3 * width, "{form:?}");
                let meta_end = if form.meta_after_data {
                    bytes.len() - 40
                } else {
                    let ftyp = 24;
                    ftyp + u32::from_be_bytes(bytes[ftyp..ftyp + 4].try_into().unwrap()) as usize
                };
                assert_eq!(saved.inserted_at as usize, meta_end);
                assert_eq!(
                    &after[meta_end + saved.inserted as usize..].len(),
                    &(bytes.len() - meta_end)
                );
                let mut expected = item_data(&bytes);
                let exif = expected.get_mut(&8).unwrap();
                let at = exif.len() - 8;
                let new = compose(orientation(0, imir), turns);
                exif[at..at + 2].copy_from_slice(&u16::from(new).to_le_bytes());
                assert_eq!(item_data(&after), expected, "{form:?}");
                for id in [5, 6, 7] {
                    assert_eq!(item_orientation(&after, id), new, "item {id}");
                    let list = &turns_of(&after)[&id];
                    assert_eq!(&list[0].0, b"irot", "before the mirror");
                }
                for id in [1, 2, 3, 4, 8, 9] {
                    assert!(turns_of(&after)[&id].is_empty());
                }
                // Turned again, it is one byte in place.
                let (again, saved) = turned(dir.path(), &after, 1);
                assert_eq!(saved.inserted, 0);
                assert_eq!(differing(&after, &again), 2);
            }
        }
    }
}

#[test]
fn a_map_without_a_turn_gets_one_when_the_picture_is_upright() {
    let dir = tempfile::tempdir().unwrap();
    // The picture says 0, the map says nothing.
    let bytes = phone([Some(0), None, None], false, None).build();
    let (after, saved) = turned(dir.path(), &bytes, 1);
    assert_eq!(saved.inserted, 9 + 2);
    assert_turned(&bytes, &after, 1, &[5, 6, 7]);
    // A thumbnail alone does not make a copy.
    let bytes = phone([Some(0), None, Some(0)], true, None).build();
    let (after, saved) = turned(dir.path(), &bytes, 1);
    assert_eq!(saved.inserted, 0);
    assert_eq!(differing(&bytes, &after), 1);
    assert_turned(&bytes, &after, 1, &[5, 7]);
    // A picture already turned: what has no turn is left alone.
    let bytes = phone([Some(3), None, None], false, None).build();
    let (after, saved) = turned(dir.path(), &bytes, 1);
    assert_eq!(saved.inserted, 0);
    assert_turned(&bytes, &after, 1, &[5]);
}

/// A `tmap` picture (9) made of the main one and a gain map (8) nothing else refers to.
fn tone_mapped(map: Option<u8>, tone: Option<u8>) -> File {
    let mut file = phone([Some(0); 3], true, None);
    for (id, kind, value) in [(8, b"hvc1", map), (9, b"tmap", tone)] {
        let turn = value.map(|v| file.property(b"irot", v));
        file.item(id, kind, turn.as_slice());
    }
    file.reference(b"dimg", 9, &[5, 8]);
    file
}

#[test]
fn a_tone_mapped_picture_turns_with_the_map_it_is_made_of() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = tone_mapped(Some(0), Some(0)).build();
    let (after, saved) = turned(dir.path(), &bytes, 1);
    assert_eq!(saved.inserted, 0);
    assert_turned(&bytes, &after, 1, &[5, 6, 7, 8, 9]);
    // The map gets the turn it does not have.
    let bytes = tone_mapped(None, Some(0)).build();
    let (after, saved) = turned(dir.path(), &bytes, 1);
    assert_eq!(saved.inserted, 9 + 1);
    assert_turned(&bytes, &after, 1, &[5, 6, 7, 8, 9]);
}

#[test]
fn another_picture_derived_from_the_main_one_is_not_turned_twice() {
    let dir = tempfile::tempdir().unwrap();
    let mut file = phone([Some(3); 3], true, None);
    let own = file.property(b"irot", 1);
    file.item(9, b"iden", &[own]);
    file.reference(b"dimg", 9, &[5]);
    let bytes = file.build();
    let (after, _) = turned(dir.path(), &bytes, 1);
    assert_turned(&bytes, &after, 1, &[5, 6, 7]);
}

fn refused(dir: &Path, bytes: &[u8], what: &str) {
    let path = write(dir, bytes);
    for new in [1, 3, 6] {
        let saved = save(&path, new);
        match saved {
            Ok(saved) => assert!(saved.unchanged, "{what}: saved {new}"),
            Err(e) => assert!(matches!(e, SaveError::Refused(_)), "{what}: {e}"),
        }
        assert_eq!(std::fs::read(&path).unwrap(), bytes, "{what}");
    }
    assert!(
        matches!(save(&path, 6), Err(SaveError::Refused(_))),
        "{what}"
    );
    only_the_file(dir);
}

#[test]
fn a_heic_that_is_not_safe_to_change_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let turned = || phone([Some(1); 3], true, None);
    let plain = || phone([None; 3], false, None);

    // Readers do not agree on whether it is shown turned.
    let file = tone_mapped(Some(0), None);
    refused(dir, &file.build(), "a tone-mapped picture without a turn");

    let mut file = turned();
    let irot = file.items[4].properties[1];
    file.item(9, b"hvc1", &[irot]);
    refused(dir, &file.build(), "a turn shared with another picture");

    let mut file = turned();
    let irot = file.items[4].properties[1];
    file.items[0].properties.push(irot);
    refused(dir, &file.build(), "a tile with a turn");

    let mut file = turned();
    let own = file.property(b"irot", 1);
    file.items[0].properties.push(own);
    refused(dir, &file.build(), "a tile with a turn of its own");

    // A quarter turn of a mirrored item goes the other way: one value cannot serve both. A half
    // turn is the same for both.
    let mut shared = turned();
    let mut alone = plain();
    for (file, what) in [
        (&mut shared, "one property, two mirrors"),
        (&mut alone, "one new property, two mirrors"),
    ] {
        let mirror = file.property(b"imir", 0);
        file.items[6].properties.push(mirror);
        let bytes = file.build();
        let loaded = primary_orientation(&bytes);
        let path = write(dir, &bytes);
        for turns in [1, 3] {
            let saved = save(&path, compose(loaded, turns));
            assert!(matches!(saved, Err(SaveError::Refused(_))), "{what}");
            assert_eq!(std::fs::read(&path).unwrap(), bytes, "{what}");
        }
        assert!(save(&path, compose(loaded, 2)).is_ok(), "{what}");
    }

    let mut file = File::new();
    let mirror = file.property(b"imir", 0);
    let irot = file.property(b"irot", 1);
    file.item(1, b"hvc1", &[mirror, irot]);
    refused(dir, &file.build(), "the mirror before the turn");

    for ids in [[5u32, 10], [10, 5]] {
        let mut file = turned();
        let group: Vec<u8> = [90u32, 2, ids[0], ids[1]]
            .iter()
            .flat_map(|n| n.to_be_bytes())
            .collect();
        file.in_meta.push(bx(b"grpl", &full(b"ster", 0, 0, &group)));
        refused(dir, &file.build(), "a stereo pair");
    }

    let mut file = turned();
    file.item(6, b"hvc1", &[]);
    refused(dir, &file.build(), "two entries of one item");

    let mut file = turned();
    file.primary = 30;
    refused(dir, &file.build(), "no such main item");

    let mut file = plain();
    file.items[2].data_reference = 1;
    refused(dir, &file.build(), "data in another file");

    let mut file = plain();
    file.at_top.push(bx(b"moov", &[0; 8]));
    refused(dir, &file.build(), "a movie");

    let mut file = turned();
    let meta = file.meta(0);
    file.at_top.push(meta);
    refused(dir, &file.build(), "two meta boxes");

    let mut file = plain();
    while file.properties.len() < 127 {
        file.property(b"free", 0);
    }
    refused(dir, &file.build(), "no number left in a narrow association");
    let mut file = plain();
    while file.properties.len() < 127 {
        file.property(b"free", 0);
    }
    file.wide = true;
    let path = write(dir, &file.build());
    assert!(save(&path, 6).is_ok(), "a wide one has room");

    let mut bytes = turned().build();
    bytes.extend(bx(b"free", &[0; 8]));
    let end = bytes.len();
    bytes[end - 13] = 200;
    refused(dir, &bytes, "a box past the end");

    // `meta` with a 64 bit size, and one that goes to the end of the file.
    let mut file = plain();
    file.meta_after_data = true;
    let bytes = file.build();
    let at = bytes.windows(4).position(|w| w == b"meta").unwrap() - 4;
    let mut open = bytes.clone();
    open[at..at + 4].copy_from_slice(&[0; 4]);
    refused(dir, &open, "meta with no size");
    let mut wide = bytes[..at].to_vec();
    wide.extend([0, 0, 0, 1]);
    wide.extend(b"meta");
    wide.extend(((bytes.len() - at + 8) as u64).to_be_bytes());
    wide.extend(&bytes[at + 8..]);
    refused(dir, &wide, "meta with a 64 bit size");

    // An item whose data lies inside `meta`.
    let mut bytes = plain().build();
    let iloc = bytes.windows(4).position(|w| w == b"iloc").unwrap();
    // version and flags, sizes, count, then: id, data reference, count of extents, offset.
    let offset = iloc + 4 + 4 + 4 + 6;
    bytes[offset..offset + 4].copy_from_slice(&40u32.to_be_bytes());
    refused(dir, &bytes, "data inside meta");

    let avif = heif(
        Codec::Av1,
        false,
        Turned {
            left_turns: 1,
            mirror: None,
        },
    );
    refused(dir, &avif, "AVIF");
}

#[test]
fn a_heic_cut_or_damaged_anywhere_never_panics_and_is_left_alone_when_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut random = move |n: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % n as u64) as usize
    };
    let mut with_exif = phone([Some(1); 3], true, Some(0));
    with_exif.exif(8, u16::from(orientation(1, Some(0))), true);
    let mut plain = phone([None; 3], false, None);
    plain.exif(8, 1, false);
    plain.base_size = 4;
    for file in [with_exif, plain] {
        let whole = file.build();
        let new = compose(primary_orientation(&whole), 1);
        let mut cases: Vec<Vec<u8>> = (0..whole.len()).map(|n| whole[..n].to_vec()).collect();
        for _ in 0..1500 {
            let mut damaged = whole.clone();
            for _ in 0..=random(3) {
                // Mostly in the boxes, where the structure is.
                let at = random(damaged.len());
                damaged[at] = match random(3) {
                    0 => random(256) as u8,
                    1 => damaged[at].wrapping_add(1),
                    _ => 0,
                };
            }
            cases.push(damaged);
        }
        for bytes in cases {
            let path = write(dir.path(), &bytes);
            match save(&path, new) {
                Ok(_) => assert_eq!(crate::image::sniff(&path).map(|s| s.orientation), Some(new)),
                Err(_) => assert_eq!(std::fs::read(&path).unwrap(), bytes),
            }
            only_the_file(dir.path());
        }
    }
}

// The files of the common builder, which hold real pictures.

/// The thumbnail of a picture in tiles has the properties of a tile: no mirror. Beside a mirrored
/// picture without a turn, one new property cannot turn both by a quarter.
fn refuses(tiles: bool, turned_as: Turned, turns: u32) -> bool {
    tiles && turned_as.left_turns == 0 && turned_as.mirror.is_some() && turns != 2
}

fn refused_turn(dir: &Path, bytes: &[u8], turns: u32) {
    let path = write(dir, bytes);
    let saved = save(&path, compose(primary_orientation(bytes), turns));
    assert!(matches!(saved, Err(SaveError::Refused(_))), "{saved:?}");
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    only_the_file(dir);
}

#[test]
fn every_turn_of_whole_and_tiled_pictures_is_saved() {
    let dir = tempfile::tempdir().unwrap();
    for tiles in [false, true] {
        for turned_as in Turned::all() {
            for turns in 1..4 {
                let bytes = heif(Codec::Hevc, tiles, turned_as);
                if refuses(tiles, turned_as, turns) {
                    refused_turn(dir.path(), &bytes, turns);
                    continue;
                }
                let (after, saved) = turned(dir.path(), &bytes, turns);
                assert_eq!(
                    saved.inserted > 0,
                    turned_as.left_turns == 0,
                    "{turned_as:?}"
                );
                assert_eq!(item_data(&bytes), item_data(&after));
            }
        }
    }
}

#[test]
fn the_gain_map_is_found_after_the_save_and_is_the_same_picture() {
    let dir = tempfile::tempdir().unwrap();
    for tiles in [false, true] {
        for turned_as in Turned::all() {
            for turns in 1..4 {
                let bytes = gain_map_heif(tiles, turned_as, GainMap::default());
                if refuses(tiles, turned_as, turns) {
                    refused_turn(dir.path(), &bytes, turns);
                    continue;
                }
                let path = write(dir.path(), &bytes);
                let before = find_gain_map(&path, &meta::read(&path)).unwrap();
                let (after, _) = turned(dir.path(), &bytes, turns);
                let found = find_gain_map(&path, &meta::read(&path))
                    .unwrap_or_else(|| panic!("tiles {tiles} {turned_as:?} turned {turns}"));
                assert_eq!(found.place, before.place);
                assert_eq!(found.params, before.params);
                assert_eq!(item_data(&bytes), item_data(&after));
                let map = apple_gain_map(&mut Cursor::new(&after), after.len() as u64).unwrap();
                assert_eq!(map.item, 7);
            }
        }
    }
}

#[test]
fn the_clip_of_a_heic_is_found_after_the_save() {
    let dir = tempfile::tempdir().unwrap();
    let clip = bx(b"ftyp", b"isom\0\0\0\0isom");
    let mut file = phone([None; 3], false, None);
    file.at_top.push(bx(b"mpvd", &clip));
    let bytes = file.build();
    let path = write(dir.path(), &bytes);
    let Some(MotionSource::Embedded { offset, len }) = find_motion(&path, &meta::read(&path))
    else {
        panic!("no clip");
    };
    let (after, saved) = turned(dir.path(), &bytes, 1);
    let found = find_motion(&path, &meta::read(&path));
    assert!(
        matches!(found, Some(MotionSource::Embedded { offset: o, len: l })
            if o == offset + saved.inserted && l == len),
        "{found:?}"
    );
    assert_eq!(&after[(offset + saved.inserted) as usize..], &clip[..]);
}

#[test]
fn a_write_in_place_that_fails_leaves_the_file_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = phone([Some(1); 3], true, None).build();
    let path = write(dir.path(), &bytes);
    let identity = FileIdentity::of(&path).unwrap();
    let patch = |at: usize, old: u8| Patch {
        at: at as u64,
        old: vec![old],
        new: vec![old ^ 1],
    };
    // What is written does not read back: every byte is put back.
    let patches = [patch(30, bytes[30]), patch(90, bytes[90])];
    let failed = write_in_place(&path, identity, &patches, &|| false);
    assert!(matches!(failed, Err(SaveError::Io(_))), "{failed:?}");
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    // A byte that is not the one that was read: nothing is written.
    let identity = FileIdentity::of(&path).unwrap();
    let patches = [patch(30, bytes[30]), patch(90, bytes[90] ^ 7)];
    let failed = write_in_place(&path, identity, &patches, &|| true);
    assert!(matches!(failed, Err(SaveError::Changed)), "{failed:?}");
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[cfg(windows)]
#[test]
fn a_heic_that_cannot_be_opened_for_writing_is_left_as_it_was() {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().unwrap();
    for bytes in [
        phone([Some(1); 3], true, None).build(),
        phone([None; 3], false, None).build(),
    ] {
        let path = write(dir.path(), &bytes);
        // Others may read it, and nothing else.
        let held = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        let saved = save(&path, 3);
        assert!(saved.is_err(), "{saved:?}");
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        only_the_file(dir.path());
        drop(held);
        assert!(save(&path, 3).is_ok());
    }
}

/// The phone photos of `LANTERNA_HDR_SAMPLES/telefoni`, on copies: every turn is saved without
/// touching the data of any item, or the file is refused.
#[test]
#[ignore = "needs LANTERNA_HDR_SAMPLES"]
fn real_phone_photos_are_turned_or_refused() {
    let Some(folder) = std::env::var_os("LANTERNA_HDR_SAMPLES") else {
        return;
    };
    let mut photos: Vec<_> = std::fs::read_dir(PathBuf::from(folder).join("telefoni"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    photos.sort();
    let dir = tempfile::tempdir().unwrap();
    // With a libmpv, the stored picture of every saved file is decoded and compared too.
    let lib =
        std::env::var_os("LANTERNA_MPV_DLL").map(|dll| MpvLib::load(Path::new(&dll)).unwrap());
    let work = tempfile::tempdir().unwrap();
    let stored = |path: &Path| {
        let sniffed = crate::image::sniff(path).unwrap();
        let cancel = AtomicBool::new(false);
        lib.as_ref().map(|lib| {
            decoder::decode(
                lib,
                path,
                &sniffed,
                Which::Main,
                false,
                work.path(),
                &cancel,
            )
            .unwrap()
            .pixels
        })
    };
    for photo in photos {
        let name = photo.file_name().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::read(&photo).unwrap();
        let path = dir.path().join(&name);
        let loaded = primary_orientation(&bytes);
        std::fs::write(&path, &bytes).unwrap();
        let had_map = find_gain_map(&path, &meta::read(&path));
        let pixels = stored(&path);
        let mut lines = Vec::new();
        for turns in 1..4u32 {
            std::fs::write(&path, &bytes).unwrap();
            let began = Instant::now();
            match save(&path, compose(loaded, turns)) {
                Ok(saved) => {
                    let took = began.elapsed();
                    let after = std::fs::read(&path).unwrap();
                    assert_eq!(
                        primary_orientation(&after),
                        compose(loaded, turns),
                        "{name}"
                    );
                    let (old, new) = (item_data(&bytes), item_data(&after));
                    assert_eq!(old.len(), new.len());
                    let mut exif_bytes = 0;
                    for (id, data) in &old {
                        let changed = differing(data, &new[id]);
                        assert!(changed <= 2, "{name}: item {id}");
                        exif_bytes += changed;
                    }
                    assert!(exif_bytes <= 2, "{name}");
                    let map = find_gain_map(&path, &meta::read(&path));
                    assert_eq!(
                        map.as_ref().map(|m| &m.place),
                        had_map.as_ref().map(|m| &m.place),
                        "{name}: the gain map"
                    );
                    if turns == 1 {
                        assert!(stored(&path) == pixels, "{name}: the stored pixels");
                    }
                    let how = if saved.inserted > 0 {
                        format!("rewrite (+{})", saved.inserted)
                    } else {
                        format!("in place ({} bytes)", differing(&bytes, &after))
                    };
                    lines.push(format!("turn {turns}: {how} in {took:?}"));
                }
                Err(e) => {
                    assert_eq!(std::fs::read(&path).unwrap(), bytes, "{name}");
                    lines.push(format!("turn {turns}: {e}"));
                }
            }
        }
        // Four turns in a row, each saved on top of the one before.
        std::fs::write(&path, &bytes).unwrap();
        let mut now = loaded;
        let mut inserted = 0;
        let mut all = true;
        for _ in 0..4 {
            now = compose(now, 1);
            match save(&path, now) {
                Ok(saved) => inserted += saved.inserted,
                Err(_) => all = false,
            }
        }
        if all && inserted == 0 {
            // An EXIF block that did not say what the picture did follows it from the turn on
            // that makes them agree: then it, and it alone, ends up different.
            let after = std::fs::read(&path).unwrap();
            let differ = differing(&bytes, &after);
            let (old, made) = (item_data(&bytes), item_data(&after));
            let exif = exif_item(&bytes);
            for (id, data) in &old {
                assert!(data == &made[id] || Some(*id) == exif, "{name}: item {id}");
            }
            let in_exif = exif.map_or(0, |id| differing(&old[&id], &made[&id]));
            assert_eq!(differ, in_exif, "{name}: four turns");
            if differ > 0 {
                lines.push(format!(
                    "four turns: the EXIF alone now agrees ({differ} byte)"
                ));
            }
        }
        only_the_file_in(dir.path(), &path);
        eprintln!(
            "{name} ({} bytes, {:?} pixels, orientation {loaded}, gain map {}): {}",
            bytes.len(),
            pixels.as_ref().map(|p| (p.width(), p.height())),
            had_map.is_some(),
            lines.join("; ")
        );
        std::fs::remove_file(&path).unwrap();
        // The photo we copied from was not touched.
        assert_eq!(std::fs::read(&photo).unwrap(), bytes);
    }
}

/// The number of the `Exif` item of the file.
fn exif_item(bytes: &[u8]) -> Option<u32> {
    let meta = &inner(bytes, b"meta")?[4..];
    let items = parse_iinf(inner(meta, b"iinf")?);
    items.iter().find(|i| &i.kind == b"Exif").map(|i| i.id)
}

fn only_the_file_in(dir: &Path, path: &Path) {
    let names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(names, [path.to_path_buf()]);
}
