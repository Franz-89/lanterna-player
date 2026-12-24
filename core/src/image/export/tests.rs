use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::{Picture, PictureFacts, PictureReader, picture_facts};
use crate::convert::{Failure, Refusal};
use crate::engine::mpv::MpvLib;
use crate::image::decoder;
use crate::image::edit::{ColorSpace, PixelBuf, Samples};
use crate::image::format::ImageFormat;
use crate::image::orientation::{exif_tiff, find_tiff_orientation};
use crate::image::save::{Dropped, Profile, display_p3_icc};

#[path = "../../../tests/common/heif.rs"]
#[allow(dead_code)]
mod heif_files;

use heif_files::{Codec, Turned, heif};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/image")
        .join(name)
}

fn libmpv() -> Option<Arc<MpvLib>> {
    let vendored = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vendor/libmpv")
        .join(if cfg!(windows) {
            "libmpv-2.dll"
        } else {
            "libmpv.so.2"
        });
    let path = std::env::var_os("LANTERNA_MPV_DLL")
        .map(PathBuf::from)
        .into_iter()
        .chain([vendored])
        .find(|p| p.is_file());
    if path.is_none() {
        eprintln!("SKIPPED: no libmpv (LANTERNA_MPV_DLL)");
    }
    MpvLib::load(&path?).ok()
}

fn running() -> AtomicBool {
    AtomicBool::new(false)
}

fn put(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

/// The RGB of a `width` x `height` picture with no two neighbours alike.
fn rgb(width: u32, height: u32) -> Vec<u8> {
    (0..width * height * 3)
        .map(|i| (i % 251 * 37 % 251) as u8)
        .collect()
}

fn jpeg(width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90)
        .encode(
            &rgb(width, height),
            width,
            height,
            image::ExtendedColorType::Rgb8,
        )
        .unwrap();
    out
}

/// `jpeg` with an EXIF segment of this orientation.
fn turned_jpeg(width: u32, height: u32, orientation: u8) -> Vec<u8> {
    let plain = jpeg(width, height);
    let block = [b"Exif\0\0".as_slice(), &exif_tiff(orientation)].concat();
    let mut out = plain[..2].to_vec();
    out.extend([0xFF, 0xE1]);
    out.extend(((block.len() + 2) as u16).to_be_bytes());
    out.extend(block);
    out.extend(&plain[2..]);
    out
}

fn png(width: u32, height: u32, color: png::ColorType, depth: png::BitDepth) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(color);
    encoder.set_depth(depth);
    let samples = match color {
        png::ColorType::Rgba => 4,
        _ => 3,
    } * if depth == png::BitDepth::Sixteen {
        2
    } else {
        1
    };
    let data: Vec<u8> = (0..width * height * samples)
        .map(|i| (i % 251) as u8)
        .collect();
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&data).unwrap();
    writer.finish().unwrap();
    out
}

/// A lossless WebP of 8 x 8 pixels: (x * 32, y * 32, 128).
const WEBP: [u8; 54] = [
    82, 73, 70, 70, 46, 0, 0, 0, 87, 69, 66, 80, 86, 80, 56, 76, 34, 0, 0, 0, 47, 7, 192, 1, 0,
    153, 50, 68, 244, 63, 54, 17, 209, 255, 0, 97, 182, 81, 81, 206, 159, 115, 175, 35, 24, 144, 1,
    140, 9, 160, 122, 160, 255, 0,
];

fn bmp(width: u32, height: u32) -> Vec<u8> {
    let row = (width * 3).div_ceil(4) * 4;
    let mut out = b"BM".to_vec();
    for v in [54 + row * height, 0, 54, 40, width, height] {
        out.extend(v.to_le_bytes());
    }
    out.extend([1, 0, 24, 0]);
    out.extend([0; 24]);
    out.resize((54 + row * height) as usize, 90);
    out
}

