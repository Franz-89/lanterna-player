use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::super::{Picture, PictureReader, picture_facts, will_lose};
use super::{Encoders, fits, write};
use crate::convert::{Choice, Failure, Format, Loss, Quality, Refusal};
use crate::engine::mpv::MpvLib;
use crate::image::edit::{ColorSpace, PixelBuf, Samples};
use crate::image::format::ImageFormat;
use crate::image::meta;
use crate::image::save::{Dropped, Extras, Profile, display_p3_icc};

#[path = "../../../../tests/common/heif.rs"]
#[allow(dead_code, clippy::duplicate_mod)]
mod heif_files;

use heif_files::{Codec, Turned, coloured_heif};

const FORMATS: [Format; 9] = [
    Format::Jpg,
    Format::Png,
    Format::WebP,
    Format::Avif,
    Format::Tiff,
    Format::Bmp,
    Format::Gif,
    Format::Tga,
    Format::Qoi,
];

fn vendored(name: &str) -> Option<PathBuf> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vendor/libmpv")
        .join(name);
    path.is_file().then_some(path)
}

fn libmpv() -> Option<Arc<MpvLib>> {
    let path = std::env::var_os("LANTERNA_MPV_DLL")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| {
            vendored(if cfg!(windows) {
                "libmpv-2.dll"
            } else {
                "libmpv.so.2"
            })
        });
    if path.is_none() {
        eprintln!("SKIPPED: no libmpv (LANTERNA_MPV_DLL)");
    }
    MpvLib::load(&path?).ok()
}

fn ffmpeg() -> Option<PathBuf> {
    let found = vendored(if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    });
    if found.is_none() {
        eprintln!("SKIPPED: no ffmpeg in vendor/libmpv");
    }
    found
}

fn encoders() -> Encoders {
    Encoders { ffmpeg: ffmpeg() }
}

/// A folder to write in and a reader to read back with.
struct Bench {
    dir: tempfile::TempDir,
    reader: PictureReader,
    encoders: Encoders,
    written: usize,
}

impl Bench {
    /// `None` without the libmpv that reads most formats back.
    fn new() -> Option<Self> {
        let lib = libmpv()?;
        let dir = tempfile::tempdir().unwrap();
        let reader = PictureReader::new(Some(lib), &dir.path().join("cache"));
        Some(Bench {
            dir,
            reader,
            encoders: encoders(),
            written: 0,
        })
    }

    fn write(&mut self, picture: &Picture, format: Format) -> (PathBuf, Vec<Loss>) {
        self.written += 1;
        let path = self
            .dir
            .path()
            .join(format!("{}.{}", self.written, format.extension()));
        let lost = write(
            picture,
            choice(format, Quality::High),
            &self.encoders,
            &path,
            &running(),
        )
        .unwrap_or_else(|why| panic!("{format:?}: {why:?}"));
        (path, lost)
    }

    fn read(&mut self, path: &Path) -> Picture {
        self.reader
            .read(path, &running())
            .unwrap_or_else(|why| panic!("{}: {why:?}", path.display()))
    }

    fn there_and_back(&mut self, picture: &Picture, format: Format) -> (Picture, Vec<Loss>) {
        let (path, lost) = self.write(picture, format);
        (self.read(&path), lost)
    }
}

fn choice(format: Format, quality: Quality) -> Choice {
    Choice { format, quality }
}

fn running() -> AtomicBool {
    AtomicBool::new(false)
}

fn picture_of(width: u32, height: u32, channels: usize, samples: Samples) -> Picture {
    Picture {
        pixels: PixelBuf::new(width, height, channels, samples).unwrap(),
        space: ColorSpace::srgb(),
        profile: Profile::None,
        exif: None,
        xmp: None,
        extras: Extras::default(),
        format: ImageFormat::Png,
        lost: Vec::new(),
        sixteen: false,
        animated: false,
    }
}

fn eight(width: u32, height: u32, channels: usize, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Picture {
    let samples = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| pixel(x, y).into_iter().take(channels))
        .collect();
    picture_of(width, height, channels, Samples::Eight(samples))
}

