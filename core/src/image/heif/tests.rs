use std::io::Cursor;

use super::{Main, main_picture};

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
            assert!(!main.tiled);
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
            tiled,
        };
        assert_eq!(read(&bytes), Some(expected));
    }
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
