//! What becomes of the colours a file describes: followed, carried as they are, or told as lost.

use avif_serialize::constants::{ColorPrimaries, TransferCharacteristics};

use super::icc::{ADOBE, gamma_curve, matrix_profile, profile, srgb_parametric, table_curve, xyz};
use super::*;
use crate::convert::{Choice, Format, Loss, Quality};
use crate::image::export::{Encoders, write};

/// A PNG of 8 x 6 with these code points.
fn png_with_code_points(code: [u8; 4]) -> Vec<u8> {
    let plain = png(8, 6, png::ColorType::Rgb, png::BitDepth::Eight);
    with_png_chunk(&plain, b"cICP", &code)
}

/// A grey AVIF, 64 x 64, whose light goes from dark to bright, with these code points.
fn avif_with(primaries: ColorPrimaries, transfer: TransferCharacteristics) -> Vec<u8> {
    let full = rav1e::prelude::PixelRange::Full;
    let mut out = Vec::new();
    avif_serialize::Aviffy::new()
        .set_color_primaries(primaries)
        .set_transfer_characteristics(transfer)
        .set_full_color_range(true)
        .write(
            &mut out,
            &gray_av1(64, full, |x| x as u8 * 4),
            None,
            64,
            64,
            8,
        )
        .unwrap();
    out
}

#[test]
fn a_healthy_picture_in_hdr_cannot_be_converted() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(Some(lib), &dir.path().join("cache"));
    let pq = [0, 9, 0, 16, 0, 9, 0x80];
    let colr = [b"nclx".as_slice(), &pq].concat();
    let heic = heif_files::coloured_heif(Codec::Hevc, true, upright(), Some(&colr));
    for (name, bytes) in [
        ("pq.png", png_with_code_points([9, 16, 0, 1])),
        ("hlg.png", png_with_code_points([9, 18, 0, 1])),
        (
            "pq.avif",
            avif_with(ColorPrimaries::Bt2020, TransferCharacteristics::Smpte2084),
        ),
        (
            "hlg.avif",
            avif_with(ColorPrimaries::Bt2020, TransferCharacteristics::Hlg),
        ),
        ("pq.heic", heic),
    ] {
        let path = put(dir.path(), name, &bytes);
        let got = reader.read(&path, &running()).map(|p| p.format);
        assert!(
            matches!(got, Err(Failure::Refused(Refusal::Unsupported(_)))),
            "{name}: {got:?}"
        );
    }
    // What libmpv cannot decode is damaged, or so it seems.
    let broken = [&bmp(10, 6)[..30], &[0; 30]].concat();
    let path = put(dir.path(), "broken.bmp", &broken);
    let got = reader.read(&path, &running()).map(|p| p.format);
    assert!(
        matches!(got, Err(Failure::Refused(Refusal::Unreadable(_)))),
        "{got:?}"
    );
}

/// Healthy profiles the pixels cannot be converted from: of a scanner (tables), with the curve of
/// eciRGB, with that of BT.709, of a calibrated screen (a curve for each colour, and colours that
/// do not add up to the white of the connection space).
fn profiles_not_followed() -> Vec<(&'static str, Vec<u8>)> {
    let tables = profile(
        b"RGB ",
        &[(b"A2B0", [b"mft2".as_slice(), &[0; 60]].concat())],
    );
    let lightness = table_curve(|v| {
        if v <= 0.08 {
            v * 100.0 / 903.3
        } else {
            ((v + 0.16) / 1.16).powi(3)
        }
    });
    let video = table_curve(|v| {
        if v < 0.081 {
            v / 4.5
        } else {
            ((v + 0.099) / 1.099).powf(1.0 / 0.45)
        }
    });
    let screen = profile(
        b"RGB ",
        &[
            (b"rXYZ", xyz([0.45, 0.24, 0.02])),
            (b"gXYZ", xyz([0.33, 0.67, 0.12])),
            (b"bXYZ", xyz([0.17, 0.09, 0.95])),
            (b"rTRC", gamma_curve(2.1)),
            (b"gTRC", gamma_curve(2.2)),
            (b"bTRC", gamma_curve(2.4)),
        ],
    );
    vec![
        ("tables", tables),
        ("eciRGB", matrix_profile(ADOBE, &lightness)),
        ("BT.709", matrix_profile(ADOBE, &video)),
        ("screen", screen),
    ]
}

/// The pixels, the profile and the losses of `picture` written as `format` and read back.
fn written(
    reader: &mut PictureReader,
    picture: &Picture,
    format: Format,
    dir: &Path,
) -> (Picture, Vec<Loss>) {
    let to = dir.join(format!("out.{}", format.extension()));
    let choice = Choice {
        format,
        quality: Quality::High,
        size: Default::default(),
    };
    let lost = write(picture, choice, &Encoders::default(), &to, &running()).unwrap();
    (reader.read(&to, &running()).unwrap(), lost)
}