/// Colours that change slowly, so that a format with loss keeps them close.
fn smooth(width: u32, height: u32) -> Picture {
    eight(width, height, 3, |x, y| {
        [
            (60 + x * 120 / width) as u8,
            (50 + y * 120 / height) as u8,
            140,
            255,
        ]
    })
}

/// A drawing of a few flat colours with a transparent left half.
fn drawing() -> Picture {
    eight(64, 48, 4, |x, y| {
        let colour = if y < 24 { [200, 40, 40] } else { [30, 90, 180] };
        let alpha = if x < 32 { 0 } else { 255 };
        [colour[0], colour[1], colour[2], alpha]
    })
}

/// The pixel as 8 bit red, green, blue and alpha.
fn at(picture: &Picture, x: u32, y: u32) -> [u8; 4] {
    let pixels = &picture.pixels;
    let channels = pixels.channels();
    let start = (y * pixels.width() + x) as usize * channels;
    let sample = |i: usize| match pixels.samples() {
        Samples::Eight(v) => v[start + i],
        Samples::Sixteen(v) => ((u32::from(v[start + i]) + 128) / 257) as u8,
    };
    let alpha = if channels == 4 { sample(3) } else { 255 };
    [sample(0), sample(1), sample(2), alpha]
}

fn size(picture: &Picture) -> (u32, u32) {
    (picture.pixels.width(), picture.pixels.height())
}

/// The largest and the mean difference of the colours.
fn difference(a: &Picture, b: &Picture) -> (u8, f64) {
    assert_eq!(size(a), size(b));
    let (width, height) = size(a);
    let (mut most, mut sum) = (0, 0.0);
    for y in 0..height {
        for x in 0..width {
            let (p, q) = (at(a, x, y), at(b, x, y));
            for c in 0..3 {
                most = most.max(p[c].abs_diff(q[c]));
                sum += f64::from(p[c].abs_diff(q[c]));
            }
        }
    }
    (most, sum / f64::from(width * height * 3))
}

fn lossless(format: Format) -> bool {
    matches!(
        format,
        Format::Png | Format::Tiff | Format::Bmp | Format::Tga | Format::Qoi
    )
}

#[test]
fn every_format_brings_the_picture_back() {
    let Some(mut bench) = Bench::new() else {
        return;
    };
    // 96 colours, which a GIF holds.
    let few = eight(48, 32, 3, |x, y| {
        [(x / 4) as u8 * 20, (y / 4) as u8 * 30, 90, 255]
    });
    let soft = smooth(96, 64);
    for format in FORMATS {
        let source = if format == Format::Gif { &few } else { &soft };
        let (got, lost) = bench.there_and_back(source, format);
        assert_eq!(size(&got), size(source), "{format:?}");
        assert!(got.opaque(), "{format:?}");
        assert_eq!(lost, [], "{format:?}");
        let (most, mean) = difference(source, &got);
        if lossless(format) || format == Format::Gif {
            assert!(most <= 1, "{format:?}: {most}");
        } else {
            assert!(mean < 3.0, "{format:?}: {mean}");
        }
    }
}

#[test]
fn transparency_stays_where_the_format_has_it() {
    let Some(mut bench) = Bench::new() else {
        return;
    };
    let source = drawing();
    for format in FORMATS {
        let (got, lost) = bench.there_and_back(&source, format);
        if matches!(format, Format::Jpg | Format::Bmp) {
            assert_eq!(lost, [Loss::Transparency], "{format:?}");
            assert!(got.opaque(), "{format:?}");
            let white = at(&got, 8, 12);
            assert!(
                white[..3].iter().all(|c| *c >= 253),
                "{format:?}: {white:?}"
            );
        } else {
            assert_eq!(lost, [], "{format:?}");
            assert_eq!(at(&got, 8, 12)[3], 0, "{format:?}");
            assert_eq!(at(&got, 56, 12)[3], 255, "{format:?}");
        }
        let red = at(&got, 48, 12);
        assert!(
            red[0].abs_diff(200) < 6 && red[1].abs_diff(40) < 6,
            "{format:?}: {red:?}"
        );
    }
}

