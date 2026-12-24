use std::io::Cursor;

use super::{Main, TileColours, main_picture};

#[allow(dead_code, clippy::duplicate_mod)]
#[path = "../../../tests/common/icc.rs"]
mod icc;

fn bx(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let size = (payload.len() as u32 + 8).to_be_bytes();
    [&size, kind.as_slice(), payload].concat()
}

/// A file whose main picture is item `id`, with the properties of `boxes` and `numbers` of them given
/// to it; another item has the first property. `wide`: the long forms of every list.
fn file(id: u8, kind: &[u8; 4], boxes: &[Vec<u8>], numbers: &[u8], wide: bool) -> Vec<u8> {
    let v = u8::from(wide);
    let id_of = |id: u8| -> Vec<u8> { if wide { vec![0, 0, 0, id] } else { vec![0, id] } };
    let infe = |id: u8, kind: &[u8; 4]| {
        bx(
            b"infe",
            &[&[2 + v, 0, 0, 0], id_of(id).as_slice(), &[0, 0], kind, &[0]].concat(),
        )
    };
    let count: &[u8] = if wide { &[0, 0, 0, 2] } else { &[0, 2] };
    let iinf = [
        &[v, 0, 0, 0],
        count,
        &infe(id + 1, b"hvc1"),
        &infe(id, kind),
    ]
    .concat();
    let entry = |id: u8, numbers: &[u8]| {
        let mut out = [id_of(id), vec![numbers.len() as u8]].concat();
        for n in numbers {
            out.extend(if wide { vec![0x80, *n] } else { vec![0x80 | n] });
        }
        out
    };
    let ipma = [
        &[v, 0, 0, v, 0, 0, 0, 2],
        entry(id + 1, &[1]).as_slice(),
        &entry(id, numbers),
    ]
    .concat();
    let iprp = [bx(b"ipco", &boxes.concat()), bx(b"ipma", &ipma)].concat();
    let meta = [
        vec![0; 4],
        bx(b"pitm", &[vec![v, 0, 0, 0], id_of(id)].concat()),
        bx(b"iinf", &iinf),
        bx(b"iprp", &iprp),
    ]
    .concat();
    [bx(b"ftyp", b"heic\0\0\0\0"), bx(b"meta", &meta)].concat()
}

fn read(bytes: &[u8]) -> Option<Main> {
    main_picture(&mut Cursor::new(bytes), bytes.len() as u64)
}

#[test]
fn the_turn_and_the_mirror_of_the_main_picture_are_found() {
    let turn = |n: u8| bx(b"irot", &[n]);
    let mirror = |n: u8| bx(b"imir", &[n]);
    for wide in [false, true] {
        // The first property is the turn of the other item.
        let of = |boxes: &[Vec<u8>], numbers: &[u8]| {
            let boxes = [&[turn(2)], boxes].concat();
            let main = read(&file(7, b"hvc1", &boxes, numbers, wide)).unwrap();
            assert_eq!(main.tiles, None);
            main.orientation
        };
        assert_eq!(of(&[], &[]), 1);
        assert_eq!([1, 2, 3].map(|n| of(&[turn(n)], &[2])), [8, 3, 6]);
        for (axis, expected) in [(0, [4, 5, 2, 7]), (1, [2, 7, 4, 5])] {
            assert_eq!(of(&[mirror(axis)], &[2]), expected[0]);
            let turned = [1, 2, 3].map(|n| of(&[turn(n), mirror(axis)], &[2, 3]));
            assert_eq!(turned, expected[1..]);
        }
        // Numbers of no property.
        assert_eq!(of(&[turn(3)], &[0, 9, 2]), 6);
    }
}

#[test]
fn a_picture_made_of_others_is_known() {
    for (kind, tiled) in [(b"grid", true), (b"iovl", true), (b"av01", false)] {
        let bytes = file(3, kind, &[bx(b"irot", &[3])], &[1], false);
        let expected = Main {
            orientation: 6,
            tiles: tiled.then_some(TileColours::NOT_SAID),
        };
        assert_eq!(read(&bytes), Some(expected));
    }
}

/// The colours of a picture in tiles whose properties are `boxes`.
fn colours(boxes: &[Vec<u8>]) -> (u8, u8) {
    let numbers: Vec<u8> = (1..).take(boxes.len()).collect();
    let main = read(&file(3, b"grid", boxes, &numbers, false)).unwrap();
    let colours = main.tiles.unwrap();
    (colours.primaries, colours.transfer)
}

