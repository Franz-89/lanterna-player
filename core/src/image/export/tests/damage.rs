//! Files that are odd but have their whole picture, and those that do not.

use super::*;
use crate::image::save::is_complete;

fn progressive(width: u16, height: u16) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = jpeg_encoder::Encoder::new(&mut out, 90);
    encoder.set_progressive(true);
    let pixels = rgb(width.into(), height.into());
    encoder
        .encode(&pixels, width, height, jpeg_encoder::ColorType::Rgb)
        .unwrap();
    out
}

/// What is there decodes without a fault: the picture is only coarser, or without a colour.
#[test]
fn a_jpeg_cut_between_two_scans_is_not_whole() {
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(None, &dir.path().join("cache"));
    let bytes = progressive(200, 120);
    let scans: Vec<usize> = bytes
        .windows(2)
        .enumerate()
        .filter(|(_, w)| *w == [0xFF, 0xDA])
        .map(|(at, _)| at)
        .collect();
    assert!(scans.len() > 4, "{scans:?}");
    for (number, at) in scans.iter().enumerate().skip(1) {
        // Before the scan, and before the tables that may precede it.
        let tables = bytes[scans[number - 1] + 2..*at]
            .windows(2)
            .position(|w| w == [0xFF, 0xC4]);
        let starts = tables.map(|t| scans[number - 1] + 2 + t);
        for cut in starts.into_iter().chain([*at]) {
            let path = put(dir.path(), "a.jpg", &bytes[..cut]);
            let got = reader.read(&path, &running()).map(|p| p.format);
            assert!(
                matches!(got, Err(Failure::Refused(Refusal::Unreadable(_)))),
                "scan {number}, {cut}: {got:?}"
            );
        }
    }
    let path = put(dir.path(), "a.jpg", &bytes[..bytes.len() - 2]);
    assert!(reader.read(&path, &running()).is_ok());
}

#[test]
fn a_picture_without_its_end_mark_is_whole() {
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(None, &dir.path().join("cache"));
    let png = png(200, 120, png::ColorType::Rgb, png::BitDepth::Eight);
    for (name, bytes, end) in [
        ("a.jpg", jpeg(200, 120), 2),
        ("b.jpg", progressive(200, 120), 2),
        ("a.png", png, 12),
    ] {
        let path = put(dir.path(), name, &bytes);
        let whole = reader.read(&path, &running()).unwrap();
        for (left_out, more) in [(end, 0), (end - 1, 0), (end, 20), (end, 200), (end, 900)] {
            let kept = bytes.len() - left_out - more;
            let path = put(dir.path(), name, &bytes[..kept]);
            // The rule of the editor stays.
            assert!(!is_complete(&path, whole.format), "{name} {left_out}");
            let got = reader.read(&path, &running());
            if more == 0 {
                let got = got.unwrap_or_else(|why| panic!("{name} less {left_out}: {why:?}"));
                assert!(got.pixels == whole.pixels, "{name} less {left_out}");
            } else {
                assert!(
                    matches!(got, Err(Failure::Refused(Refusal::Unreadable(_)))),
                    "{name} less {left_out} and {more}"
                );
            }
        }
    }
}

#[test]
fn stray_bytes_between_the_segments_of_a_jpeg_are_passed_over() {
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(None, &dir.path().join("cache"));
    let plain = put(dir.path(), "plain.jpg", &jpeg(200, 120));
    let wanted = reader.read(&plain, &running()).unwrap();
    // Before the profile and after the EXIF block.
    let icc = [b"ICC_PROFILE\0\x01\x01".as_slice(), &display_p3_icc()].concat();
    let with_icc = with_segment(&jpeg(200, 120), 0xE2, &icc);
    let strays = [&with_icc[..2], &[0, 7, 0x41, 0], &with_icc[2..]].concat();
    let exif = [b"Exif\0\0".as_slice(), &exif_tiff(1)].concat();
    let path = put(dir.path(), "a.jpg", &with_segment(&strays, 0xE1, &exif));
    let got = reader.read(&path, &running()).unwrap();
    assert!(got.pixels == wanted.pixels);
    assert!(got.profile == Profile::Icc(display_p3_icc()));
    assert!(got.exif.is_some());
    assert_eq!(facts(&path).size, Some((200, 120)));
}