#[test]
fn transparent_becomes_white_in_jpg() {
    let Some(mut bench) = Bench::new() else {
        return;
    };
    // Half seen: straight alpha over white, not over black.
    let half = eight(16, 16, 4, |_, _| [200, 0, 0, 128]);
    let (got, lost) = bench.there_and_back(&half, Format::Jpg);
    assert_eq!(lost, [Loss::Transparency]);
    let pixel = at(&got, 8, 8);
    assert!(
        pixel[0].abs_diff(227) <= 2 && pixel[1].abs_diff(127) <= 2 && pixel[2].abs_diff(127) <= 2,
        "{pixel:?}"
    );
}

#[test]
fn partial_transparency_is_lost_in_a_gif() {
    let Some(mut bench) = Bench::new() else {
        return;
    };
    let soft = eight(16, 16, 4, |x, _| [10, 20, 30, (x * 17) as u8]);
    let (got, lost) = bench.there_and_back(&soft, Format::Gif);
    assert_eq!(lost, [Loss::Transparency]);
    assert_eq!((at(&got, 0, 0)[3], at(&got, 15, 0)[3]), (0, 255));
}

#[test]
fn an_alpha_channel_with_nothing_transparent_is_no_loss() {
    let Some(mut bench) = Bench::new() else {
        return;
    };
    let solid = eight(16, 16, 4, |x, y| [x as u8, y as u8, 3, 255]);
    for format in [Format::Jpg, Format::Bmp, Format::Gif] {
        assert_eq!(bench.write(&solid, format).1, [], "{format:?}");
    }
}

#[test]
fn odd_sizes_stay() {
    let Some(mut bench) = Bench::new() else {
        return;
    };
    for (width, height) in [(37, 23), (1, 64), (65, 3)] {
        let source = smooth(width, height);
        for format in FORMATS {
            let (got, _) = bench.there_and_back(&source, format);
            assert_eq!(size(&got), (width, height), "{format:?}");
        }
    }
}

#[test]
fn one_pixel_works() {
    let Some(mut bench) = Bench::new() else {
        return;
    };
    let dot = eight(1, 1, 3, |_, _| [200, 100, 50, 255]);
    for format in FORMATS {
        let (got, _) = bench.there_and_back(&dot, format);
        assert_eq!(size(&got), (1, 1), "{format:?}");
        let pixel = at(&got, 0, 0);
        assert!(
            pixel[0].abs_diff(200) < 12 && pixel[1].abs_diff(100) < 12,
            "{format:?}: {pixel:?}"
        );
    }
}

