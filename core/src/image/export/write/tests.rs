use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use super::super::{Picture, PictureReader, picture_facts, will_lose};
use super::{Encoders, Raster, Want, avif, fits, write};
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
    let lib = path.and_then(|path| MpvLib::load(&path).ok());
    if lib.is_none() {
        eprintln!("SKIPPED: no libmpv (LANTERNA_MPV_DLL)");
    }
    lib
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
    Encoders::probe(ffmpeg().as_deref())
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
        followed: true,
        profile_lost: false,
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
            if fits(format, size(&picture), &bench.encoders).is_err() {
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
    let svt = Encoders {
        svt_av1: Some("ffmpeg".into()),
    };
    let none = Encoders::default();
    for (format, size) in [
        (Format::WebP, (16_384, 1)),
        (Format::Jpg, (65_536, 1)),
        (Format::Avif, (20_000, 2_000)),
        (Format::Avif, (3, 10_000_000)),
    ] {
        assert_eq!(
            fits(format, size, &svt),
            Err(Refusal::TooLarge),
            "{format:?}"
        );
    }
    for (format, size) in [
        (Format::WebP, (16_383, 16_383)),
        // Too wide for SVT-AV1, small enough for ravif.
        (Format::Avif, (20_000, 1_000)),
        (Format::Avif, (8_000, 6_000)),
        (Format::Png, (65_535, 6_000)),
    ] {
        assert_eq!(fits(format, size, &svt), Ok(()), "{format:?}");
    }
    // Without SVT-AV1 the 48 megapixels are beyond what writes AVIF.
    assert_eq!(
        fits(Format::Avif, (8_000, 6_000), &none),
        Err(Refusal::TooLarge)
    );
    assert_eq!(fits(Format::Avif, (20_000, 1_000), &none), Ok(()));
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
    // One that was there when it was asked.
    let encoders = Encoders {
        svt_av1: Some(dir.path().join("no-ffmpeg")),
    };
    let to = dir.path().join("a.avif");
    let choice = choice(Format::Avif, Quality::High);
    let got = write(&smooth(16, 16), choice, &encoders, &to, &running());
    assert!(matches!(got, Err(Failure::Tool(_))), "{got:?}");
    assert!(!to.exists());
}