/// An uncompressed little-endian TIFF of 8 bit RGB.
fn tiff(width: u32, height: u32) -> Vec<u8> {
    let data = rgb(width, height);
    let rows: [(u16, u16, u32, u32); 10] = [
        (256, 4, 1, width),
        (257, 4, 1, height),
        (258, 3, 3, 134),
        (259, 3, 1, 1),
        (262, 3, 1, 2),
        (273, 4, 1, 140),
        (277, 3, 1, 3),
        (278, 4, 1, height),
        (279, 4, 1, data.len() as u32),
        (284, 3, 1, 1),
    ];
    let mut out = b"II*\0\x08\0\0\0".to_vec();
    out.extend(10u16.to_le_bytes());
    for (tag, kind, count, value) in rows {
        out.extend(tag.to_le_bytes());
        out.extend(kind.to_le_bytes());
        out.extend(count.to_le_bytes());
        out.extend(value.to_le_bytes());
    }
    out.extend([0; 4]);
    out.extend([8, 0, 8, 0, 8, 0]);
    out.extend(data);
    out
}

fn tga(width: u16, height: u16) -> Vec<u8> {
    let mut out = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    out.extend(width.to_le_bytes());
    out.extend(height.to_le_bytes());
    out.extend([32, 0x28]);
    out.resize(
        out.len() + usize::from(width) * usize::from(height) * 4,
        200,
    );
    out
}

fn qoi(width: u32, height: u32) -> Vec<u8> {
    let mut out = b"qoif".to_vec();
    out.extend(width.to_be_bytes());
    out.extend(height.to_be_bytes());
    out.extend([3, 0]);
    for p in rgb(width, height).chunks(3) {
        out.push(0xFE);
        out.extend(p);
    }
    out.extend([0, 0, 0, 0, 0, 0, 0, 1]);
    out
}

fn upright() -> Turned {
    Turned {
        left_turns: 0,
        mirror: None,
    }
}

/// The names under `dir`, at any depth.
fn inside(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        found.extend(inside(&entry.path()));
        found.push(entry.path());
    }
    found
}

/// The files under `dir`.
fn files(dir: &Path) -> Vec<PathBuf> {
    inside(dir).into_iter().filter(|p| p.is_file()).collect()
}

fn facts(path: &Path) -> PictureFacts {
    picture_facts(path).unwrap_or_else(|why| panic!("{}: {why:?}", path.display()))
}

#[test]
fn a_wrong_extension_is_read_by_content() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let lib = libmpv();
    let mut reader = PictureReader::new(lib.clone(), &cache);
    let jpg = put(dir.path(), "really-a-jpeg.png", &jpeg(20, 12));
    let got = reader.read(&jpg, &running()).unwrap();
    assert_eq!((got.format, got.pixels.width()), (ImageFormat::Jpeg, 20));
    if lib.is_none() {
        return;
    }
    for (name, bytes, format, size) in [
        ("webp.jpg", WEBP.to_vec(), ImageFormat::Webp, (8, 8)),
        ("bmp.png", bmp(10, 6), ImageFormat::Bmp, (10, 6)),
        ("tiff.bmp", tiff(9, 7), ImageFormat::Tiff, (9, 7)),
        (
            "heic.jpg",
            heif(Codec::Hevc, false, upright()),
            ImageFormat::Heif,
            (1200, 800),
        ),
    ] {
        let path = put(dir.path(), name, &bytes);
        let got = reader
            .read(&path, &running())
            .unwrap_or_else(|why| panic!("{name}: {why:?}"));
        assert_eq!(got.format, format, "{name}");
        assert_eq!((got.pixels.width(), got.pixels.height()), size, "{name}");
    }
}