/// CIELAB of a colour of `space`, on D65.
fn lab(rgb: [u8; 4], space: &ColorSpace) -> [f32; 3] {
    let light = [0, 1, 2].map(|c| space.transfer().decode(f32::from(rgb[c]) / 255.0));
    let srgb = space
        .to_srgb()
        .map(|row| row[0] * light[0] + row[1] * light[1] + row[2] * light[2]);
    let xyz = [
        [0.4124, 0.3576, 0.1805],
        [0.2126, 0.7152, 0.0722],
        [0.0193, 0.1192, 0.9505],
    ]
    .map(|row: [f32; 3]| row[0] * srgb[0] + row[1] * srgb[1] + row[2] * srgb[2]);
    let f = |v: f32| {
        if v > 0.008_856 {
            v.cbrt()
        } else {
            7.787 * v + 16.0 / 116.0
        }
    };
    let [x, y, z] = [xyz[0] / 0.9505, xyz[1], xyz[2] / 1.089].map(f);
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

#[test]
fn display_p3_looks_the_same_in_every_format() {
    let Some(mut bench) = Bench::new() else {
        return;
    };
    // Flat patches, inside the colours of sRGB, so that nothing has to be clipped.
    const PATCHES: [[u8; 3]; 4] = [
        [200, 80, 60],
        [120, 170, 110],
        [60, 90, 190],
        [128, 128, 128],
    ];
    for (profile, name) in [
        (Profile::Cicp([12, 13, 0, 1]), "cicp"),
        (Profile::Icc(display_p3_icc()), "icc"),
    ] {
        let mut source = eight(128, 32, 3, |x, _| {
            let patch = PATCHES[(x / 32) as usize];
            [patch[0], patch[1], patch[2], 255]
        });
        source.space = ColorSpace::display_p3();
        source.profile = profile;
        for format in FORMATS {
            let (got, _) = bench.there_and_back(&source, format);
            for (i, patch) in PATCHES.iter().enumerate() {
                let x = i as u32 * 32 + 16;
                let wanted = lab([patch[0], patch[1], patch[2], 255], &source.space);
                let found = lab(at(&got, x, 16), &got.space);
                let apart = (0..3)
                    .map(|c| (wanted[c] - found[c]).powi(2))
                    .sum::<f32>()
                    .sqrt();
                assert!(apart < 2.0, "{name} {format:?} patch {i}: {apart}");
            }
        }
    }
}

/// A little-endian EXIF block with a camera, an orientation of 6, a date and a place.
fn shot_exif() -> Vec<u8> {
    fn ifd(out: &mut Vec<u8>, entries: &[(u16, u16, u32, [u8; 4])]) {
        out.extend((entries.len() as u16).to_le_bytes());
        for (tag, kind, count, value) in entries {
            out.extend(tag.to_le_bytes());
            out.extend(kind.to_le_bytes());
            out.extend(count.to_le_bytes());
            out.extend(value);
        }
        out.extend([0; 4]);
    }
    let long = |v: u32| v.to_le_bytes();
    // IFD0 at 8 (4 entries), the EXIF IFD at 62 (1), the GPS IFD at 80 (4), then the values: the
    // date at 134, the latitude at 154, the longitude at 178.
    let mut out = b"II\x2a\0\x08\0\0\0".to_vec();
    ifd(
        &mut out,
        &[
            (0x010F, 2, 4, *b"Cam\0"),
            (0x0112, 3, 1, long(6)),
            (0x8769, 4, 1, long(62)),
            (0x8825, 4, 1, long(80)),
        ],
    );
    ifd(&mut out, &[(0x9003, 2, 20, long(134))]);
    ifd(
        &mut out,
        &[
            (1, 2, 2, *b"N\0\0\0"),
            (2, 5, 3, long(154)),
            (3, 2, 2, *b"E\0\0\0"),
            (4, 5, 3, long(178)),
        ],
    );
    assert_eq!(out.len(), 134);
    out.extend(b"2024:05:06 07:08:09\0");
    for degrees in [[45u32, 30, 0], [9, 10, 0]] {
        for part in degrees {
            out.extend(long(part));
            out.extend(long(1));
        }
    }
    out
}

#[test]
fn date_and_place_stay_where_the_format_holds_them() {
    let Some(mut bench) = Bench::new() else {
        return;
    };
    let mut source = smooth(40, 24);
    // As the reader gives it: upright, the orientation already 1.
    let mut block = shot_exif();
    block[30] = 1;
    source.exif = Some(block);
    source.xmp = Some(
        br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"/></x:xmpmeta>"#
            .to_vec(),
    );
    for format in FORMATS {
        let (path, lost) = bench.write(&source, format);
        let found = meta::read(&path);
        let keeps = matches!(
            format,
            Format::Jpg | Format::Png | Format::WebP | Format::Avif | Format::Tiff
        );
        if keeps {
            assert!(found.exif.taken.is_some(), "{format:?}");
            assert!(found.exif.has_gps, "{format:?}");
            assert_eq!(found.exif.make.as_deref(), Some("Cam"), "{format:?}");
        }
        // AVIF holds no XMP, the last four nothing.
        let held: &[Loss] = if keeps && format != Format::Avif {
            assert_eq!(found.xmp.len(), 1, "{format:?}");
            &[]
        } else if format == Format::Gif {
            // The gradient has more colours than a GIF.
            &[Loss::Metadata, Loss::Colours]
        } else {
            &[Loss::Metadata]
        };
        assert_eq!(lost, held, "{format:?}");
        // Upright, and opened as such.
        assert_eq!(size(&bench.read(&path)), (40, 24), "{format:?}");
    }
}

#[test]
fn an_iphone_picture_arrives_upright_with_its_colours() {
    let Some(mut bench) = Bench::new() else {
        return;
    };
    let turned = Turned::all().nth(5).unwrap();
    // Display P3, as an iPhone says it.
    let colr = [b"prof".as_slice(), &display_p3_icc()].concat();
    let path = bench.dir.path().join("photo.heic");
    let bytes = coloured_heif(Codec::Hevc, false, turned, Some(&colr));
    std::fs::write(&path, bytes).unwrap();
    let source = bench.read(&path);
    assert_eq!(source.profile, Profile::Icc(display_p3_icc()));
    for format in [Format::Jpg, Format::Avif, Format::WebP, Format::Png] {
        let (got, lost) = bench.there_and_back(&source, format);
        assert_eq!(size(&got), size(&source), "{format:?}");
        assert!(difference(&source, &got).1 < 6.0, "{format:?}");
        let p3 = ColorSpace::display_p3().to_srgb();
        assert!(
            (got.space.to_srgb()[0][0] - p3[0][0]).abs() < 0.01,
            "{format:?}"
        );
        assert!(!lost.contains(&Loss::Transparency), "{format:?}");
    }
}

#[test]
fn sixteen_bits_stay_in_png_and_tiff() {
    let Some(mut bench) = Bench::new() else {
        return;
    };
    for channels in [3, 4] {
        // Numbers that no 8 bit sample gives.
        let samples: Vec<u16> = (0..40 * 70 * channels)
            .map(|i| (i * 7 + 1) as u16)
            .collect();
        let mut source = picture_of(40, 70, channels, Samples::Sixteen(samples.clone()));
        source.sixteen = true;
        for format in [Format::Png, Format::Tiff] {
            let (got, lost) = bench.there_and_back(&source, format);
            assert_eq!(lost, [], "{format:?}");
            assert!(
                got.pixels.samples() == &Samples::Sixteen(samples.clone()),
                "{format:?} {channels}"
            );
        }
        for format in FORMATS {
            if matches!(format, Format::Png | Format::Tiff) {
                continue;
            }
            assert!(
                bench.write(&source, format).1.contains(&Loss::Depth),
                "{format:?}"
            );
        }
    }
}

#[test]
fn sixteen_bits_are_rounded_to_eight() {
    let Some(mut bench) = Bench::new() else {
        return;
    };
    // 0.6 of a step above 100 and 0.4 above it.
    let samples = [25_855u16, 25_803, 25_700].repeat(64);
    let source = picture_of(8, 8, 3, Samples::Sixteen(samples));
    let (got, _) = bench.there_and_back(&source, Format::Bmp);
    assert_eq!(at(&got, 3, 3), [101, 100, 100, 255]);
}

#[test]
fn a_grey_picture_stays_grey() {
    let dir = tempfile::tempdir().unwrap();
    let grey = eight(24, 16, 3, |x, _| {
        [x as u8 * 9, x as u8 * 9, x as u8 * 9, 255]
    });
    let to = |format: Format| {
        let path = dir.path().join(format.extension());
        let choice = choice(format, Quality::High);
        write(&grey, choice, &Encoders::default(), &path, &running()).unwrap();
        std::fs::read(path).unwrap()
    };
    let jpg = image::load_from_memory_with_format(&to(Format::Jpg), image::ImageFormat::Jpeg);
    assert_eq!(jpg.unwrap().color(), image::ColorType::L8);
    let png = to(Format::Png);
    assert_eq!(png[25], 0);
    let tiff = to(Format::Tiff);
    let ifd = u32::from_le_bytes(tiff[4..8].try_into().unwrap()) as usize;
    let count = usize::from(u16::from_le_bytes([tiff[ifd], tiff[ifd + 1]]));
    let samples = (0..count)
        .map(|i| &tiff[ifd + 2 + i * 12..][..12])
        .find(|e| e[..2] == 277u16.to_le_bytes())
        .unwrap();
    assert_eq!(samples[8], 1);
    if let Some(mut bench) = Bench::new() {
        for format in [Format::Png, Format::Tiff] {
            let (got, _) = bench.there_and_back(&grey, format);
            assert_eq!(difference(&grey, &got).0, 0, "{format:?}");
        }
    }
}

#[test]
fn the_print_size_stays_or_is_told() {
    let mut source = smooth(16, 16);
    source.extras.png.pixel_dims = Some(png::PixelDimensions {
        xppu: 11_811,
        yppu: 11_811,
        unit: png::Unit::Meter,
    });
    let dir = tempfile::tempdir().unwrap();
    for format in FORMATS {
        let path = dir.path().join(format.extension());
        let choice = choice(format, Quality::High);
        let lost = write(&source, choice, &Encoders::default(), &path, &running()).unwrap();
        let held = matches!(
            format,
            Format::Jpg | Format::Png | Format::Tiff | Format::Bmp
        );
        assert_eq!(lost.is_empty(), held, "{format:?}: {lost:?}");
        let bytes = std::fs::read(path).unwrap();
        match format {
            // 300 dots for each inch.
            Format::Jpg => assert_eq!(bytes[13..18], [1, 1, 44, 1, 44]),
            Format::Bmp => assert_eq!(bytes[38..42], 11_811u32.to_le_bytes()),
            _ => {}
        }
    }
}

#[test]
fn what_the_source_loses_is_told_by_its_kind() {
    let dir = tempfile::tempdir().unwrap();
    let mut source = smooth(8, 8);
    source.animated = true;
    source.lost = vec![
        Dropped::GainMap,
        Dropped::MotionClip,
        Dropped::LivePhoto,
        Dropped::Xmp,
        Dropped::OtherPictures,
    ];
    let path = dir.path().join("a.png");
    let choice = choice(Format::Png, Quality::High);
    assert_eq!(
        write(&source, choice, &Encoders::default(), &path, &running()).unwrap(),
        [Loss::Animation, Loss::Hdr, Loss::Clip, Loss::Metadata]
    );
}

fn png_file(width: u32, height: u32, color: png::ColorType, pixels: &[u8], text: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(color);
    if text {
        encoder
            .add_text_chunk("Comment".into(), "by hand".into())
            .unwrap();
    }
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(pixels).unwrap();
    writer.finish().unwrap();
    out
}

#[test]
fn will_lose_agrees_with_write() {
    let Some(mut bench) = Bench::new() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let colours: Vec<u8> = (0..32 * 32)
        .flat_map(|i| [i as u8, (i / 4) as u8, 7])
        .collect();
    let holed: Vec<u8> = (0..32 * 32)
        .flat_map(|i| [i as u8, 9, 7, if i % 32 < 16 { 0 } else { 255 }])
        .collect();
    let deep: Vec<u8> = (0..32 * 32 * 6).map(|i| (i % 251) as u8).collect();
    let mut deep_png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut deep_png, 32, 32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Sixteen);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&deep).unwrap();
    }
    let mut shot = Vec::new();
    {
        let mut source = smooth(32, 32);
        source.exif = Some(shot_exif());
        let (path, _) = bench.write(&source, Format::Jpg);
        shot.extend(std::fs::read(path).unwrap());
    }
    let mut files = vec![
        (
            "rgb.png",
            png_file(32, 32, png::ColorType::Rgb, &colours, false),
        ),
        (
            "text.png",
            png_file(32, 32, png::ColorType::Rgb, &colours, true),
        ),
        (
            "holed.png",
            png_file(32, 32, png::ColorType::Rgba, &holed, false),
        ),
        ("deep.png", deep_png),
        ("shot.jpg", shot),
    ];
    for format in [Format::WebP, Format::Gif, Format::Tiff, Format::Qoi] {
        let (path, _) = bench.write(&drawing(), format);
        let name = match format {
            Format::WebP => "drawing.webp",
            Format::Gif => "drawing.gif",
            Format::Tiff => "drawing.tif",
            _ => "drawing.qoi",
        };
        files.push((name, std::fs::read(path).unwrap()));
    }
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/image");
    for entry in std::fs::read_dir(fixtures).unwrap().flatten() {
        let path = entry.path();
        // Pictures that are read; the rest of the folder is for other tests.
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        if picture_facts(&path).is_ok() && bench.reader.read(&path, &running()).is_ok() {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            files.push((name.leak(), bytes));
        }
    }
    for (name, bytes) in files {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        let facts = picture_facts(&path).unwrap();
        let picture = bench.read(&path);
        // A file that says it has alpha and uses none of it: the headers cannot tell.
        let unused_alpha = facts.transparent == Some(true) && picture.opaque();
        for format in FORMATS {
            if fits(format, size(&picture)).is_err() {
                continue;
            }
            let before = will_lose(&facts, format);
            let (_, after) = bench.write(&picture, format);
            for loss in &before {
                assert!(
                    after.contains(loss) || *loss == Loss::Transparency && unused_alpha,
                    "{name} to {format:?}: {loss:?} was told and did not happen ({after:?})"
                );
            }
            for loss in &after {
                // Only the pixels say these of a GIF.
                let unknown =
                    *loss == Loss::Colours || format == Format::Gif && *loss == Loss::Transparency;
                assert!(
                    unknown || before.contains(loss),
                    "{name} to {format:?}: {loss:?} was not told ({before:?})"
                );
            }
        }
    }
}