/// Far less than the whole encode of either picture takes: half a minute and more.
#[test]
fn a_cancel_ends_an_avif_at_once() {
    // SVT-AV1 is quick: it gets a large picture of noise.
    let large = eight(6000, 4000, 3, |x, y| {
        let mixed = x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503);
        let [r, g, b, _] = mixed.wrapping_mul(2_654_435_761).to_be_bytes();
        [r, g, b, 255]
    });
    let cases = [
        (Encoders::default(), smooth(3000, 2000)),
        (encoders(), large),
    ];
    for (encoders, source) in cases {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("a.avif");
        let cancel = AtomicBool::new(false);
        let choice = choice(Format::Avif, Quality::High);
        let (starting, started) = mpsc::channel();
        let (got, took) = std::thread::scope(|scope| {
            let write = scope.spawn(|| {
                avif::STARTING_FFMPEG.set(Some(starting));
                write(&source, choice, &encoders, &to, &cancel)
            });
            // With `ffmpeg`, only once it runs: that it is killed is part of the answer.
            if encoders.svt_av1.is_some() {
                started.recv_timeout(Duration::from_secs(120)).unwrap();
            }
            std::thread::sleep(Duration::from_millis(300));
            let began = Instant::now();
            cancel.store(true, Ordering::Relaxed);
            (write.join().unwrap(), began.elapsed())
        });
        assert_eq!(got, Err(Failure::Cancelled));
        assert!(
            took < Duration::from_secs(5),
            "{:?} {took:?}",
            encoders.svt_av1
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

/// An `ffmpeg` of before SVT-AV1: it lists its encoders and stops at the options of the one asked.
fn old_ffmpeg(dir: &Path) -> PathBuf {
    let (name, script) = if cfg!(windows) {
        (
            "ffmpeg.cmd",
            "@echo off\r\n\
             if \"%~2\"==\"-encoders\" (\r\necho  V....D libaom-av1           AV1\r\nexit /b 0\r\n)\r\n\
             if \"%~2\"==\"-muxers\" exit /b 0\r\n\
             echo Unrecognized option 'svtav1-params'. 1>&2\r\nexit /b 8\r\n",
        )
    } else {
        (
            "ffmpeg",
            "#!/bin/sh\n\
             case \"$2\" in\n\
             -encoders) echo ' V....D libaom-av1           AV1'; exit 0 ;;\n\
             -muxers) exit 0 ;;\n\
             esac\n\
             echo \"Unrecognized option 'svtav1-params'.\" >&2\nexit 8\n",
        )
    };
    let path = dir.join(name);
    std::fs::write(&path, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path
}

#[test]
fn an_ffmpeg_without_svt_av1_leaves_avif_to_ravif() {
    let dir = tempfile::tempdir().unwrap();
    let encoders = Encoders::probe(Some(&old_ffmpeg(dir.path())));
    assert!(encoders.svt_av1.is_none());
    // Known before the start: `ravif` stops at 24 megapixels.
    assert_eq!(
        fits(Format::Avif, (8_000, 6_000), &encoders),
        Err(Refusal::TooLarge)
    );
    let to = dir.path().join("a.avif");
    let choice = choice(Format::Avif, Quality::High);
    write(&smooth(16, 16), choice, &encoders, &to, &running()).unwrap();
    assert!(to.is_file());
}

/// A version 2 profile of grey pictures with one tone curve, of the power `gamma`; with none when
/// `gamma` is `None`.
fn grey_icc(gamma: Option<f64>) -> Vec<u8> {
    let mut out = vec![0u8; 128];
    out[8..12].copy_from_slice(&[2, 0x40, 0, 0]);
    out[12..16].copy_from_slice(b"mntr");
    out[16..20].copy_from_slice(b"GRAY");
    out[20..24].copy_from_slice(b"XYZ ");
    out[36..40].copy_from_slice(b"acsp");
    out[68..80].copy_from_slice(&[0, 0, 0xF6, 0xD6, 0, 1, 0, 0, 0, 0, 0xD3, 0x2D]);
    match gamma {
        Some(gamma) => {
            out.extend(1u32.to_be_bytes());
            out.extend(b"kTRC");
            out.extend(144u32.to_be_bytes());
            out.extend(14u32.to_be_bytes());
            out.extend(b"curv\0\0\0\0\0\0\0\x01");
            out.extend(((gamma * 256.0).round() as u16).to_be_bytes());
            out.extend([0, 0]);
        }
        None => out.extend(0u32.to_be_bytes()),
    }
    let len = out.len() as u32;
    out[..4].copy_from_slice(&len.to_be_bytes());
    out
}

fn grey_png(icc: Vec<u8>, sixteen: bool) -> Vec<u8> {
    let mut info = png::Info::with_size(16, 16);
    info.color_type = png::ColorType::Grayscale;
    info.bit_depth = if sixteen {
        png::BitDepth::Sixteen
    } else {
        png::BitDepth::Eight
    };
    info.icc_profile = Some(icc.into());
    let mut out = Vec::new();
    let mut writer = png::Encoder::with_info(&mut out, info)
        .unwrap()
        .write_header()
        .unwrap();
    // Half of the range in every pixel.
    let data = if sixteen {
        [0x80, 0x00].repeat(256)
    } else {
        vec![128; 256]
    };
    writer.write_image_data(&data).unwrap();
    writer.finish().unwrap();
    out
}

#[test]
fn a_grey_profile_becomes_srgb_grey() {
    let Some(mut bench) = Bench::new() else {
        return;
    };
    // Half of the range with a gamma of 1.8 is 146 of 255 in sRGB.
    let icc = grey_icc(Some(1.8));
    let mut jpeg = Vec::new();
    let mut encoder = jpeg_encoder::Encoder::new(&mut jpeg, 100);
    encoder.add_icc_profile(&icc).unwrap();
    encoder
        .encode(&[128; 256], 16, 16, jpeg_encoder::ColorType::Luma)
        .unwrap();
    let files = [
        ("a.png", grey_png(icc.clone(), false)),
        ("b.png", grey_png(icc.clone(), true)),
        ("c.jpg", jpeg),
        ("d.tif", grey_tiff(&[(34675, 7, icc.clone())], 1)),
    ];
    for (name, bytes) in files {
        let path = bench.dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        let got = bench.read(&path);
        assert_eq!(got.profile, Profile::None, "{name}");
        let pixel = at(&got, 8, 8);
        assert!(pixel[0].abs_diff(146) <= 1, "{name}: {pixel:?}");
        assert_eq!((pixel[0], pixel[1]), (pixel[1], pixel[2]), "{name}");
        let sixteen = matches!(got.pixels.samples(), Samples::Sixteen(_));
        assert_eq!(sixteen, name == "b.png", "{name}");
        let (_, lost) = bench.write(&got, Format::Png);
        assert_eq!(lost, [], "{name}");
    }
    // A profile that cannot be followed is left out, and said.
    let path = bench.dir.path().join("e.png");
    std::fs::write(&path, grey_png(grey_icc(None), false)).unwrap();
    let got = bench.read(&path);
    assert_eq!(at(&got, 8, 8), [128, 128, 128, 255]);
    assert_eq!(bench.write(&got, Format::Png).1, [Loss::Metadata]);
}

/// A 16x16 TIFF of half grey in every sample, with 1 or 3 samples for a pixel and the tags of
/// `extra` (tag, type, bytes).
fn grey_tiff(extra: &[(u16, u16, Vec<u8>)], samples: u16) -> Vec<u8> {
    let pixels = vec![128u8; 256 * usize::from(samples)];
    let mut entries: Vec<(u16, u16, Vec<u8>)> = vec![
        (256, 3, 16u16.to_le_bytes().to_vec()),
        (257, 3, 16u16.to_le_bytes().to_vec()),
        (258, 3, 8u16.to_le_bytes().repeat(samples.into())),
        (259, 3, 1u16.to_le_bytes().to_vec()),
        (
            262,
            3,
            (if samples == 1 { 1u16 } else { 2 }).to_le_bytes().to_vec(),
        ),
        (273, 4, 8u32.to_le_bytes().to_vec()),
        (277, 3, samples.to_le_bytes().to_vec()),
        (278, 3, 16u16.to_le_bytes().to_vec()),
        (279, 4, (pixels.len() as u32).to_le_bytes().to_vec()),
    ];
    entries.extend_from_slice(extra);
    entries.sort_by_key(|e| e.0);
    let mut out = b"II\x2a\0\0\0\0\0".to_vec();
    out.extend(&pixels);
    let mut table = (entries.len() as u16).to_le_bytes().to_vec();
    for (tag, kind, value) in entries {
        let unit = match kind {
            3 => 2,
            4 => 4,
            5 => 8,
            _ => 1,
        };
        table.extend(tag.to_le_bytes());
        table.extend(kind.to_le_bytes());
        table.extend(((value.len() / unit) as u32).to_le_bytes());
        if value.len() <= 4 {
            let mut held = value.clone();
            held.resize(4, 0);
            table.extend(held);
        } else {
            table.extend((out.len() as u32).to_le_bytes());
            out.extend(&value);
            out.resize(out.len() + out.len() % 2, 0);
        }
    }
    table.extend([0; 4]);
    let at = out.len() as u32;
    out[4..8].copy_from_slice(&at.to_le_bytes());
    out.extend(table);
    out
}

fn rationals(values: &[u32], denominator: u32) -> Vec<u8> {
    values
        .iter()
        .flat_map(|v| [v.to_le_bytes(), denominator.to_le_bytes()].concat())
        .collect()
}

#[test]
fn a_tga_is_written_plain_row_after_row() {
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("a.tga");
    // Every row is one long run: a packer would cross the lines.
    let source = eight(5, 3, 3, |_, y| [y as u8 * 10, 20, 30, 255]);
    let choice = choice(Format::Tga, Quality::High);
    write(&source, choice, &Encoders::default(), &to, &running()).unwrap();
    let file = std::fs::read(to).unwrap();
    // True colour without compression, 5 by 3, 24 bits, the top row first.
    assert_eq!(file[2], 2);
    assert_eq!(file[12..18], [5, 0, 3, 0, 24, 0x20]);
    let rows: Vec<u8> = (0..3u8).flat_map(|y| [30, 20, y * 10].repeat(5)).collect();
    assert_eq!(file[18..18 + 45], rows);
}

#[test]
fn a_tiff_says_its_alpha_is_not_multiplied() {
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("a.tif");
    let choice = choice(Format::Tiff, Quality::High);
    write(&drawing(), choice, &Encoders::default(), &to, &running()).unwrap();
    let file = std::fs::read(to).unwrap();
    let ifd = u32::from_le_bytes(file[4..8].try_into().unwrap()) as usize;
    let count = usize::from(u16::from_le_bytes([file[ifd], file[ifd + 1]]));
    let extra = (0..count)
        .map(|i| &file[ifd + 2 + i * 12..][..12])
        .find(|e| e[..2] == 338u16.to_le_bytes())
        .unwrap();
    assert_eq!(extra[8..10], 2u16.to_le_bytes());
}

/// The most a colour differs from the drawing it came from, both laid over white.
fn over_white(source: &Picture, got: &Picture) -> u8 {
    let (width, height) = size(source);
    let mut most = 0;
    for y in 0..height {
        for x in 0..width {
            let [a, b] = [source, got].map(|picture| {
                let p = at(picture, x, y);
                [0, 1, 2].map(|c| {
                    let alpha = u32::from(p[3]);
                    ((u32::from(p[c]) * alpha + 255 * (255 - alpha) + 127) / 255) as u8
                })
            });
            most = (0..3).fold(most, |most, c| most.max(a[c].abs_diff(b[c])));
        }
    }
    most
}

/// White shapes with edges on odd places over `hidden`, which is transparent.
fn over_hidden(hidden: [u8; 3]) -> Picture {
    eight(96, 64, 4, |x, y| {
        let seen = (7..33).contains(&x) && (5..41).contains(&y) || x > 50 && x % 6 < 3 && y > 20;
        let c = if seen { [255; 3] } else { hidden };
        [c[0], c[1], c[2], if seen { 255 } else { 0 }]
    })
}

#[test]
fn a_hidden_colour_does_not_show_at_the_edges() {
    let Some(mut bench) = Bench::new() else {
        return;
    };
    let mut worst = Vec::new();
    for hidden in [[255, 0, 0], [0, 0, 0]] {
        let source = over_hidden(hidden);
        for encoders in [Encoders::default(), encoders()] {
            for (format, quality) in [
                (Format::Avif, Quality::High),
                (Format::Avif, Quality::Small),
                (Format::WebP, Quality::Medium),
                (Format::WebP, Quality::Small),
            ] {
                let to = bench
                    .dir
                    .path()
                    .join(format!("edge.{}", format.extension()));
                let choice = choice(format, quality);
                write(&source, choice, &encoders, &to, &running()).unwrap();
                let got = bench.read(&to);
                let most = over_white(&source, &got);
                println!(
                    "{hidden:?} {format:?} {quality:?} svt={}: {most}",
                    encoders.svt_av1.is_some()
                );
                worst.push(most);
            }
        }
    }
    assert!(worst.iter().all(|most| *most <= 12), "{worst:?}");
}

#[test]
fn a_cancel_ends_a_long_write_soon() {
    // Noise, so that compressing takes long.
    let mut state = 1u32;
    let samples: Vec<u8> = (0..4000 * 3000 * 3)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect();
    let source = picture_of(4000, 3000, 3, Samples::Eight(samples));
    for format in [Format::Jpg, Format::Png, Format::Tiff, Format::Gif] {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("a");
        let cancel = AtomicBool::new(false);
        let choice = choice(format, Quality::High);
        let (got, took) = std::thread::scope(|scope| {
            let write = scope.spawn(|| write(&source, choice, &Encoders::default(), &to, &cancel));
            std::thread::sleep(Duration::from_millis(200));
            let began = Instant::now();
            cancel.store(true, Ordering::Relaxed);
            (write.join().unwrap(), began.elapsed())
        });
        println!("{format:?}: {took:?} {:?}", got);
        assert_eq!(got, Err(Failure::Cancelled), "{format:?}");
        assert!(took < Duration::from_millis(900), "{format:?}: {took:?}");
    }
}

#[test]
fn the_print_size_of_a_jpeg_and_a_tiff_is_carried_or_told() {
    let Some(mut bench) = Bench::new() else {
        return;
    };
    let mut jpeg = Vec::new();
    let mut encoder = jpeg_encoder::Encoder::new(&mut jpeg, 90);
    encoder.set_density(jpeg_encoder::PixelDensity {
        density: (300, 150),
        unit: jpeg_encoder::PixelDensityUnit::Inches,
    });
    encoder
        .encode(&[90; 256 * 3], 16, 16, jpeg_encoder::ColorType::Rgb)
        .unwrap();
    let tags = [
        (282, 5, rationals(&[300], 1)),
        (283, 5, rationals(&[150], 1)),
        (296, 3, 2u16.to_le_bytes().to_vec()),
    ];
    for (name, bytes) in [("a.jpg", jpeg), ("a.tif", grey_tiff(&tags, 3))] {
        let path = bench.dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        let facts = picture_facts(&path).unwrap();
        assert!(
            !will_lose(&facts, Format::Png).contains(&Loss::Metadata),
            "{name}"
        );
        assert_eq!(will_lose(&facts, Format::WebP), [Loss::Metadata], "{name}");
        let got = bench.read(&path);
        let dims = got
            .extras
            .png
            .pixel_dims
            .unwrap_or_else(|| panic!("{name}"));
        assert_eq!((dims.xppu, dims.yppu), (11_811, 5_906), "{name}");
        assert_eq!(
            bench.write(&got, Format::WebP).1,
            [Loss::Metadata],
            "{name}"
        );
    }
}

#[test]
fn sixteen_bit_grey_stays_grey() {
    let samples: Vec<u16> = (0..24 * 16u16).flat_map(|i| [i * 161 + 1; 3]).collect();
    let mut source = picture_of(24, 16, 3, Samples::Sixteen(samples.clone()));
    source.sixteen = true;
    let dir = tempfile::tempdir().unwrap();
    for format in [Format::Png, Format::Tiff] {
        let path = dir.path().join(format!("grey.{}", format.extension()));
        let choice = choice(format, Quality::High);
        let lost = write(&source, choice, &Encoders::default(), &path, &running()).unwrap();
        assert_eq!(lost, [], "{format:?}");
        let file = std::fs::read(&path).unwrap();
        if format == Format::Png {
            // Depth and colour type of the header.
            assert_eq!(file[24..26], [16, 0]);
        }
        if let Some(mut bench) = Bench::new() {
            let got = bench.read(&path);
            assert!(
                got.pixels.samples() == &Samples::Sixteen(samples.clone()),
                "{format:?}"
            );
        }
    }
}

#[test]
fn a_tga_that_looks_like_something_else_is_still_read() {
    let Some(mut bench) = Bench::new() else {
        return;
    };
    // FFmpeg takes the bytes of this slow gradient for sound, when left to guess.
    let source = eight(96, 64, 3, |x, y| {
        [
            (60 + x * 120 / 96) as u8,
            (50 + y * 120 / 64) as u8,
            140,
            255,
        ]
    });
    let path = bench.dir.path().join("n%d.tga");
    let choice = choice(Format::Tga, Quality::High);
    write(&source, choice, &Encoders::default(), &path, &running()).unwrap();
    assert_eq!(difference(&source, &bench.read(&path)).0, 0);
}

#[test]
fn a_grey_profile_on_a_picture_that_is_not_grey_is_left_out_and_said() {
    let Some(mut bench) = Bench::new() else {
        return;
    };
    let mut info = png::Info::with_size(16, 16);
    info.color_type = png::ColorType::Rgb;
    info.bit_depth = png::BitDepth::Eight;
    info.icc_profile = Some(grey_icc(Some(1.8)).into());
    let mut bytes = Vec::new();
    let mut writer = png::Encoder::with_info(&mut bytes, info)
        .unwrap()
        .write_header()
        .unwrap();
    writer
        .write_image_data(&[200, 100, 50].repeat(256))
        .unwrap();
    writer.finish().unwrap();
    let path = bench.dir.path().join("a.png");
    std::fs::write(&path, bytes).unwrap();
    let got = bench.read(&path);
    assert_eq!(got.profile, Profile::None);
    // The curve of the profile is not applied to colours.
    assert_eq!(at(&got, 8, 8), [200, 100, 50, 255]);
    assert_eq!(bench.write(&got, Format::Png).1, [Loss::Metadata]);
}

#[test]
fn a_png_is_written_in_large_chunks() {
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("a.png");
    // Noise, which does not get smaller.
    let mut seed = 1u32;
    let samples = (0..600 * 600 * 3)
        .map(|_| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) as u8
        })
        .collect();
    let picture = picture_of(600, 600, 3, Samples::Eight(samples));
    let choice = choice(Format::Png, Quality::High);
    write(&picture, choice, &Encoders::default(), &to, &running()).unwrap();
    let bytes = std::fs::read(&to).unwrap();
    let mut chunks = 0;
    let mut at = 8;
    while at + 8 <= bytes.len() {
        let length = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        chunks += usize::from(&bytes[at + 4..at + 8] == b"IDAT");
        at += 12 + length;
    }
    // Far fewer than the 270 of the 4 KiB of the crate.
    assert!(chunks < 30, "{chunks} chunks");
}

#[test]
fn the_hidden_colours_are_filled_where_they_are_and_not_once_cancelled() {
    let picture = over_hidden([255, 0, 0]);
    let mut raster = Raster::of(&picture, Want::default(), &running()).unwrap();
    assert_eq!(
        raster.fill_hidden(&AtomicBool::new(true)),
        Err(Failure::Cancelled)
    );
    let mut raster = Raster {
        width: 2,
        height: 1,
        channels: 4,
        data: Cow::Owned(Samples::Eight(vec![1, 2, 3, 255, 9, 9, 9, 0])),
    };
    let held = raster.bytes().as_ptr();
    raster.fill_hidden(&running()).unwrap();
    assert_eq!(raster.bytes(), [1, 2, 3, 255, 1, 2, 3, 0]);
    assert_eq!(raster.bytes().as_ptr(), held);
}

/// Such a thread would keep a core and memory that nobody counts.
#[test]
fn an_av1_encoder_is_not_started_once_cancelled() {
    let cancel = AtomicBool::new(true);
    let (ran, runs) = mpsc::channel();
    let got = avif::abandonable(&cancel, move || ran.send(()));
    assert!(matches!(got, Err(Failure::Cancelled)));
    // The work is dropped unrun, and its sender with it.
    assert_eq!(
        runs.recv_timeout(Duration::from_secs(5)),
        Err(RecvTimeoutError::Disconnected)
    );
}

/// The search by green finds what a look at every entry finds, the first of equals.
/// A picture as detailed as leaves or grass, alike at every size.
fn leaves(width: u32, height: u32) -> Picture {
    let hash = |x: u32, y: u32| {
        let mut h = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77);
        h = (h ^ (h >> 15)).wrapping_mul(0xC2B2_AE3D);
        i64::from((h ^ (h >> 13)) & 0xFF) - 128
    };
    // Noise in cells of `cell` pixels, blended between their corners.
    let noise = |x: u32, y: u32, cell: u32| {
        let (cx, cy) = (x / cell, y / cell);
        let (fx, fy) = (i64::from(x % cell), i64::from(y % cell));
        let n = i64::from(cell);
        let row = |cy| hash(cx, cy) * (n - fx) + hash(cx + 1, cy) * fx;
        (row(cy) * (n - fy) + row(cy + 1) * fy) / (n * n)
    };
    eight(width, height, 3, |x, y| {
        let v = noise(x, y, 2) / 2 + noise(x, y, 7) / 2;
        let of = |base: i64| (base + v).clamp(0, 255) as u8;
        [of(110), of(140), of(90), 255]
    })
}

