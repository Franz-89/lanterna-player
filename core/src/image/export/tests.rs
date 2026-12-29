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

mod colours;
mod damage;
#[path = "../../../tests/common/heif.rs"]
#[allow(dead_code, clippy::duplicate_mod)]
mod heif_files;
#[path = "../../../tests/common/icc.rs"]
#[allow(dead_code, clippy::duplicate_mod)]
pub(super) mod icc;
mod sizes;
mod spherical;
mod tiff;

use heif_files::{Codec, Turned, heif};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/image")
        .join(name)
}

pub(super) fn libmpv() -> Option<Arc<MpvLib>> {
    crate::convert::libmpv::dll().map(|path| MpvLib::load(&path).unwrap())
}

pub(super) fn ffmpeg() -> Option<PathBuf> {
    crate::convert::paths::bundled_ffmpeg()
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

/// The files in `dir`, but for the locks the readers hold.
fn files(dir: &Path) -> Vec<PathBuf> {
    inside(dir)
        .into_iter()
        .filter(|p| p.is_file() && p.file_name().is_some_and(|n| n != "lock"))
        .collect()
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
        ("a.ico", ico(64, 64)),
    ];
    if lib.is_some() {
        cut.extend([
            ("a.webp", WEBP.to_vec()),
            ("a.heic", heif(Codec::Hevc, false, upright())),
            ("a.bmp", bmp(200, 120)),
            ("a.tif", tiff(200, 120)),
            ("a.tga", tga(200, 120)),
            ("a.qoi", qoi(200, 120)),
            ("a.gif", gif(200, 120)),
            ("a.psd", psd(200, 120)),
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
    // Whole, the hand-made ones are read.
    if lib.is_some() {
        for (name, bytes) in [("w.gif", gif(20, 12)), ("w.psd", psd(20, 12))] {
            let path = put(dir.path(), name, &bytes);
            let got = reader.read(&path, &running()).unwrap();
            assert_eq!(
                (got.pixels.width(), got.pixels.height()),
                (20, 12),
                "{name}"
            );
        }
    }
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
        Err(Refusal::Unsupported(why)) => why,
        other => panic!("{:?}", other.map(|f| f.size)),
    };
    assert!(why.contains("CMYK"), "{why}");
    let mut reader = PictureReader::new(None, &dir.path().join("cache"));
    assert_eq!(
        reader.read(&path, &running()).err(),
        Some(Failure::Refused(Refusal::Unsupported(why)))
    );
}

#[test]
fn without_libmpv_such_a_picture_is_the_tools_failure() {
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(None, &dir.path().join("cache"));
    let path = put(dir.path(), "a.bmp", &bmp(8, 8));
    assert!(matches!(
        reader.read(&path, &running()),
        Err(Failure::Tool(why)) if why.contains("libmpv")
    ));
}

/// A WebP of 96 x 64 with smooth colours and noise, `channels` of 3 or 4, lossy unless
/// `lossless`.
#[allow(unsafe_code)]
fn webp_of(channels: usize, lossless: bool) -> Vec<u8> {
    let (width, height) = (96_usize, 64_usize);
    let mut data = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let pixel = [
                (x * 2 + y % 3) as u8,
                (y * 3) as u8,
                if x < 48 { 40 } else { 200 },
                (255 - x) as u8,
            ];
            data.extend_from_slice(&pixel[..channels]);
        }
    }
    let (w, h, stride) = (width as i32, height as i32, (width * channels) as i32);
    let mut out = std::ptr::null_mut();
    // SAFETY: `data` holds `height` rows of `stride` bytes, and what libwebp gives is copied
    // and freed once.
    unsafe {
        let size = match (channels, lossless) {
            (3, false) => libwebp_sys::WebPEncodeRGB(data.as_ptr(), w, h, stride, 90.0, &mut out),
            (3, true) => libwebp_sys::WebPEncodeLosslessRGB(data.as_ptr(), w, h, stride, &mut out),
            (_, false) => libwebp_sys::WebPEncodeRGBA(data.as_ptr(), w, h, stride, 90.0, &mut out),
            _ => libwebp_sys::WebPEncodeLosslessRGBA(data.as_ptr(), w, h, stride, &mut out),
        };
        assert!(size > 0);
        let webp = std::slice::from_raw_parts(out, size).to_vec();
        libwebp_sys::WebPFree(out.cast());
        webp
    }
}