#[test]
fn a_gif_keeps_few_colours_and_tells_of_many() {
    let Some(mut bench) = Bench::new() else {
        return;
    };
    // 256 colours.
    let few = eight(64, 64, 3, |x, y| {
        [(x / 4) as u8 * 16, (y / 4) as u8 * 16, 77, 255]
    });
    let (got, lost) = bench.there_and_back(&few, Format::Gif);
    assert_eq!((difference(&few, &got).0, lost), (0, vec![]));
    let many = smooth(200, 150);
    let (got, lost) = bench.there_and_back(&many, Format::Gif);
    assert_eq!(lost, [Loss::Colours]);
    let (most, mean) = difference(&many, &got);
    assert!(mean < 6.0 && most < 48, "{most} {mean}");
}

#[test]
fn sizes_a_format_cannot_hold_are_refused_before_the_start() {
    for (format, size) in [
        (Format::WebP, (16_384, 1)),
        (Format::Jpg, (65_536, 1)),
        (Format::Avif, (20_000, 2_000)),
        (Format::Avif, (3, 10_000_000)),
    ] {
        assert_eq!(fits(format, size), Err(Refusal::TooLarge), "{format:?}");
    }
    for (format, size) in [
        (Format::WebP, (16_383, 16_383)),
        // Too wide for SVT-AV1, small enough for ravif.
        (Format::Avif, (20_000, 1_000)),
        (Format::Avif, (8_000, 6_000)),
        (Format::Png, (65_535, 6_000)),
    ] {
        assert_eq!(fits(format, size), Ok(()), "{format:?}");
    }
    let dir = tempfile::tempdir().unwrap();
    let wide = eight(16_384, 1, 3, |_, _| [1, 2, 3, 255]);
    let to = dir.path().join("a.webp");
    let choice = choice(Format::WebP, Quality::High);
    assert_eq!(
        write(&wide, choice, &Encoders::default(), &to, &running()),
        Err(Failure::Refused(Refusal::TooLarge))
    );
    assert!(!to.exists());
}

