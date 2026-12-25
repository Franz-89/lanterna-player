//! Files that are odd but have their whole picture, and those that do not.

use super::*;
use crate::image::save::is_complete;

#[test]
fn a_picture_without_its_end_mark_is_whole() {
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(None, &dir.path().join("cache"));
    let mut progressive = Vec::new();
    let mut encoder = jpeg_encoder::Encoder::new(&mut progressive, 90);
    encoder.set_progressive(true);
    encoder
        .encode(&rgb(200, 120), 200, 120, jpeg_encoder::ColorType::Rgb)
        .unwrap();
    let png = png(200, 120, png::ColorType::Rgb, png::BitDepth::Eight);
    for (name, bytes, end) in [
        ("a.jpg", jpeg(200, 120), 2),
        ("b.jpg", progressive, 2),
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