#[test]
fn a_still_webp_is_read_without_libmpv() {
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(None, &dir.path().join("cache"));
    for (name, channels, lossless) in [("a.webp", 3, false), ("b.webp", 4, true)] {
        let path = put(dir.path(), name, &webp_of(channels, lossless));
        let picture = reader.read(&path, &running()).unwrap();
        assert_eq!((picture.pixels.width(), picture.pixels.height()), (96, 64));
        assert_eq!(picture.pixels.channels(), channels, "{name}");
    }
}

#[test]
fn a_still_webp_has_the_colours_libmpv_gives_it() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    std::fs::create_dir(&cache).unwrap();
    let mut reader = PictureReader::new(Some(lib.clone()), &cache);
    for (name, channels, lossless) in [
        ("lossy.webp", 3, false),
        ("lossless.webp", 3, true),
        ("clear.webp", 4, false),
        ("clear-lossless.webp", 4, true),
    ] {
        let path = put(dir.path(), name, &webp_of(channels, lossless));
        let sniffed = crate::image::sniff(&path).unwrap();
        let (which, cancel) = (decoder::Which::Main, running());
        let theirs = decoder::decode(&lib, &path, &sniffed, which, true, &cache, &cancel).unwrap();
        let ours = reader.read(&path, &cancel).unwrap();
        assert_eq!(ours.space, ColorSpace::srgb(), "{name}");
        assert_eq!(ours.profile, Profile::None, "{name}");
        let (Samples::Eight(a), Samples::Eight(b)) =
            (ours.pixels.samples(), theirs.pixels.samples())
        else {
            panic!("{name}: not 8 bit");
        };
        let (n, m) = (ours.pixels.channels(), theirs.pixels.channels());
        assert_eq!(a.len() / n, b.len() / m, "{name}");
        // The two enlarge the chroma differently, which shows at the sharp edge in the middle and
        // nowhere else; a matrix or a range taken for another would move every pixel.
        for c in 0..n.min(m) {
            let (mut sum, mut worst) = (0_i64, 0);
            for (i, (p, q)) in a.chunks_exact(n).zip(b.chunks_exact(m)).enumerate() {
                let by = i32::from(p[c]) - i32::from(q[c]);
                sum += i64::from(by);
                if !(44..52).contains(&(i % 96)) {
                    worst = worst.max(by.abs());
                }
            }
            let shift = sum as f64 / (96.0 * 64.0);
            let most = if lossless { 0 } else { 8 };
            assert!(
                shift.abs() < 0.5 && worst <= most,
                "{name} {c}: {shift} {worst}"
            );
        }
    }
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
            Err(Refusal::Unsupported(why)) => why,
            other => panic!("{name}: {:?}", other.map(|f| f.size)),
        };
        assert!(why.contains(word), "{name}: {why}");
        assert_eq!(
            reader.read(&path, &running()).err(),
            Some(Failure::Refused(Refusal::Unsupported(why))),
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
        assert!(matches!(picture_facts(&jxr), Err(Refusal::Unsupported(_))));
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

/// `png` with a chunk of this name and data right after its header.
pub(super) fn with_png_chunk(png: &[u8], name: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut sum = flate2::Crc::new();
    sum.update(name);
    sum.update(data);
    // The signature, and a header of 13 bytes.
    let mut out = png[..33].to_vec();
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(name);
    out.extend(data);
    out.extend(sum.sum().to_be_bytes());
    out.extend(&png[33..]);
    out
}

/// `png` with this ICC profile.
pub(super) fn with_profile(png: &[u8], icc: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    packed.write_all(icc).unwrap();
    let data = [b"a\0\0".as_slice(), &packed.finish().unwrap()].concat();
    with_png_chunk(png, b"iCCP", &data)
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

/// A GIF of one frame whose pixels are written as literal codes.
fn gif(width: u16, height: u16) -> Vec<u8> {
    let mut out = b"GIF89a".to_vec();
    out.extend(width.to_le_bytes());
    out.extend(height.to_le_bytes());
    out.extend([0xF7, 0, 0]);
    out.extend((0..=255u8).flat_map(|v| [v, v, v]));
    out.push(0x2C);
    out.extend([0; 4]);
    out.extend(width.to_le_bytes());
    out.extend(height.to_le_bytes());
    out.extend([0, 8]);
    // Codes of 9 bits: a clear code often enough that they do not grow.
    let (mut data, mut bits, mut held) = (Vec::new(), 0u32, 0u32);
    let mut put = |code: u32| {
        bits |= code << held;
        held += 9;
        while held >= 8 {
            data.push(bits as u8);
            bits >>= 8;
            held -= 8;
        }
    };
    for i in 0..u32::from(width) * u32::from(height) {
        if i % 200 == 0 {
            put(256);
        }
        put(i % 256);
    }
    put(257);
    put(0);
    for block in data.chunks(255) {
        out.push(block.len() as u8);
        out.extend(block);
    }
    out.extend([0, 0x3B]);
    out
}

/// A PSD of 8 bit RGB, not compressed.
fn psd(width: u32, height: u32) -> Vec<u8> {
    let mut out = b"8BPS\0\x01\0\0\0\0\0\0\0\x03".to_vec();
    out.extend(height.to_be_bytes());
    out.extend(width.to_be_bytes());
    out.extend([0, 8, 0, 3]);
    // No colour data, resources or layers, and no compression.
    out.extend([0; 14]);
    out.resize(out.len() + (width * height * 3) as usize, 120);
    out
}

/// An icon of one PNG.
fn ico(width: u32, height: u32) -> Vec<u8> {
    let picture = png(width, height, png::ColorType::Rgba, png::BitDepth::Eight);
    let mut out = vec![
        0,
        0,
        1,
        0,
        1,
        0,
        width as u8,
        height as u8,
        0,
        0,
        1,
        0,
        32,
        0,
    ];
    out.extend((picture.len() as u32).to_le_bytes());
    out.extend(22u32.to_le_bytes());
    out.extend(picture);
    out
}

/// An icon of one 24 bit bitmap with its mask.
fn dib_ico(width: u32, height: u32) -> Vec<u8> {
    let mut picture = 40u32.to_le_bytes().to_vec();
    picture.extend(width.to_le_bytes());
    picture.extend((height * 2).to_le_bytes());
    picture.extend([1, 0, 24, 0]);
    picture.extend([0; 24]);
    let rows = ((width * 24).div_ceil(32) + width.div_ceil(32)) * 4 * height;
    picture.resize(picture.len() + rows as usize, 0);
    let mut out = vec![
        0,
        0,
        1,
        0,
        1,
        0,
        width as u8,
        height as u8,
        0,
        0,
        1,
        0,
        24,
        0,
    ];
    out.extend((picture.len() as u32).to_le_bytes());
    out.extend(22u32.to_le_bytes());
    out.extend(picture);
    out
}

/// The alpha of the pixel (`x`, `y`) of `picture` in 8 bits.
fn alpha_at(picture: &Picture, x: u32, y: u32) -> i32 {
    assert_eq!(picture.pixels.channels(), 4, "no alpha channel");
    channel_at(picture, x, y, 3)
}

fn channel_at(picture: &Picture, x: u32, y: u32, channel: usize) -> i32 {
    let pixels = &picture.pixels;
    let at = (y * pixels.width() + x) as usize * pixels.channels() + channel;
    match pixels.samples() {
        Samples::Eight(v) => i32::from(v[at]),
        Samples::Sixteen(v) => (i32::from(v[at]) + 128) / 257,
    }
}

/// The alpha the AVIF pictures of the tests have: none on the left, then more towards the right.
fn wanted_alpha(x: u32) -> u8 {
    if x < 64 { 0 } else { (x * 2) as u8 }
}

/// A 128 x 128 AVIF of one colour with that alpha, as near lossless as the encoder goes.
fn alpha_avif() -> Vec<u8> {
    let pixels: Vec<rgb::RGBA8> = (0..128 * 128)
        .map(|i| rgb::RGBA8::new(200, 100, 50, wanted_alpha(i % 128)))
        .collect();
    ravif::Encoder::new()
        .with_quality(100.0)
        .with_alpha_quality(100.0)
        .with_speed(8)
        .with_alpha_color_mode(ravif::AlphaColorMode::UnassociatedDirty)
        .encode_rgba(imgref::Img::new(&pixels[..], 128, 128))
        .unwrap()
        .avif_file
}

#[test]
fn a_transparent_avif_arrives_transparent() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(Some(lib), &dir.path().join("cache"));
    for (name, bytes, colour) in [
        ("straight.avif", alpha_avif(), [200, 100, 50]),
        ("premultiplied.avif", premultiplied_avif(), [150, 150, 150]),
    ] {
        let path = put(dir.path(), name, &bytes);
        assert_eq!(facts(&path).transparent, Some(true), "{name}");
        let got = reader.read(&path, &running()).unwrap();
        assert!(!got.opaque(), "{name}");
        for x in [0, 20, 63, 64, 90, 127] {
            let wanted = i32::from(wanted_alpha(x));
            assert_eq!(alpha_at(&got, x, 50), wanted, "{name}: alpha at {x}");
        }
        // The colour is straight, also where it was stored multiplied by the alpha.
        for x in [70, 100, 127] {
            for (channel, wanted) in colour.into_iter().enumerate() {
                let off = (channel_at(&got, x, 50, channel) - wanted).abs();
                assert!(
                    off <= 3,
                    "{name}: {channel} at {x} is off by {off} ({:?})",
                    [0, 1, 2].map(|c| channel_at(&got, x, 50, c))
                );
            }
        }
    }
}

/// A 128 x 128 AVIF of one gray with that alpha, the gray stored multiplied by it.
pub(in crate::image) fn premultiplied_avif() -> Vec<u8> {
    let full = rav1e::prelude::PixelRange::Full;
    let alpha = |x: usize| wanted_alpha(x as u32);
    let color = gray_av1(128, full, |x| {
        ((150 * u32::from(alpha(x)) + 127) / 255) as u8
    });
    let mut bytes = Vec::new();
    avif_serialize::Aviffy::new()
        .premultiplied_alpha(true)
        .write(
            &mut bytes,
            &color,
            Some(&gray_av1(128, full, alpha)),
            128,
            128,
            8,
        )
        .unwrap();
    bytes
}

/// One gray plane of `side` x `side` as AV1, without loss.
pub(in crate::image) fn gray_av1(
    side: usize,
    range: rav1e::prelude::PixelRange,
    value: impl Fn(usize) -> u8,
) -> Vec<u8> {
    use rav1e::prelude::*;
    let encoder = EncoderConfig {
        width: side,
        height: side,
        bit_depth: 8,
        chroma_sampling: ChromaSampling::Cs400,
        pixel_range: range,
        still_picture: true,
        quantizer: 0,
        speed_settings: SpeedSettings::from_preset(8),
        ..EncoderConfig::default()
    };
    let mut context: Context<u8> = Config::new()
        .with_encoder_config(encoder)
        .with_threads(1)
        .new_context()
        .unwrap();
    let mut frame = context.new_frame();
    let plane: Vec<u8> = (0..side * side).map(|i| value(i % side)).collect();
    frame.planes[0].copy_from_raw_u8(&plane, side, 1);
    context.send_frame(frame).unwrap();
    context.flush();
    let mut data = Vec::new();
    loop {
        match context.receive_packet() {
            Ok(packet) => data.extend(packet.data),
            Err(EncoderStatus::LimitReached) => return data,
            Err(EncoderStatus::Encoded) => {}
            Err(why) => panic!("{why}"),
        }
    }
}

#[test]
fn a_limited_range_alpha_is_stretched_to_full() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    // 16 is none and 235 is all of it.
    let limited = rav1e::prelude::PixelRange::Limited;
    let color = gray_av1(64, limited, |_| 126);
    let alpha = gray_av1(64, limited, |x| if x < 32 { 16 } else { 235 });
    let mut bytes = Vec::new();
    avif_serialize::Aviffy::new()
        .write(&mut bytes, &color, Some(&alpha), 64, 64, 8)
        .unwrap();
    let path = put(dir.path(), "a.avif", &bytes);
    let got = PictureReader::new(Some(lib), &dir.path().join("cache"))
        .read(&path, &running())
        .unwrap();
    assert_eq!((alpha_at(&got, 5, 5), alpha_at(&got, 60, 5)), (0, 255));
}