#[test]
#[ignore = "timing: run in release"]
fn a_large_detailed_webp_takes_no_longer_for_each_pixel_than_a_small_one() {
    let Some(mut bench) = Bench::new() else {
        return;
    };
    let mut seconds = |width, height| {
        let picture = leaves(width, height);
        let started = Instant::now();
        let (path, _) = bench.write(&picture, Format::WebP);
        let each = started.elapsed().as_secs_f64() / f64::from(width * height);
        let bytes = std::fs::metadata(&path).unwrap().len();
        let (worst, mean) = difference(&picture, &bench.read(&path));
        println!(
            "{width} x {height}: {:.0} ns a pixel, {bytes} bytes, off by {worst} at most, {mean:.2} on average",
            each * 1e9
        );
        assert!(mean < 6.0, "{mean}");
        each
    };
    let small = seconds(4000, 3000);
    for (width, height) in [(5700, 3800), (6000, 4000), (8000, 6000)] {
        let large = seconds(width, height);
        assert!(
            large < small * 1.6,
            "{width} x {height}: {large} for {small}"
        );
    }
}

#[test]
fn the_nearest_palette_colour_is_that_of_a_look_at_all() {
    let mut state = 1u32;
    let mut random = move |under: u32| {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (state >> 16) % under
    };
    for round in 0..200 {
        let entries = 1 + random(256) as usize;
        // Few values in some rounds, so that distances and whole entries are equal.
        let step = [1, 16, 64, 128][round % 4];
        let palette: Vec<u8> = (0..entries * 3)
            .map(|_| (random(256) / step * step) as u8)
            .collect();
        let nearest = super::gif::Nearest::new(&palette);
        for _ in 0..500 {
            let colour = [0; 3].map(|_: i32| (random(256) / step * step) as i32);
            let all = palette.as_chunks::<3>().0.iter().enumerate();
            let (wanted, _) = all
                .min_by_key(|(_, p)| {
                    let [r, g, b] = [0, 1, 2].map(|c| colour[c] - i32::from(p[c]));
                    3 * r * r + 6 * g * g + b * b
                })
                .unwrap();
            assert_eq!(
                usize::from(nearest.of(colour)),
                wanted,
                "{palette:?} {colour:?}"
            );
        }
    }
}