#[test]
fn avif_works_without_ffmpeg_and_gets_smaller_with_the_level() {
    let Some(mut bench) = Bench::new() else {
        return;
    };
    // Detail, so that the quality shows in the size.
    let source = eight(160, 120, 3, |x, y| {
        [
            (x * 7 % 256) as u8,
            (y * 11 % 256) as u8,
            ((x * y) % 256) as u8,
            255,
        ]
    });
    for encoders in [Encoders::default(), encoders()] {
        let sizes: Vec<u64> = [Quality::High, Quality::Medium, Quality::Small]
            .into_iter()
            .map(|quality| {
                let path = bench.dir.path().join("level.avif");
                let choice = choice(Format::Avif, quality);
                write(&source, choice, &encoders, &path, &running()).unwrap();
                assert_eq!(size(&bench.read(&path)), (160, 120));
                std::fs::metadata(path).unwrap().len()
            })
            .collect();
        assert!(sizes[0] > sizes[1] && sizes[1] > sizes[2], "{sizes:?}");
    }
}

#[test]
fn an_ffmpeg_that_cannot_run_is_a_tool_failure() {
    let dir = tempfile::tempdir().unwrap();
    let encoders = Encoders {
        ffmpeg: Some(dir.path().join("no-ffmpeg")),
    };
    let to = dir.path().join("a.avif");
    let choice = choice(Format::Avif, Quality::High);
    let got = write(&smooth(16, 16), choice, &encoders, &to, &running());
    assert!(matches!(got, Err(Failure::Tool(_))), "{got:?}");
    assert!(!to.exists());
}