/// A HEIC whose alpha plane is made as `map` says.
fn alpha_heic(tiles: bool, turned: Turned, grid: bool, size: (u32, u32)) -> Vec<u8> {
    heif_files::gain_map_heif(
        tiles,
        turned,
        heif_files::GainMap {
            name: "urn:mpeg:hevc:2015:auxid:1",
            headroom: heif_files::Headroom::None,
            grid,
            size,
            ..Default::default()
        },
    )
}

#[test]
fn a_heic_gets_its_alpha_turned_like_its_colour() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(Some(lib), &dir.path().join("cache"));
    // The plane is a quarter of the picture: nothing on its stored left half, all on the right.
    for grid in [false, true] {
        for turned in Turned::all() {
            let bytes = alpha_heic(grid, turned, grid, heif_files::MAP);
            let path = put(dir.path(), "a.heic", &bytes);
            let got = reader.read(&path, &running()).unwrap();
            let (w, h) = (got.pixels.width(), got.pixels.height());
            assert_eq!((w, h), turned.seen().dimensions(), "{grid} {turned:?}");
            // Where the stored left and right halves are on screen.
            let stored_right = |x: u32, y: u32| {
                let (mut x, mut y) = match turned.mirror {
                    Some(0) => (x, h - 1 - y),
                    Some(_) => (w - 1 - x, y),
                    None => (x, y),
                };
                let (mut width, mut height) = (w, h);
                for _ in 0..turned.left_turns {
                    (x, y) = (height - 1 - y, x);
                    std::mem::swap(&mut width, &mut height);
                }
                x >= width / 2
            };
            for (x, y) in [
                (100, 100),
                (w - 100, 100),
                (100, h - 100),
                (w - 100, h - 100),
            ] {
                let wanted = if stored_right(x, y) { 255 } else { 0 };
                assert_eq!(alpha_at(&got, x, y), wanted, "{grid} {turned:?} {x},{y}");
            }
        }
    }
}

