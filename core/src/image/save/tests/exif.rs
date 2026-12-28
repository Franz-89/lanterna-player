use super::common::*;
use crate::image::orientation::find_tiff_orientation;
use crate::image::save::exif::{Problem, for_new_picture};

fn find(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn bytes_of(big: bool, v: u32) -> [u8; 4] {
    if big {
        v.to_be_bytes()
    } else {
        v.to_le_bytes()
    }
}

#[test]
fn orientation_becomes_1_and_the_size_is_the_new_one() {
    for big in [true, false] {
        let original = exif(Fixture {
            big,
            ..Fixture::default()
        });
        assert_eq!(find_tiff_orientation(&original), Some(6));
        let block = for_new_picture(&original, (1234, 567)).unwrap();
        assert_eq!(find_tiff_orientation(&block), Some(1));
        // IFD0's and the EXIF IFD's size fields: each number is there twice.
        let count = |v: u32| block.windows(4).filter(|w| *w == bytes_of(big, v)).count();
        assert_eq!(count(1234), 2);
        assert_eq!(count(567), 2);
        assert_eq!(count(4000), 0);
    }
}

#[test]
fn the_thumbnail_goes_and_the_block_ends_before_it() {
    let original = exif(Fixture::default());
    let block = for_new_picture(&original, (10, 10)).unwrap();
    assert_eq!(block.len(), original.len() - THUMBNAIL_LEN);
    assert!(!find(&block, &[0xAB; 16]));
    // IFD1 is not linked any more: the offset after IFD0's entries is 0.
    let ifd0_end = 8 + 2 + 6 * 12;
    assert_eq!(&block[ifd0_end..ifd0_end + 4], &[0, 0, 0, 0]);
}

#[test]
fn a_thumbnail_in_the_middle_is_zeroed_not_cut() {
    let mut original = exif(Fixture::default());
    original.extend_from_slice(b"tail-data");
    let block = for_new_picture(&original, (10, 10)).unwrap();
    assert_eq!(block.len(), original.len());
    assert!(!find(&block, &[0xAB; 16]));
}

#[test]
fn gps_and_the_other_shooting_data_stay() {
    let original = exif(Fixture::default());
    let block = for_new_picture(&original, (10, 10)).unwrap();
    assert!(find(&block, b"Acme\0"));
    assert!(find(&block, b"2024:05:06 07:08:09\0"));
    let gps_at = 8 + 2 + 6 * 12 + 4 + 2 + 4 * 12 + 4;
    let gps_end = gps_at + 2 + 4 * 12;
    assert_eq!(&block[gps_at..gps_end], &original[gps_at..gps_end]);
}

#[test]
fn the_identifier_of_a_live_photo_leaves_the_apple_note() {
    for big in [true, false] {
        let original = exif(Fixture {
            big,
            maker: Maker::Apple,
            ..Fixture::default()
        });
        assert!(find(&original, UUID));
        let block = for_new_picture(&original, (10, 10)).unwrap();
        assert!(!find(&block, &UUID[..36]));
        // The other two entries of the note are there, in order.
        let note_at = block.windows(10).position(|w| w == b"Apple iOS\0").unwrap();
        let u16_at = |at: usize| {
            let b = [block[at], block[at + 1]];
            if big {
                u16::from_be_bytes(b)
            } else {
                u16::from_le_bytes(b)
            }
        };
        let ifd = note_at + 14;
        assert_eq!(u16_at(ifd), 2);
        assert_eq!(u16_at(ifd + 2), 0x0001);
        assert_eq!(u16_at(ifd + 2 + 12), 0x0003);
    }
}

#[test]
fn a_plain_maker_note_is_kept_byte_for_byte() {
    let original = exif(Fixture::default());
    let block = for_new_picture(&original, (10, 10)).unwrap();
    assert!(find(&block, &[0x5A; 40]));
}

#[test]
fn a_block_without_a_thumbnail_or_with_the_header_still_works() {
    let original = exif(Fixture {
        thumbnail: false,
        ..Fixture::default()
    });
    let plain = for_new_picture(&original, (10, 10)).unwrap();
    assert_eq!(plain.len(), original.len());
    let mut with_header = b"Exif\0\0".to_vec();
    with_header.extend_from_slice(&original);
    assert_eq!(for_new_picture(&with_header, (10, 10)).unwrap(), plain);
}

#[test]
fn damaged_blocks_are_a_problem_not_a_panic() {
    let original = exif(Fixture::default());
    // Every prefix.
    for len in 0..original.len() {
        let _ = for_new_picture(&original[..len], (10, 10));
    }
    // Every byte set to a few values, which turns offsets, counts and types into lies.
    for at in 0..original.len() {
        for value in [0x00, 0x01, 0x7F, 0xFF] {
            let mut bytes = original.clone();
            bytes[at] = value;
            let _ = for_new_picture(&bytes, (10, 10));
        }
    }
    assert_eq!(for_new_picture(b"", (1, 1)), Err(Problem::Damaged));
    assert_eq!(
        for_new_picture(b"MM\0*\xff\xff\xff\xff", (1, 1)),
        Err(Problem::Damaged)
    );
    assert_eq!(for_new_picture(&[0x42; 100], (1, 1)), Err(Problem::Damaged));
}

#[test]
fn an_orientation_that_is_not_a_short_is_a_damaged_block() {
    let mut original = exif(Fixture::default());
    // Orientation is the fourth entry of IFD0: make its type a BYTE.
    let at = 8 + 2 + 3 * 12 + 2;
    original[at..at + 2].copy_from_slice(&1u16.to_be_bytes());
    assert_eq!(for_new_picture(&original, (10, 10)), Err(Problem::Damaged));
}

#[test]
fn hostile_counts_do_not_allocate_or_loop() {
    // IFD0 claims 65535 entries in a block of 40 bytes.
    let mut bytes = b"MM\0*\0\0\0\x08".to_vec();
    bytes.extend_from_slice(&[0xFF, 0xFF]);
    bytes.resize(40, 0);
    assert_eq!(for_new_picture(&bytes, (1, 1)), Err(Problem::Damaged));
}

/// A little endian TIFF whose EXIF IFD holds, in this order, SubjectArea (two shorts), the pixel
/// width and the pixel height.
fn with_a_subject() -> Vec<u8> {
    let mut t = b"II*\0\x08\0\0\0".to_vec();
    // IFD0: the pointer to the EXIF IFD, at 8 + 2 + 12 + 4 = 26.
    t.extend_from_slice(&1u16.to_le_bytes());
    t.extend_from_slice(&[0x69, 0x87, 4, 0, 1, 0, 0, 0, 26, 0, 0, 0, 0, 0, 0, 0]);
    t.extend_from_slice(&3u16.to_le_bytes());
    t.extend_from_slice(&[0x14, 0x92, 3, 0, 2, 0, 0, 0, 100, 0, 200, 0]);
    t.extend_from_slice(&[0x02, 0xA0, 4, 0, 1, 0, 0, 0, 0xA0, 0x0F, 0, 0]);
    t.extend_from_slice(&[0x03, 0xA0, 4, 0, 1, 0, 0, 0, 0xB8, 0x0B, 0, 0]);
    t.extend_from_slice(&[0; 4]);
    t
}

fn tags_of_the_exif_ifd(block: &[u8]) -> Vec<u16> {
    let count = u16::from_le_bytes([block[26], block[27]]) as usize;
    (0..count)
        .map(|i| u16::from_le_bytes([block[28 + i * 12], block[29 + i * 12]]))
        .collect()
}

#[test]
fn where_the_subject_is_goes_with_a_new_geometry_and_stays_with_the_same_one() {
    use crate::image::save::exif::for_same_geometry;
    let original = with_a_subject();
    assert_eq!(tags_of_the_exif_ifd(&original), [0x9214, 0xA002, 0xA003]);
    let new = for_new_picture(&original, (30, 20)).unwrap();
    assert_eq!(tags_of_the_exif_ifd(&new), [0xA002, 0xA003]);
    assert_eq!(&new[26..28], &[2, 0]);
    // The entries that stay hold the new size.
    assert_eq!(&new[36..40], &30u32.to_le_bytes());
    assert_eq!(&new[48..52], &20u32.to_le_bytes());
    let same = for_same_geometry(&original, (30, 20)).unwrap();
    assert_eq!(tags_of_the_exif_ifd(&same), [0x9214, 0xA002, 0xA003]);
}

#[test]
fn the_place_of_the_subject_follows_a_picture_made_smaller() {
    use crate::image::save::exif::{for_same_geometry, scale_places};
    let mut block = for_same_geometry(&with_a_subject(), (30, 20)).unwrap();
    scale_places(&mut block, (300, 200), (30, 20));
    assert_eq!(tags_of_the_exif_ifd(&block), [0x9214, 0xA002, 0xA003]);
    // The point (100, 200), in the entry itself.
    assert_eq!(&block[36..40], &[10, 0, 20, 0]);
    // What is damaged is left as it is.
    let mut damaged = b"II*\0\xff\xff\0\0".to_vec();
    scale_places(&mut damaged, (300, 200), (30, 20));
    assert_eq!(damaged, b"II*\0\xff\xff\0\0");
}

/// A little endian TIFF whose EXIF IFD says the focal plane resolution across and down and points
/// to an interoperability IFD with the size of the picture.
fn with_a_focal_plane() -> Vec<u8> {
    let mut t = b"II*\0\x08\0\0\0".to_vec();
    // IFD0: the pointer to the EXIF IFD, at 26.
    t.extend_from_slice(&1u16.to_le_bytes());
    t.extend_from_slice(&[0x69, 0x87, 4, 0, 1, 0, 0, 0, 26, 0, 0, 0, 0, 0, 0, 0]);
    // The EXIF IFD: two rationals, at 68 and 76, and the pointer to the IFD at 84.
    t.extend_from_slice(&3u16.to_le_bytes());
    t.extend_from_slice(&[0x0E, 0xA2, 5, 0, 1, 0, 0, 0, 68, 0, 0, 0]);
    t.extend_from_slice(&[0x0F, 0xA2, 5, 0, 1, 0, 0, 0, 76, 0, 0, 0]);
    t.extend_from_slice(&[0x05, 0xA0, 4, 0, 1, 0, 0, 0, 84, 0, 0, 0]);
    t.extend_from_slice(&[0; 4]);
    for value in [4000u32, 1, 3000, 1] {
        t.extend_from_slice(&value.to_le_bytes());
    }
    t.extend_from_slice(&2u16.to_le_bytes());
    t.extend_from_slice(&[0x01, 0x10, 3, 0, 1, 0, 0, 0, 0x90, 0x01, 0, 0]);
    t.extend_from_slice(&[0x02, 0x10, 4, 0, 1, 0, 0, 0, 0x2C, 0x01, 0, 0]);
    t.extend_from_slice(&[0; 4]);
    t
}

#[test]
fn the_sensor_and_the_related_size_follow_a_picture_made_smaller() {
    use crate::image::save::exif::scale_places;
    let mut block = with_a_focal_plane();
    scale_places(&mut block, (400, 300), (100, 75));
    let number = |at: usize| u32::from_le_bytes(block[at..at + 4].try_into().unwrap());
    // A quarter as many pixels in each unit of the sensor.
    assert_eq!(number(68), 1000 * number(72));
    assert_eq!(number(76), 750 * number(80));
    assert_eq!(&block[94..96], &100u16.to_le_bytes());
    assert_eq!(number(106), 75);
}