fn eights(picture: &Picture) -> &[u8] {
    match picture.pixels.samples() {
        Samples::Eight(v) => v,
        Samples::Sixteen(_) => panic!("16 bits"),
    }
}

#[test]
fn a_profile_that_cannot_be_followed_stays_where_the_format_holds_one() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(Some(lib), &dir.path().join("cache"));
    let (plain_png, plain_jpeg) = (
        png(16, 8, png::ColorType::Rgb, png::BitDepth::Eight),
        jpeg(16, 8),
    );
    for (name, icc) in profiles_not_followed() {
        let segment = [b"ICC_PROFILE\0\x01\x01".as_slice(), &icc].concat();
        for (from, plain, bytes) in [
            ("a.png", &plain_png, with_profile(&plain_png, &icc)),
            (
                "a.jpg",
                &plain_jpeg,
                with_segment(&plain_jpeg, 0xE2, &segment),
            ),
        ] {
            let plain = put(dir.path(), &format!("plain-{from}"), plain);
            let wanted = reader.read(&plain, &running()).unwrap();
            let path = put(dir.path(), from, &bytes);
            let read = reader.read(&path, &running()).unwrap();
            assert_eq!(eights(&read), eights(&wanted), "{name} {from}");
            for format in [Format::Png, Format::Tiff, Format::Jpg, Format::WebP] {
                let (got, lost) = written(&mut reader, &read, format, dir.path());
                assert_eq!(lost, [], "{name} {from} {format:?}");
                assert!(
                    got.profile == Profile::Icc(icc.clone()),
                    "{name} {format:?}"
                );
                if matches!(format, Format::Png | Format::Tiff) {
                    assert_eq!(eights(&got), eights(&wanted), "{name} {format:?}");
                }
            }
            for format in [
                Format::Bmp,
                Format::Tga,
                Format::Qoi,
                Format::Avif,
                Format::Gif,
            ] {
                let (got, lost) = written(&mut reader, &read, format, dir.path());
                assert_eq!(lost, [Loss::Metadata], "{name} {from} {format:?}");
                if matches!(format, Format::Bmp | Format::Tga | Format::Qoi) {
                    assert_eq!(eights(&got), eights(&wanted), "{name} {format:?}");
                }
            }
        }
    }
}

#[test]
fn a_damaged_profile_is_left_out_and_said() {
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(None, &dir.path().join("cache"));
    let plain = jpeg(16, 8);
    let whole = matrix_profile(ADOBE, &gamma_curve(2.2));
    let cut = &whole[..whole.len() - 20];
    let cmyk = profile(b"CMYK", &[(b"A2B0", vec![0; 64])]);
    let segment = |numbers: &[u8], icc: &[u8]| [b"ICC_PROFILE\0".as_slice(), numbers, icc].concat();
    for (name, segment) in [
        ("cut", segment(&[1, 1], cut)),
        ("of four colours", segment(&[1, 1], &cmyk)),
        ("without its second part", segment(&[1, 2], &whole)),
        ("no profile", segment(&[1, 1], &[7; 300])),
    ] {
        let path = put(dir.path(), "a.jpg", &with_segment(&plain, 0xE2, &segment));
        let read = reader.read(&path, &running()).unwrap();
        let (got, lost) = written(&mut reader, &read, Format::Png, dir.path());
        assert_eq!(lost, [Loss::Metadata], "{name}");
        assert!(got.profile == Profile::None, "{name}");
        assert_eq!(eights(&got), eights(&read), "{name}");
    }
}

/// The colour at the start of `picture` in sRGB, from the space its file says.
fn in_srgb(picture: &Picture) -> [f32; 3] {
    let light = [0, 1, 2].map(|c| {
        let value = channel_at(picture, 0, 0, c) as f32 / 255.0;
        picture.space.transfer().decode(value)
    });
    picture
        .space
        .to_srgb()
        .map(|row| (0..3).map(|c| row[c] * light[c]).sum())
}