/// A plane of tiles as large as the picture cannot be told from it by size.
#[test]
fn an_alpha_of_tiles_the_size_of_the_picture_is_the_right_one() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(Some(lib), &dir.path().join("cache"));
    for tiles in [true, false] {
        let bytes = alpha_heic(tiles, upright(), true, heif_files::STORED);
        let path = put(dir.path(), "a.heic", &bytes);
        let got = reader.read(&path, &running()).unwrap();
        // The plane is the luma of the colour, its left and right halves changed over.
        for (x, y) in [(50, 50), (650, 50), (150, 450), (1150, 750)] {
            let other = (x + 600) % 1200;
            let green = channel_at(&got, other, y, 1);
            let off = (alpha_at(&got, x, y) - green).abs();
            assert!(off <= 4, "{tiles} {x},{y}: {off}");
        }
    }
}

#[test]
fn an_opaque_alpha_channel_is_told_from_the_pixels() {
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(None, &dir.path().join("cache"));
    let mut read = |color, value: u8| {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, 2, 2);
        encoder.set_color(color);
        let mut writer = encoder.write_header().unwrap();
        let samples = if color == png::ColorType::Rgba {
            16
        } else {
            12
        };
        let mut data = vec![255u8; samples];
        data[samples - 1] = value;
        writer.write_image_data(&data).unwrap();
        writer.finish().unwrap();
        let path = put(dir.path(), "a.png", &out);
        reader.read(&path, &running()).unwrap().opaque()
    };
    assert!(read(png::ColorType::Rgba, 255));
    assert!(!read(png::ColorType::Rgba, 254));
    assert!(read(png::ColorType::Rgb, 0));
}

