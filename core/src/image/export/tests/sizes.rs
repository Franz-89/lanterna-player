//! Pictures written smaller: the size of each format, and what its metadata says of it.

use super::*;
use crate::convert::{Choice, Format, Quality, Size};
use crate::image::export::{Encoders, write};

/// A JPEG of 400 x 300 turned by `orientation`, which says its size in EXIF and in XMP, and is
/// part of a panorama.
fn photo(orientation: u8) -> Vec<u8> {
    // IFD0: the orientation and the pointer to the EXIF IFD, at 8 + 2 + 24 + 4 = 38.
    let mut exif = b"Exif\0\0II*\0\x08\0\0\0\x02\0".to_vec();
    exif.extend([0x12, 0x01, 3, 0, 1, 0, 0, 0, orientation, 0, 0, 0]);
    exif.extend([0x69, 0x87, 4, 0, 1, 0, 0, 0, 38, 0, 0, 0, 0, 0, 0, 0]);
    exif.extend(2u16.to_le_bytes());
    for (tag, value) in [(0xA002u16, 400u32), (0xA003, 300)] {
        exif.extend(tag.to_le_bytes());
        exif.extend([4, 0, 1, 0, 0, 0]);
        exif.extend(value.to_le_bytes());
    }
    exif.extend([0; 4]);
    let xmp = b"http://ns.adobe.com/xap/1.0/\0<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\
        <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
        <rdf:Description rdf:about=\"\" xmlns:exif=\"http://ns.adobe.com/exif/1.0/\" \
        xmlns:GPano=\"http://ns.google.com/photos/1.0/panorama/\" \
        exif:PixelXDimension=\"400\" GPano:FullPanoWidthPixels=\"800\"/>\
        </rdf:RDF></x:xmpmeta>";
    with_segment(&with_segment(&jpeg(400, 300), 0xE1, xmp), 0xE1, &exif)
}

fn convert(source: &Path, format: Format, size: Size, to: &Path) -> Picture {
    let cache = to.parent().unwrap().join("cache");
    let mut reader = PictureReader::new(libmpv(), &cache);
    let picture = reader.read_sized(source, size, &running()).unwrap();
    let choice = Choice {
        format,
        quality: Quality::Medium,
        size,
    };
    write(&picture, choice, &Encoders::default(), to, &running()).unwrap();
    picture
}

#[test]
fn the_metadata_says_the_new_size() {
    let dir = tempfile::tempdir().unwrap();
    for (orientation, new) in [(1, (100, 75)), (6, (75, 100))] {
        let source = put(dir.path(), "a.jpg", &photo(orientation));
        let to = dir.path().join("made.jpg");
        convert(&source, Format::Jpg, Size::Custom(100), &to);
        assert_eq!(facts(&to).size, Some(new));
        let got = PictureReader::new(None, &dir.path().join("cache"))
            .read(&to, &running())
            .unwrap();
        let exif = got.exif.unwrap();
        assert_eq!(find_tiff_orientation(&exif), Some(1));
        for side in [new.0, new.1] {
            let said = side.to_le_bytes();
            assert!(exif.windows(4).any(|w| w == said), "{side}");
        }
        let xmp = String::from_utf8(got.xmp.unwrap()).unwrap();
        assert!(
            xmp.contains(&format!("exif:PixelXDimension=\"{}\"", new.0)),
            "{xmp}"
        );
        // Turned, the panorama no longer says where it is; upright, it is a quarter as wide.
        assert_eq!(
            xmp.contains("GPano:FullPanoWidthPixels=\"200\""),
            orientation == 1,
            "{xmp}"
        );
    }
}

#[test]
fn every_format_is_written_at_the_new_size() {
    let dir = tempfile::tempdir().unwrap();
    let p3 = with_profile(
        &png(64, 40, png::ColorType::Rgb, png::BitDepth::Eight),
        &display_p3_icc(),
    );
    let sources = [
        (
            "eight.png",
            png(64, 40, png::ColorType::Rgb, png::BitDepth::Eight),
            3,
            false,
        ),
        (
            "sixteen.png",
            png(64, 40, png::ColorType::Rgb, png::BitDepth::Sixteen),
            3,
            true,
        ),
        (
            "clear.png",
            png(64, 40, png::ColorType::Rgba, png::BitDepth::Eight),
            4,
            false,
        ),
        (
            "clear16.png",
            png(64, 40, png::ColorType::Rgba, png::BitDepth::Sixteen),
            4,
            true,
        ),
        ("p3.png", p3, 3, false),
        ("turned.jpg", turned_jpeg(40, 64, 6), 3, false),
        // So thin that a side would be nothing.
        (
            "line.png",
            png(5000, 1, png::ColorType::Rgb, png::BitDepth::Eight),
            3,
            false,
        ),
    ];
    for (name, bytes, channels, sixteen) in sources {
        let source = put(dir.path(), name, &bytes);
        let new = if name == "line.png" {
            (32, 1)
        } else {
            (32, 20)
        };
        for &format in Format::all_for(crate::convert::Kind::Picture) {
            let to = dir.path().join(format!("made.{}", format.id()));
            let picture = convert(&source, format, Size::Custom(32), &to);
            assert_eq!(
                (picture.pixels.width(), picture.pixels.height()),
                new,
                "{name}"
            );
            assert_eq!(picture.pixels.channels(), channels, "{name}");
            assert_eq!(
                matches!(picture.pixels.samples(), Samples::Sixteen(_)),
                sixteen,
                "{name}"
            );
            if name == "p3.png" {
                let whole = PictureReader::new(None, &dir.path().join("cache"))
                    .read(&source, &running())
                    .unwrap();
                assert_eq!(picture.space, whole.space);
                assert!(matches!(picture.profile, Profile::Icc(_)));
            }
            // Without libmpv some of the formats cannot be looked into.
            assert_eq!(facts(&to).size, Some(new), "{name} to {format:?}");
        }
    }
}

#[test]
fn a_size_the_picture_is_within_changes_no_byte() {
    let dir = tempfile::tempdir().unwrap();
    let source = put(dir.path(), "a.jpg", &photo(1));
    let (plain, asked) = (dir.path().join("plain.jpg"), dir.path().join("asked.jpg"));
    convert(&source, Format::Jpg, Size::Original, &plain);
    convert(&source, Format::Jpg, Size::Hd, &asked);
    assert_eq!(std::fs::read(plain).unwrap(), std::fs::read(asked).unwrap());
}