#[test]
fn a_cut_file_fails_with_a_reason() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let lib = libmpv();
    let mut reader = PictureReader::new(lib.clone(), &cache);
    let mut cut = vec![
        ("a.jpg", jpeg(200, 120)),
        (
            "a.png",
            png(200, 120, png::ColorType::Rgb, png::BitDepth::Eight),
        ),
    ];
    if lib.is_some() {
        cut.extend([
            ("a.webp", WEBP.to_vec()),
            ("a.heic", heif(Codec::Hevc, false, upright())),
            ("a.bmp", bmp(200, 120)),
            ("a.tif", tiff(200, 120)),
            ("a.tga", tga(200, 120)),
            ("a.qoi", qoi(200, 120)),
        ]);
    }
    for (name, bytes) in cut {
        let path = put(dir.path(), name, &bytes[..bytes.len() * 2 / 3]);
        match reader.read(&path, &running()) {
            Err(Failure::Refused(Refusal::Unreadable(why))) => assert!(!why.is_empty(), "{name}"),
            other => panic!(
                "{name}: {:?}",
                other.map(|p| (p.pixels.width(), p.pixels.height()))
            ),
        }
    }
    assert_eq!(files(&cache), [] as [PathBuf; 0]);
    // The reader still reads after them.
    let whole = put(dir.path(), "whole.jpg", &jpeg(8, 8));
    assert!(reader.read(&whole, &running()).is_ok());
}

/// A baseline JPEG frame header of four components, and no picture.
const CMYK: &[u8] = &[
    0xFF, 0xD8, 0xFF, 0xC0, 0, 20, 8, 0, 16, 0, 16, 4, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0, 4, 0x11,
    0, 0xFF, 0xDA, 0, 14, 4, 1, 0, 2, 0, 3, 0, 4, 0, 0, 63, 0, 0, 0xFF, 0xD9,
];

#[test]
fn cmyk_is_refused_with_its_reason() {
    let dir = tempfile::tempdir().unwrap();
    let path = put(dir.path(), "cmyk.jpg", CMYK);
    let why = match picture_facts(&path) {
        Err(Refusal::Unreadable(why)) => why,
        other => panic!("{:?}", other.map(|f| f.size)),
    };
    assert!(why.contains("CMYK"), "{why}");
    let mut reader = PictureReader::new(None, &dir.path().join("cache"));
    assert_eq!(
        reader.read(&path, &running()).err(),
        Some(Failure::Refused(Refusal::Unreadable(why)))
    );
}

#[test]
fn without_libmpv_such_a_picture_is_the_tools_failure() {
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(None, &dir.path().join("cache"));
    let path = put(dir.path(), "a.webp", &WEBP);
    assert!(matches!(
        reader.read(&path, &running()),
        Err(Failure::Tool(why)) if why.contains("libmpv")
    ));
}

#[test]
fn light_a_photo_cannot_hold_is_refused_with_its_reason() {
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(None, &dir.path().join("cache"));
    for (name, head, word) in [
        ("a.exr", b"\x76\x2F\x31\x01".as_slice(), "OpenEXR"),
        ("a.hdr", b"#?RADIANCE\n", "Radiance"),
        ("a.dpx", b"SDPX\0\0\0\0", "DPX"),
        ("a.pfm", b"PF\n1 1\n-1.0\n", "floating"),
    ] {
        let path = put(dir.path(), name, head);
        let why = match picture_facts(&path) {
            Err(Refusal::Unreadable(why)) => why,
            other => panic!("{name}: {:?}", other.map(|f| f.size)),
        };
        assert!(why.contains(word), "{name}: {why}");
        assert_eq!(
            reader.read(&path, &running()).err(),
            Some(Failure::Refused(Refusal::Unreadable(why))),
            "{name}"
        );
    }
    let text = put(dir.path(), "a.jpg", b"not a picture at all");
    assert_eq!(picture_facts(&text).err(), Some(Refusal::NotMedia));
    assert_eq!(
        reader.read(&text, &running()).err(),
        Some(Failure::Refused(Refusal::NotMedia))
    );
    assert_eq!(
        reader.read(&dir.path().join("gone.jpg"), &running()).err(),
        Some(Failure::Missing)
    );
    #[cfg(not(windows))]
    {
        let jxr = put(dir.path(), "a.jxr", b"II\xBC\x01\x08\0\0\0");
        assert!(matches!(picture_facts(&jxr), Err(Refusal::Unreadable(_))));
    }
}