#[test]
fn a_cancel_ends_an_avif_at_once() {
    let source = smooth(3000, 2000);
    for encoders in [Encoders::default(), encoders()] {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("a.avif");
        let cancel = AtomicBool::new(false);
        let choice = choice(Format::Avif, Quality::High);
        let (got, took) = std::thread::scope(|scope| {
            let write = scope.spawn(|| write(&source, choice, &encoders, &to, &cancel));
            std::thread::sleep(Duration::from_millis(300));
            let began = Instant::now();
            cancel.store(true, Ordering::Relaxed);
            (write.join().unwrap(), began.elapsed())
        });
        assert_eq!(got, Err(Failure::Cancelled));
        assert!(
            took < Duration::from_secs(1),
            "{:?} {took:?}",
            encoders.ffmpeg
        );
        assert!(!to.exists());
    }
}

#[test]
fn a_folder_that_is_gone_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    for format in FORMATS {
        let to = dir.path().join("gone").join("a");
        let choice = choice(format, Quality::High);
        let got = write(&smooth(8, 8), choice, &Encoders::default(), &to, &running());
        assert_eq!(got, Err(Failure::Missing), "{format:?}");
    }
}

/// Writes what is looked at by eye: AVIF at three levels on a screenshot with coloured text, a
/// transparent drawing in each format and a photo as a GIF. `LANTERNA_LOOK` names the folder,
/// which holds `screen.png`, `drawing.png` and `photo.png`.
#[test]
#[ignore = "for a person to look at"]
fn pictures_to_look_at() {
    let folder = PathBuf::from(std::env::var_os("LANTERNA_LOOK").expect("LANTERNA_LOOK"));
    let mut bench = Bench::new().expect("libmpv");
    let mut show = |from: &str, format: Format, quality: Quality, name: String| {
        let source = bench.read(&folder.join(from));
        let to = folder.join(format!("{name}.{}", format.extension()));
        let choice = choice(format, quality);
        write(&source, choice, &bench.encoders, &to, &running()).unwrap();
        let back = bench.read(&to);
        let png = choice_png();
        let shown = folder.join(format!("{name}-seen.png"));
        write(&back, png, &bench.encoders, &shown, &running()).unwrap();
        println!("{name}: {} bytes", std::fs::metadata(to).unwrap().len());
    };
    for (quality, level) in [
        (Quality::High, "high"),
        (Quality::Medium, "medium"),
        (Quality::Small, "small"),
    ] {
        show(
            "screen.png",
            Format::Avif,
            quality,
            format!("screen-{level}"),
        );
    }
    for format in FORMATS {
        show(
            "drawing.png",
            format,
            Quality::High,
            format!("drawing-{}", format.id()),
        );
    }
    show("photo.png", Format::Gif, Quality::High, "photo".into());
}