// A gamma of 2.2 has no name that is not marked as old.
#[allow(deprecated)]
#[test]
fn code_points_that_are_not_hdr_are_followed() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(Some(lib), &dir.path().join("cache"));
    // A colour of BT.2020 that sRGB has too.
    let mut out = Vec::new();
    let mut writer = png::Encoder::new(&mut out, 8, 8);
    writer.set_color(png::ColorType::Rgb);
    let mut writer = writer.write_header().unwrap();
    writer.write_image_data(&[150, 120, 90].repeat(64)).unwrap();
    writer.finish().unwrap();
    for (code, wanted) in [
        // Linear BT.2020 through the matrix of BT.2087.
        ([9, 14, 0, 1], [0.382f32, 0.179, 0.093]),
        ([1, 4, 0, 1], [0.3112, 0.1905, 0.1011]),
        ([9, 13, 0, 1], [0.382, 0.179, 0.093]),
    ] {
        let path = put(dir.path(), "a.png", &with_png_chunk(&out, b"cICP", &code));
        let read = reader.read(&path, &running()).unwrap();
        for format in [
            Format::Png,
            Format::Tiff,
            Format::Jpg,
            Format::WebP,
            Format::Bmp,
            Format::Avif,
        ] {
            let (got, lost) = written(&mut reader, &read, format, dir.path());
            assert_eq!(lost, [], "{code:?} {format:?}");
            let colour = in_srgb(&got);
            assert!(
                (0..3).all(|c| (colour[c] - wanted[c]).abs() < 0.02),
                "{code:?} {format:?}: {colour:?}"
            );
            if format == Format::Png {
                assert!(got.profile == Profile::Cicp(code), "{code:?}");
                assert_eq!(eights(&got), eights(&read));
            }
        }
    }
    // Primaries of film are not followed: a PNG keeps them.
    let path = put(
        dir.path(),
        "a.png",
        &with_png_chunk(&out, b"cICP", &[8, 13, 0, 1]),
    );
    let read = reader.read(&path, &running()).unwrap();
    let (got, lost) = written(&mut reader, &read, Format::Png, dir.path());
    assert_eq!(lost, []);
    assert!(got.profile == Profile::Cicp([8, 13, 0, 1]));
    let (got, lost) = written(&mut reader, &read, Format::Jpg, dir.path());
    assert_eq!(lost, [Loss::Metadata]);
    assert!(got.profile == Profile::None);
    // From libmpv.
    for (primaries, transfer) in [
        (ColorPrimaries::Bt2020, TransferCharacteristics::Bt2020_10),
        (ColorPrimaries::Bt709, TransferCharacteristics::Bt470M),
    ] {
        let path = put(dir.path(), "a.avif", &avif_with(primaries, transfer));
        let read = reader.read(&path, &running()).unwrap();
        let (got, lost) = written(&mut reader, &read, Format::Png, dir.path());
        assert_eq!(lost, []);
        assert!(matches!(got.profile, Profile::Cicp(_)), "{:?}", got.profile);
    }
}

#[test]
fn colours_told_by_numbers_alone_are_said_to_be_lost() {
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(None, &dir.path().join("cache"));
    let plain = png(8, 6, png::ColorType::Rgb, png::BitDepth::Eight);
    let gamma = |v: u32| with_png_chunk(&plain, b"gAMA", &v.to_be_bytes());
    let srgb: Vec<u8> = [31270u32, 32900, 64000, 33000, 30000, 60000, 15000, 6000]
        .into_iter()
        .flat_map(u32::to_be_bytes)
        .collect();
    let mut wide = srgb.clone();
    wide[16..20].copy_from_slice(&21_000u32.to_be_bytes());
    for (name, bytes, told) in [
        ("of sRGB", gamma(45_455), false),
        ("linear", gamma(100_000), true),
        (
            "primaries of sRGB",
            with_png_chunk(&plain, b"cHRM", &srgb),
            false,
        ),
        (
            "wide primaries",
            with_png_chunk(&plain, b"cHRM", &wide),
            true,
        ),
        (
            "linear, but marked as sRGB",
            with_png_chunk(&gamma(100_000), b"sRGB", &[0]),
            false,
        ),
        (
            "linear, with a profile",
            with_profile(&gamma(100_000), &matrix_profile(ADOBE, &srgb_parametric())),
            false,
        ),
    ] {
        let path = put(dir.path(), "a.png", &bytes);
        let read = reader.read(&path, &running()).unwrap();
        let (_, lost) = written(&mut reader, &read, Format::Png, dir.path());
        let wanted: &[Loss] = if told { &[Loss::Metadata] } else { &[] };
        assert_eq!(lost, wanted, "{name}");
    }
}

/// More than is taken of a file (8 MB).
#[test]
fn a_profile_too_large_to_be_taken_is_said_to_be_lost() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(Some(lib), &dir.path().join("cache"));
    let large = profile(b"RGB ", &[(b"A2B0", vec![7; 9 << 20])]);
    let plain = put(
        dir.path(),
        "plain.png",
        &png(16, 8, png::ColorType::Rgb, png::BitDepth::Eight),
    );
    let mut picture = reader.read(&plain, &running()).unwrap();
    picture.profile = Profile::Icc(large.clone());
    picture.followed = false;
    let colr = [b"prof".as_slice(), &large].concat();
    let heic = heif_files::coloured_heif(Codec::Hevc, true, upright(), Some(&colr));
    let mut files = vec![("a.heic", put(dir.path(), "a.heic", &heic))];
    for (name, format) in [("a.tiff", Format::Tiff), ("a.webp", Format::WebP)] {
        let path = dir.path().join(name);
        let high = Choice {
            format,
            quality: Quality::High,
            size: Default::default(),
        };
        write(&picture, high, &Encoders::default(), &path, &running()).unwrap();
        files.push((name, path));
    }
    for (name, path) in files {
        let read = reader.read(&path, &running()).unwrap();
        assert!(read.profile == Profile::None, "{name}");
        let (_, lost) = written(&mut reader, &read, Format::Png, dir.path());
        assert_eq!(lost, [Loss::Metadata], "{name}");
    }
}