#[test]
fn one_reader_reads_heic_webp_and_tiff_in_a_row() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    // Turns, mirrors and tiles, so that nothing of one picture is left on the next.
    let pictures = [
        (
            "a.heic",
            heif(
                Codec::Hevc,
                true,
                Turned {
                    left_turns: 1,
                    mirror: None,
                },
            ),
        ),
        ("b.webp", WEBP.to_vec()),
        ("c.tif", tiff(31, 17)),
        (
            "d.heic",
            heif(
                Codec::Hevc,
                false,
                Turned {
                    left_turns: 2,
                    mirror: Some(0),
                },
            ),
        ),
        (
            "e.heic",
            heif(
                Codec::Hevc,
                true,
                Turned {
                    left_turns: 3,
                    mirror: Some(1),
                },
            ),
        ),
        ("f.avif", heif(Codec::Av1, false, upright())),
        ("g.heic", heif(Codec::Hevc, false, upright())),
    ];
    let paths: Vec<PathBuf> = pictures
        .iter()
        .map(|(name, bytes)| put(dir.path(), name, bytes))
        .collect();
    let alone = dir.path().join("alone");
    std::fs::create_dir(&alone).unwrap();
    // What a libmpv of its own gives for each.
    let wanted: Vec<PixelBuf> = paths
        .iter()
        .map(|p| {
            let sniffed = crate::image::sniff(p).unwrap();
            decoder::decode(
                &lib,
                p,
                &sniffed,
                decoder::Which::Main,
                true,
                &alone,
                &running(),
            )
            .unwrap()
            .pixels
        })
        .collect();
    let mut reader = PictureReader::new(Some(lib), &cache);
    for round in 0..3 {
        for (path, wanted) in paths.iter().zip(&wanted) {
            let got = reader.read(path, &running()).unwrap();
            assert!(got.pixels == *wanted, "{round}: {}", path.display());
            assert_eq!(files(&cache), [] as [PathBuf; 0]);
        }
    }
    drop(reader);
    assert_eq!(inside(&cache), [] as [PathBuf; 0]);
}

#[test]
fn a_picture_comes_upright_with_what_it_carries() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let mut reader = PictureReader::new(None, &cache);
    let path = put(dir.path(), "a.jpg", &turned_jpeg(30, 20, 6));
    let got = reader.read(&path, &running()).unwrap();
    assert_eq!((got.pixels.width(), got.pixels.height()), (20, 30));
    assert_eq!(find_tiff_orientation(got.exif.as_deref().unwrap()), Some(1));
    assert!(got.lost.is_empty(), "{:?}", got.lost);
    // A converter's picture, whose files do not stay.
    let got = reader.read(&fixture("still.jxl"), &running()).unwrap();
    assert_eq!(got.format, ImageFormat::JpegXl);
    assert_eq!(files(&cache), [] as [PathBuf; 0]);
    // The clip of a motion photo stays behind, and both ways of looking say so.
    let motion = fixture("motion-still.jpg");
    let got = reader.read(&motion, &running()).unwrap();
    assert_eq!(got.lost, facts(&motion).lost);
    let gain = put(
        dir.path(),
        "g.heic",
        &heif_files::gain_map_heif(false, upright(), Default::default()),
    );
    assert!(facts(&gain).lost.contains(&Dropped::GainMap));
}

/// `jpeg` with a segment of this marker and payload after its start.
fn with_segment(jpeg: &[u8], marker: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = jpeg[..2].to_vec();
    out.extend([0xFF, marker]);
    out.extend(((payload.len() + 2) as u16).to_be_bytes());
    out.extend(payload);
    out.extend(&jpeg[2..]);
    out
}