fn choice_png() -> Choice {
    choice(Format::Png, Quality::High)
}

/// Each format and level on the pictures of `LANTERNA_TIMES` (`photo.png`, `screen.png`): the
/// median of five writes, and the bytes.
#[test]
#[ignore = "timing"]
fn times() {
    let folder = PathBuf::from(std::env::var_os("LANTERNA_TIMES").expect("LANTERNA_TIMES"));
    let mut bench = Bench::new().expect("libmpv");
    for name in ["photo.png", "screen.png"] {
        let source = bench.read(&folder.join(name));
        for format in FORMATS {
            let levels: &[Quality] = if format.lossless() || format == Format::Gif {
                &[Quality::High]
            } else {
                &[Quality::High, Quality::Medium, Quality::Small]
            };
            for &quality in levels {
                let to = bench.dir.path().join("timed");
                let mut runs: Vec<Duration> = (0..5)
                    .map(|_| {
                        let began = Instant::now();
                        let choice = choice(format, quality);
                        write(&source, choice, &bench.encoders, &to, &running()).unwrap();
                        began.elapsed()
                    })
                    .collect();
                runs.sort();
                println!(
                    "{name} {} {quality:?}: {} ms, {} KiB",
                    format.id(),
                    runs[2].as_millis(),
                    std::fs::metadata(to).unwrap().len() / 1024
                );
            }
        }
    }
}