/// `tiff` with a second directory of these `(tag, value)` entries after it.
fn two_pages(extra: &[(u16, u32)]) -> Vec<u8> {
    let mut out = tiff(6, 4);
    let next = 8 + 2 + 10 * 12;
    let at = out.len() as u32;
    out[next..next + 4].copy_from_slice(&at.to_le_bytes());
    let mut entries = vec![(256, 6), (257, 4)];
    entries.extend(extra);
    entries.sort_unstable();
    out.extend((entries.len() as u16).to_le_bytes());
    for (tag, value) in entries {
        out.extend(tag.to_le_bytes());
        out.extend(4u16.to_le_bytes());
        out.extend(1u32.to_le_bytes());
        out.extend(value.to_le_bytes());
    }
    out.extend([0; 4]);
    out
}

#[test]
fn the_later_pages_of_a_tiff_are_told_as_lost() {
    let dir = tempfile::tempdir().unwrap();
    let lib = libmpv();
    let mut reader = PictureReader::new(lib.clone(), &dir.path().join("cache"));
    for (name, bytes, lost) in [
        ("one.tif", tiff(6, 4), false),
        ("two.tif", two_pages(&[]), true),
        ("page.tif", two_pages(&[(254, 2)]), true),
        ("small.tif", two_pages(&[(254, 1)]), false),
        ("mask.tif", two_pages(&[(254, 4)]), false),
        ("old.tif", two_pages(&[(255, 2)]), false),
        ("thumbnail.tif", two_pages(&[(513, 8)]), false),
    ] {
        let path = put(dir.path(), name, &bytes);
        let wanted: &[Dropped] = if lost { &[Dropped::OtherPictures] } else { &[] };
        assert_eq!(facts(&path).lost, wanted, "{name}");
        if lib.is_some() {
            assert_eq!(
                reader.read(&path, &running()).unwrap().lost,
                wanted,
                "{name}"
            );
        }
        // The editor says what it said.
        assert!(
            crate::image::save::will_lack(&path, &Default::default())
                .unwrap()
                .is_empty(),
            "{name}"
        );
    }
}