#[test]
fn colours_and_texts_come_along() {
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(None, &dir.path().join("cache"));
    let xmp = b"http://ns.adobe.com/xap/1.0/\0<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF \
        xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'><rdf:Description \
        xmlns:dc='http://purl.org/dc/elements/1.1/' dc:format='image/jpeg'/></rdf:RDF></x:xmpmeta>";
    let icc = [b"ICC_PROFILE\0\x01\x01".as_slice(), &display_p3_icc()].concat();
    let mut bytes = jpeg(16, 8);
    for (marker, payload) in [(0xFE, b"by me".as_slice()), (0xE2, &icc), (0xE1, xmp)] {
        bytes = with_segment(&bytes, marker, payload);
    }
    let path = put(dir.path(), "a.jpg", &bytes);
    let got: Picture = reader.read(&path, &running()).unwrap();
    assert!(got.profile == Profile::Icc(display_p3_icc()));
    let p3 = ColorSpace::from_icc(&display_p3_icc()).unwrap();
    assert!(got.space == p3);
    assert_eq!(got.extras.comments, [b"by me".to_vec()]);
    assert!(
        String::from_utf8(got.xmp.unwrap())
            .unwrap()
            .contains("dc:format")
    );
    assert_eq!(got.format, facts(&path).format);
    assert!(got.lost.is_empty(), "{:?}", got.lost);
}

#[test]
fn an_animation_gives_its_first_frame() {
    let dir = tempfile::tempdir().unwrap();
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 4, 4);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_animated(2, 0).unwrap();
    let mut writer = encoder.write_header().unwrap();
    for value in [10u8, 200] {
        writer.write_image_data(&[value; 48]).unwrap();
    }
    writer.finish().unwrap();
    let path = put(dir.path(), "a.png", &out);
    assert_eq!(facts(&path).frames, 2);
    let got = PictureReader::new(None, &dir.path().join("cache"))
        .read(&path, &running())
        .unwrap();
    assert!(got.pixels.samples() == &Samples::Eight(vec![10; 48]));
}