#[test]
fn the_colours_of_tiles_come_from_the_profile_and_else_from_the_code_points() {
    let points = |primaries: u8, transfer: u8| {
        bx(
            b"colr",
            &[&b"nclx"[..], &[0, primaries, 0, transfer, 0, 9, 0]].concat(),
        )
    };
    let profile = |icc: &[u8]| bx(b"colr", &[b"prof", icc].concat());
    let p3 = profile(&icc::matrix_profile(icc::P3, &icc::srgb_parametric()));
    assert_eq!(colours(&[]), (2, 2));
    assert_eq!(colours(&[points(9, 16)]), (9, 16));
    assert_eq!(colours(std::slice::from_ref(&p3)), (12, 13));
    assert_eq!(colours(&[p3.clone(), points(9, 16)]), (12, 13));
    assert_eq!(colours(&[points(9, 16), p3]), (12, 13));
    // A space mpv's filter has no name for, and no profile at all.
    let adobe = icc::matrix_profile(icc::ADOBE, &icc::gamma_curve(2.199_218_8));
    assert_eq!(colours(&[profile(&adobe)]), (2, 2));
    assert_eq!(colours(&[profile(b"nothing")]), (2, 2));
    assert_eq!(colours(&[bx(b"colr", b"nclx\0")]), (2, 2));
}

#[test]
fn colours_written_on_the_tiles_only_are_the_ones_of_the_picture() {
    let nclx = |primaries: u8| {
        let points = [0, primaries, 0, 13, 0, 9, 0];
        bx(b"colr", &[&b"nclx"[..], &points].concat())
    };
    // Item 4 has the first property; the picture is item 3.
    let of = |numbers: &[u8], references: &[u8], version: u8| {
        let boxes = [nclx(12), nclx(9)];
        let bytes = file(3, b"grid", &boxes, numbers, false);
        let iref = bx(b"iref", &[&[version, 0, 0, 0], references].concat());
        // At the end of `meta`, which is the last box.
        let start = 16;
        let mut bytes = [bytes, iref.clone()].concat();
        let size = u32::from_be_bytes(bytes[start..start + 4].try_into().unwrap());
        let size = size + iref.len() as u32;
        bytes[start..start + 4].copy_from_slice(&size.to_be_bytes());
        read(&bytes).unwrap().tiles.unwrap().primaries
    };
    let short = bx(b"dimg", &[0, 3, 0, 2, 0, 4, 0, 5]);
    let long = bx(b"dimg", &[0, 0, 0, 3, 0, 1, 0, 0, 0, 4]);
    let thumbnail = bx(b"thmb", &[0, 3, 0, 1, 0, 4]);
    let other = bx(b"dimg", &[0, 9, 0, 1, 0, 4]);
    assert_eq!(of(&[], &short, 0), 12);
    assert_eq!(of(&[], &long, 1), 12);
    assert_eq!(of(&[2], &short, 0), 9, "its own colours count first");
    assert_eq!(of(&[], &[thumbnail, other].concat(), 0), 2);
}

#[test]
fn the_filter_names_only_what_the_file_says() {
    let filter = |primaries, transfer, degrees| {
        TileColours {
            primaries,
            transfer,
        }
        .filter(degrees)
    };
    assert_eq!(filter(2, 2, 0), "format:rotate=0");
    assert_eq!(
        filter(12, 13, 90),
        "format:rotate=90:primaries=display-p3:gamma=srgb"
    );
    assert_eq!(
        filter(9, 18, 270),
        "format:rotate=270:primaries=bt.2020:gamma=hlg"
    );
    assert_eq!(filter(200, 16, 0), "format:rotate=0:gamma=pq");
}

#[test]
fn damaged_files_give_nothing_wrong_and_do_not_panic() {
    let bytes = file(3, b"grid", &[bx(b"irot", &[1])], &[1], true);
    for end in 0..bytes.len() {
        let cut = &bytes[..end];
        assert!(read(cut).is_none_or(|m| matches!(m.orientation, 1 | 8)));
    }
    for at in 0..bytes.len() {
        for value in [0, 0x7F, 0xFF] {
            let mut broken = bytes.clone();
            broken[at] = value;
            let _ = read(&broken);
        }
    }
}