#[test]
fn a_bad_file_on_a_full_disk_is_still_the_files_fault() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(Some(lib), &dir.path().join("cache"));
    reader.free_space = |_| Some(0);
    for (name, bytes) in [("a.webp", &WEBP[..30]), ("b.jpg", b"\xFF\xD8\xFF\xD9")] {
        let path = put(dir.path(), name, bytes);
        let got = reader.read(&path, &running()).err();
        assert!(
            matches!(got, Some(Failure::Refused(Refusal::Unreadable(_)))),
            "{name}: {got:?}"
        );
    }
}

#[test]
fn only_an_error_of_the_cache_is_a_full_disk() {
    use super::read::failure_after;
    use crate::error::CoreError;
    let full = |code: i32| CoreError::from(std::io::Error::from_raw_os_error(code));
    let no_room = if cfg!(windows) { 112 } else { 28 };
    assert_eq!(
        failure_after(full(no_room), 100, || None),
        Failure::DiskFull
    );
    let broken = || CoreError::Io(format!("{}: PNG: unexpected end", decoder::BROKEN_FRAME));
    assert_eq!(failure_after(broken(), 100, || Some(99)), Failure::DiskFull);
    for (error, free) in [
        (broken(), Some(100)),
        (broken(), None),
        (
            CoreError::Unsupported("the picture cannot be decoded".into()),
            Some(0),
        ),
        (CoreError::Io("PNG: unexpected end".into()), Some(0)),
    ] {
        assert!(matches!(
            failure_after(error, 100, || free),
            Failure::Refused(Refusal::Unreadable(_))
        ));
    }
}

#[test]
fn an_icon_that_overstates_its_length_is_read_when_its_picture_is_there() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(Some(lib), &dir.path().join("cache"));
    for (name, mut bytes) in [("png.ico", ico(64, 64)), ("dib.ico", dib_ico(32, 32))] {
        let stated = u32::from_le_bytes(bytes[14..18].try_into().unwrap());
        bytes[14..18].copy_from_slice(&(stated + 100).to_le_bytes());
        let path = put(dir.path(), name, &bytes);
        let got = reader.read(&path, &running()).unwrap();
        assert!(got.pixels.width() >= 32, "{name}");
        let cut = put(dir.path(), name, &bytes[..bytes.len() * 2 / 3]);
        assert!(reader.read(&cut, &running()).is_err(), "{name} cut");
    }
}

#[test]
fn a_read_error_of_the_source_is_not_a_cut_file() {
    use super::whole::whole_of;
    use std::io::{Error, ErrorKind};
    assert!(!whole_of(Err(Error::from(ErrorKind::UnexpectedEof))));
    assert!(!whole_of(Err(Error::from(ErrorKind::InvalidData))));
    assert!(!whole_of(Ok(false)));
    assert!(whole_of(Ok(true)));
    assert!(whole_of(Err(Error::from(ErrorKind::PermissionDenied))));
    assert!(whole_of(Err(Error::other("the device is not ready"))));
}