/// A file, and the size, alpha and depth its headers give.
type Case = (&'static str, Vec<u8>, (u32, u32), Option<bool>, bool);

#[test]
fn facts_come_without_decoding() {
    let dir = tempfile::tempdir().unwrap();
    // Headers that promise huge pictures whose data is not there: decoding would fail.
    let mut huge_png = png(1, 1, png::ColorType::Rgba, png::BitDepth::Sixteen);
    huge_png[16..20].copy_from_slice(&30_000u32.to_be_bytes());
    huge_png[20..24].copy_from_slice(&20_000u32.to_be_bytes());
    let huge_jpeg = {
        let mut bytes = turned_jpeg(16, 16, 6);
        let at = bytes.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap();
        bytes[at + 5..at + 9].copy_from_slice(&[0x4E, 0x20, 0x75, 0x30]);
        bytes
    };
    let mut huge_bmp = bmp(1, 1);
    huge_bmp[18..22].copy_from_slice(&30_000u32.to_le_bytes());
    huge_bmp[22..26].copy_from_slice(&(-20_000i32).to_le_bytes());
    let mut huge_tiff = tiff(1, 1);
    huge_tiff[18..22].copy_from_slice(&30_000u32.to_le_bytes());
    huge_tiff[30..34].copy_from_slice(&20_000u32.to_le_bytes());
    let webp_vp8x = [
        b"RIFF\x16\0\0\0WEBPVP8X\x0a\0\0\0\x10\0\0\0".as_slice(),
        &29_999u32.to_le_bytes()[..3],
        &19_999u32.to_le_bytes()[..3],
    ]
    .concat();
    let psd = [
        b"8BPS\0\x01\0\0\0\0\0\0\0\x04".as_slice(),
        &20_000u32.to_be_bytes(),
        &30_000u32.to_be_bytes(),
        &[0, 16, 0, 3],
    ]
    .concat();
    let jxr = [
        b"II\xBC\x01\x08\0\0\0\x02\0\x80\xBC\x04\0\x01\0\0\0\x30\x75\0\0".as_slice(),
        b"\x81\xBC\x04\0\x01\0\0\0\x20\x4E\0\0",
    ]
    .concat();
    let big = (30_000, 20_000);
    let cases: Vec<Case> = vec![
        ("a.png", huge_png, big, Some(true), true),
        // Turned: upright it is as tall as it is stored wide.
        ("a.jpg", huge_jpeg, (20_000, 30_000), Some(false), false),
        ("a.bmp", huge_bmp, big, Some(false), false),
        ("a.tif", huge_tiff, big, Some(false), false),
        ("a.webp", webp_vp8x, big, Some(true), false),
        ("a.psd", psd, big, Some(true), true),
        (
            "a.gif",
            b"GIF89a\x30\x75\x20\x4E\0\0\0;".to_vec(),
            big,
            Some(false),
            false,
        ),
        ("a.tga", tga(3, 2), (3, 2), Some(true), false),
        ("a.qoi", qoi(3, 2), (3, 2), Some(false), false),
        (
            "a.ppm",
            b"P6\n# c\n30000 20000\n65535\n".to_vec(),
            big,
            Some(false),
            true,
        ),
        (
            "a.ico",
            vec![
                0, 0, 1, 0, 2, 0, 16, 16, 0, 0, 1, 0, 32, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1,
                0, 32, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            ],
            (256, 256),
            Some(true),
            false,
        ),
        (
            "a.jp2",
            [
                b"\xFF\x4F\xFF\x51\0\x2F\0\0".as_slice(),
                &30_000u32.to_be_bytes(),
                &20_000u32.to_be_bytes(),
                &[0; 24],
                &[0, 3, 7, 1, 1],
            ]
            .concat(),
            big,
            Some(false),
            false,
        ),
        (
            "a.xbm",
            b"#define a_width 30000\n#define a_height 20000\n".to_vec(),
            big,
            Some(false),
            false,
        ),
        (
            "a.svg",
            b"<svg xmlns='http://www.w3.org/2000/svg' width='6000' height='4000'/>".to_vec(),
            (6000, 4000),
            None,
            false,
        ),
    ];
    #[cfg(windows)]
    let cases = {
        let mut cases = cases;
        cases.push(("a.jxr", jxr, big, None, false));
        cases
    };
    #[cfg(not(windows))]
    let _ = jxr;
    for (name, bytes, size, transparent, sixteen) in cases {
        let path = put(dir.path(), name, &bytes);
        let got = facts(&path);
        assert_eq!(got.size, Some(size), "{name}");
        assert_eq!(got.transparent, transparent, "{name}");
        assert_eq!(got.sixteen, sixteen, "{name}");
        assert_eq!((got.frames, got.bytes), (1, bytes.len() as u64), "{name}");
    }
    // A WebP with a turn in its EXIF block.
    let block = exif_tiff(6);
    let mut webp = b"WEBPVP8X\x0a\0\0\0\x08\0\0\0".to_vec();
    webp.extend(&29_999u32.to_le_bytes()[..3]);
    webp.extend(&19_999u32.to_le_bytes()[..3]);
    webp.extend(b"EXIF");
    webp.extend((block.len() as u32).to_le_bytes());
    webp.extend(block);
    let riff = [
        b"RIFF".as_slice(),
        &(webp.len() as u32).to_le_bytes(),
        &webp,
    ]
    .concat();
    assert_eq!(
        facts(&put(dir.path(), "turned.webp", &riff)).size,
        Some((20_000, 30_000))
    );
    let turned = Turned {
        left_turns: 1,
        mirror: None,
    };
    for (name, bytes) in [
        ("w.heic", heif(Codec::Hevc, false, turned)),
        ("t.heic", heif(Codec::Hevc, true, turned)),
        ("a.avif", heif(Codec::Av1, false, turned)),
    ] {
        let got = facts(&put(dir.path(), name, &bytes));
        assert_eq!(got.size, Some((800, 1200)), "{name}");
        assert_eq!(
            (got.transparent, got.sixteen),
            (Some(false), false),
            "{name}"
        );
    }
    let jxl = facts(&fixture("animated.jxl"));
    assert!(jxl.size.is_some() && jxl.frames > 1);
}

#[test]
fn a_cancelled_read_stops_within_a_second_and_leaves_nothing() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    // Big enough for libmpv to be at it when the cancel comes.
    let path = put(dir.path(), "big.tif", &tiff(8_000, 6_000));
    let mut reader = PictureReader::new(Some(lib), &cache);
    for after in [30, 300, 900] {
        let cancel = Arc::new(AtomicBool::new(false));
        let canceller = std::thread::spawn({
            let cancel = Arc::clone(&cancel);
            move || {
                std::thread::sleep(Duration::from_millis(after));
                cancel.store(true, Ordering::Relaxed);
                Instant::now()
            }
        });
        let result = reader.read(&path, &cancel);
        let ended = Instant::now();
        let cancelled = canceller.join().unwrap();
        assert!(
            after > 30 || result.is_err(),
            "read before the first cancel"
        );
        if let Err(why) = result {
            assert_eq!(why, Failure::Cancelled, "after {after} ms");
            let took = ended.saturating_duration_since(cancelled);
            eprintln!("cancel after {after} ms answered in {took:?}");
            assert!(took < Duration::from_secs(1), "after {after} ms: {took:?}");
        }
    }
    drop(reader);
    let began = Instant::now();
    while !inside(&cache).is_empty() {
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "{:?}",
            inside(&cache)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Times 24 HEIC pictures through one reader and through a new libmpv for each, the two ways
/// alternated.
///
/// `cargo test -p lanterna-core --release --lib image::export::tests::one_libmpv -- --ignored --nocapture`
#[test]
#[ignore = "prints times; run in release"]
fn one_libmpv_against_a_new_one_for_each_picture() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let paths: Vec<PathBuf> = (0..24)
        .map(|i| {
            let turned = Turned {
                left_turns: i % 4,
                mirror: None,
            };
            let bytes = heif(Codec::Hevc, i % 2 == 0, turned);
            put(dir.path(), &format!("{i}.heic"), &bytes)
        })
        .collect();
    let mut times = [Vec::new(), Vec::new()];
    for round in 0..10 {
        let way = round % 2;
        let began = Instant::now();
        let mut kept = PictureReader::new(Some(Arc::clone(&lib)), &cache);
        for path in &paths {
            if way == 1 {
                kept = PictureReader::new(Some(Arc::clone(&lib)), &cache);
            }
            kept.read(path, &running()).unwrap();
        }
        times[way].push(began.elapsed());
    }
    for (name, times) in ["one reader", "a new libmpv each"].iter().zip(&mut times) {
        times.sort();
        println!(
            "{name}: {:?} for 24 pictures, median of {}",
            times[2],
            times.len()
        );
    }
}

/// Large frames written one after another by one libmpv are each read whole.
#[test]
#[ignore = "large pictures"]
fn large_frames_are_whole_from_a_kept_libmpv() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let path = put(dir.path(), "a.tif", &tiff(6_000, 4_000));
    let mut reader = PictureReader::new(Some(lib), &dir.path().join("cache"));
    let wanted = rgb(6_000, 4_000);
    for round in 0..20 {
        let got = reader.read(&path, &running()).unwrap();
        assert!(
            got.pixels.samples() == &Samples::Eight(wanted.clone()),
            "{round}"
        );
    }
}
