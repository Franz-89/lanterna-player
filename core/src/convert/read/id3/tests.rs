use std::fs;

use super::*;

/// A number of seven bits a byte.
fn seven(n: usize) -> [u8; 4] {
    [21, 14, 7, 0].map(|shift| ((n >> shift) & 0x7F) as u8)
}

fn frame(version: u8, id: &str, format: u8, data: &[u8]) -> Vec<u8> {
    let mut frame = id.as_bytes().to_vec();
    let size = data.len() as u32;
    match version {
        2 => frame.extend(&size.to_be_bytes()[1..]),
        3 => frame.extend(size.to_be_bytes()),
        _ => frame.extend(seven(data.len())),
    }
    if version > 2 {
        frame.extend([0, format]);
    }
    frame.extend(data);
    frame
}

fn tag(version: u8, flags: u8, body: &[u8]) -> Vec<u8> {
    let mut tag = b"ID3".to_vec();
    tag.extend([version, 0, flags]);
    tag.extend(seven(body.len()));
    tag.extend(body);
    tag
}

fn scanned(bytes: &[u8]) -> Id3 {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.mp3");
    fs::write(&path, bytes).unwrap();
    scan(&path)
}

fn owned(tag: &'static str, values: &[&str]) -> (&'static str, Vec<String>) {
    (tag, values.iter().map(|v| v.to_string()).collect())
}

#[test]
fn every_value_of_a_frame_of_utf8_is_read() {
    let mut body = frame(4, "TIT2", 0, b"\x03One title\0");
    body.extend(frame(4, "TPE1", 0, b"\x03Alice\0Bob\0Carol"));
    body.extend(frame(4, "TCOM", 0, "\u{3}Ren\u{e9}\0Zo\u{eb}\0".as_bytes()));
    assert_eq!(
        scanned(&tag(4, 0, &body)).several,
        [
            owned("artist", &["Alice", "Bob", "Carol"]),
            owned("composer", &["Ren\u{e9}", "Zo\u{eb}"]),
        ]
    );
}

#[test]
fn utf16_and_latin1_values_are_read() {
    let mut data = vec![1];
    for name in ["Ren\u{e9}", "Bob"] {
        data.extend([0xFF, 0xFE]);
        data.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
        data.extend([0, 0]);
    }
    let mut body = frame(3, "TPE1", 0, &data);
    body.extend(frame(3, "TALB", 0, b"\0Caf\xE9\0Bar"));
    assert_eq!(
        scanned(&tag(3, 0, &body)).several,
        [
            owned("artist", &["Ren\u{e9}", "Bob"]),
            owned("album", &["Caf\u{e9}", "Bar"]),
        ]
    );
}

#[test]
fn old_frames_and_unsynchronised_tags_are_read() {
    let body = frame(2, "TP1", 0, b"\0Alice\0Bob");
    assert_eq!(
        scanned(&tag(2, 0, &body)).several,
        [owned("artist", &["Alice", "Bob"])]
    );

    // A whole tag of 2.3: a zero after the 0xFF of a byte order mark, before the frame sizes too.
    let mut data = vec![1, 0xFF, 0xFE, b'A', 0, 0, 0, 0xFF, 0xFE, b'B', 0];
    let body = frame(3, "TPE1", 0, &data);
    let mut stuffed = Vec::new();
    for &byte in &body {
        stuffed.push(byte);
        if byte == 0xFF {
            stuffed.push(0);
        }
    }
    assert_eq!(
        scanned(&tag(3, 0x80, &stuffed)).several,
        [owned("artist", &["A", "B"])]
    );

    // One frame of 2.4, with the length of its data ahead of it.
    data = seven(data.len()).to_vec();
    data.extend([1, 0xFF, 0, 0xFE, b'A', 0, 0, 0, 0xFF, 0, 0xFE, b'B', 0]);
    let body = frame(4, "TPE1", 0x03, &data);
    assert_eq!(
        scanned(&tag(4, 0, &body)).several,
        [owned("artist", &["A", "B"])]
    );
}

#[test]
fn an_aiff_has_its_tag_in_a_chunk() {
    let body = frame(4, "TPE1", 0, b"\x03Alice\0Bob");
    let id3 = tag(4, 0, &body);
    let mut aiff = b"FORM\0\0\0\0AIFF".to_vec();
    // A chunk of an odd length, and its padding.
    aiff.extend(b"SSND\0\0\0\x05");
    aiff.extend([1, 2, 3, 4, 5, 0]);
    aiff.extend(b"ID3 ");
    aiff.extend((id3.len() as u32).to_be_bytes());
    aiff.extend(id3);
    assert_eq!(scanned(&aiff).several, [owned("artist", &["Alice", "Bob"])]);
}

#[test]
fn the_size_of_the_only_picture_is_told() {
    let picture = frame(3, "APIC", 0, &[0; 1014]);
    assert_eq!(scanned(&tag(3, 0, &picture)).picture, Some(1000));
    let two = [picture.clone(), picture].concat();
    assert_eq!(scanned(&tag(3, 0, &two)).picture, None);
}

#[test]
fn a_broken_tag_says_what_stands_before_the_fault() {
    assert_eq!(scanned(b""), Id3::default());
    assert_eq!(scanned(b"not a tag at all"), Id3::default());
    let good = frame(4, "TPE1", 0, b"\x03Alice\0Bob");
    let mut long = frame(4, "TALB", 0, b"\x03One\0Two");
    // A size past the end of the tag.
    long[7] = 0x7F;
    let whole = tag(4, 0, &[good, long].concat());
    let artist = [owned("artist", &["Alice", "Bob"])];
    assert_eq!(scanned(&whole).several, artist);
    // Cut off in the second frame, and in the middle of the first.
    assert_eq!(scanned(&whole[..whole.len() - 4]).several, artist);
    assert_eq!(scanned(&whole[..24]), Id3::default());
}

#[test]
fn a_tag_full_of_text_is_read_only_so_far() {
    let value = "a\0".repeat(30_000);
    let mut data = vec![3];
    data.extend(value.as_bytes());
    let body: Vec<u8> = (0..40).flat_map(|_| frame(4, "TPE1", 0, &data)).collect();
    let read = scanned(&tag(4, 0, &body)).several;
    // Some 1 MiB of the 2.4 MiB.
    assert_eq!(read.len(), 17);
}

#[test]
fn what_is_left_after_the_end_of_a_value_is_no_value() {
    let body = frame(4, "TIT2", 0, b"\x03Song\0\x01\x02junk");
    assert_eq!(scanned(&tag(4, 0, &body)), Id3::default());
}

#[test]
fn values_after_an_empty_first_one_are_not_dropped_in_silence() {
    let body = frame(4, "TPE1", 0, b"\x03\0Bob");
    assert_eq!(
        scanned(&tag(4, 0, &body)).several,
        [owned("artist", &["Bob"])]
    );
}