#[test]
fn only_what_the_file_holds_makes_it_unreadable() {
    use super::read::failure_of;
    use crate::error::CoreError;
    let io = |why: &str| CoreError::Io(why.into());
    for (error, wanted) in [
        (io(decoder::TIMED_OUT), Failure::Stalled),
        (CoreError::Cancelled, Failure::Cancelled),
    ] {
        assert_eq!(failure_of(error), wanted);
    }
    for error in [
        io("image decoder panicked"),
        io("the JPEG decoder panicked"),
        io("PNG: not enough memory"),
        CoreError::Mpv {
            code: -1,
            message: "no start".into(),
        },
        CoreError::Shutdown,
    ] {
        assert!(matches!(failure_of(error), Failure::Tool(_)));
    }
    for error in [
        io("PNG: unexpected end"),
        CoreError::Unsupported("the picture cannot be decoded".into()),
    ] {
        assert!(matches!(
            failure_of(error),
            Failure::Refused(Refusal::Unreadable(_))
        ));
    }
    let choice = failure_of(CoreError::Unsupported("TIFF: a BigTIFF".into()));
    assert!(matches!(choice, Failure::Refused(Refusal::Unsupported(_))));
}

#[test]
fn a_picture_declared_too_large_is_refused_before_it_is_decoded() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut huge = bmp(1, 1);
    huge[18..22].copy_from_slice(&30_000u32.to_le_bytes());
    huge[22..26].copy_from_slice(&20_000u32.to_le_bytes());
    let path = put(dir.path(), "a.bmp", &huge);
    let got = PictureReader::new(Some(lib), &dir.path().join("cache")).read(&path, &running());
    assert!(
        matches!(
            &got,
            Err(Failure::Refused(Refusal::Unreadable(why))) if why.contains("limit")
        ),
        "{:?}",
        got.err()
    );
}

#[test]
fn a_reader_removes_what_a_dead_one_left_and_nothing_of_a_living_one() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let picture = put(dir.path(), "a.jpg", &jpeg(8, 8));
    let mut living = PictureReader::new(None, &cache);
    living.read(&picture, &running()).unwrap();
    let mine = inside(&cache);
    // As a killed program leaves it: its lock is free.
    let dead = cache.join("picture-reader-1-0");
    std::fs::create_dir(&dead).unwrap();
    put(&dead, "lock", b"");
    put(&dead, "frame.png", b"left");
    let mut next = PictureReader::new(None, &cache);
    next.read(&picture, &running()).unwrap();
    assert!(!dead.exists());
    assert!(mine.iter().all(|p| p.exists()), "{mine:?}");
}

#[test]
fn a_folder_another_program_holds_under_the_next_name_is_left_alone() {
    use super::read::Folder;
    let dir = tempfile::tempdir().unwrap();
    // Two containers that share a cache give the same number to their programs.
    let next = || std::sync::atomic::AtomicU64::new(0);
    let theirs = Folder::numbered(dir.path(), &next()).unwrap();
    put(&theirs.0, "frame.png", b"theirs");
    let ours = Folder::numbered(dir.path(), &next()).unwrap();
    assert_ne!(ours.0, theirs.0);
    assert!(theirs.0.join("frame.png").exists());
}

#[test]
fn a_clip_or_gain_map_is_told_whatever_the_name_of_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let clip = std::fs::read(fixture("motion-clip.mov")).unwrap();
    let xmp = format!(
        "http://ns.adobe.com/xap/1.0/\0<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF>\
         <rdf:Description GCamera:MicroVideo=\"1\" GCamera:MicroVideoOffset=\"{}\"/>\
         </rdf:RDF></x:xmpmeta>",
        clip.len()
    );
    let still = std::fs::read(fixture("motion-still.jpg")).unwrap();
    let motion = [with_segment(&still, 0xE1, xmp.as_bytes()), clip].concat();
    let gain = heif_files::gain_map_heif(false, upright(), Default::default());
    for (names, bytes, wanted) in [
        (["a.jpg", "a.png", "a.heic"], &motion, Dropped::MotionClip),
        (["b.heic", "b.jpg", "b.webp"], &gain, Dropped::GainMap),
    ] {
        for name in names {
            let path = put(dir.path(), name, bytes);
            let lost = facts(&path).lost;
            assert!(lost.contains(&wanted), "{name}: {lost:?}");
        }
    }
}

/// Turned or with a border cut off, a picture in tiles is still whole; one tile of it is not.
#[test]
fn one_tile_is_not_taken_for_the_picture() {
    let phone = Some((4032, 3024));
    for whole in [(4032, 3024), (3024, 4032), (4000, 3000)] {
        assert!(!super::read::is_one_tile(phone, whole), "{whole:?}");
    }
    assert!(super::read::is_one_tile(phone, (512, 512)));
    assert!(super::read::is_one_tile(Some((1024, 512)), (512, 512)));
    assert!(!super::read::is_one_tile(None, (512, 512)));
}
