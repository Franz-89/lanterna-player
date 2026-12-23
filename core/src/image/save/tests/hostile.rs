//! Files nobody vouches for: cut short, lying about their size, with profiles and EXIF that are
//! not what they say.

use super::common::*;
use super::save::{copy, jpeg, run};
use crate::error::CoreError;
use crate::image::edit::Adjustments;
use crate::image::save::profile::display_p3_icc;
use crate::image::save::{Dropped, EditError, Mode};

fn only_the_source_is_left(dir: &std::path::Path, source: &str) {
    assert_eq!(names(dir), [source]);
}

/// The bytes of a good JPEG; its file is removed.
fn whole(dir: &std::path::Path) -> Vec<u8> {
    let path = jpeg(dir, "w.jpg", &gradient(16, 16), None, None);
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    bytes
}

fn is_failure(result: Result<crate::image::save::Saved, EditError>) -> bool {
    matches!(result, Err(EditError::Failed(_)))
}

#[test]
fn a_jpeg_cut_short_never_panics_and_leaves_nothing_when_it_fails() {
    let dir = folder();
    let whole = std::fs::read(jpeg(dir.path(), "w.jpg", &gradient(64, 64), None, None)).unwrap();
    std::fs::remove_file(dir.path().join("w.jpg")).unwrap();
    for len in [0, 1, 2, 3, 20, 100, whole.len() / 2, whole.len() - 1] {
        let path = file(dir.path(), "c.jpg", &whole[..len]);
        let result = run(&path, &Adjustments::default(), Mode::Copy, &running());
        if let Ok(saved) = result {
            std::fs::remove_file(saved.path).unwrap();
        }
        only_the_source_is_left(dir.path(), "c.jpg");
    }
}

#[test]
fn a_size_that_lies_is_refused_before_anything_is_allocated() {
    let dir = folder();
    let mut bytes = whole(dir.path());
    // The frame header: 0xFFC0, length, precision, height, width.
    let sof = bytes.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap();
    bytes[sof + 5..sof + 9].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
    let path = file(dir.path(), "lie.jpg", &bytes);
    assert!(is_failure(run(
        &path,
        &Adjustments::default(),
        Mode::Copy,
        &running()
    )));
    only_the_source_is_left(dir.path(), "lie.jpg");
}

#[test]
fn a_cmyk_jpeg_is_an_error_not_wrong_colours() {
    let dir = folder();
    let mut bytes = whole(dir.path());
    let sof = bytes.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap();
    bytes[sof + 9] = 4;
    let path = file(dir.path(), "cmyk.jpg", &bytes);
    let result = run(&path, &Adjustments::default(), Mode::Copy, &running());
    assert!(
        matches!(&result, Err(EditError::Failed(CoreError::Unsupported(m))) if m.contains("CMYK")),
        "{result:?}"
    );
    only_the_source_is_left(dir.path(), "cmyk.jpg");
}

#[test]
fn profiles_that_cannot_be_followed_are_errors_and_not_guesses() {
    let dir = folder();
    let good = display_p3_icc();
    let table_based = {
        let mut p = good.clone();
        // The signature of the first tag becomes a lookup table's.
        p[132..136].copy_from_slice(b"A2B0");
        p.truncate(200);
        p
    };
    let gray = {
        let mut p = good.clone();
        p[16..20].copy_from_slice(b"GRAY");
        p
    };
    let profiles: Vec<(&str, Vec<u8>)> = vec![
        ("cut", good[..good.len() / 2].to_vec()),
        ("empty-ish", vec![0; 10]),
        ("noise", (0..500u32).map(|i| (i * 31 + 7) as u8).collect()),
        ("table", table_based),
        ("gray", gray),
    ];
    for (name, profile) in profiles {
        let path = jpeg(
            dir.path(),
            &format!("{name}.jpg"),
            &gradient(16, 16),
            None,
            Some(&profile),
        );
        let result = run(&path, &Adjustments::default(), Mode::Copy, &running());
        assert!(
            matches!(&result, Err(EditError::Failed(CoreError::Unsupported(_)))),
            "{name}: {result:?}"
        );
        std::fs::remove_file(&path).unwrap();
        assert!(
            names(dir.path()).is_empty(),
            "{name}: {:?}",
            names(dir.path())
        );
    }
}

#[test]
fn a_profile_missing_a_chunk_is_an_error() {
    let dir = folder();
    let icc = vec![7u8; 100_000];
    let mut bytes = std::fs::read(jpeg(
        dir.path(),
        "w.jpg",
        &gradient(16, 16),
        None,
        Some(&icc),
    ))
    .unwrap();
    // Take the first of the two chunks out: find the first ICC_PROFILE segment and cut it.
    let at = bytes
        .windows(12)
        .position(|w| w == b"ICC_PROFILE\0")
        .unwrap()
        - 4;
    let len = usize::from(u16::from_be_bytes([bytes[at + 2], bytes[at + 3]])) + 2;
    bytes.drain(at..at + len);
    let path = file(dir.path(), "missing.jpg", &bytes);
    assert!(is_failure(run(
        &path,
        &Adjustments::default(),
        Mode::Copy,
        &running()
    )));
}

#[test]
fn a_gray_jpeg_is_saved_as_rgb() {
    use image::codecs::jpeg::JpegEncoder;
    let dir = folder();
    let mut bytes = Vec::new();
    let gray: Vec<u8> = (0..32 * 32).map(|i| (i % 251) as u8).collect();
    JpegEncoder::new_with_quality(&mut bytes, 95)
        .encode(&gray, 32, 32, image::ExtendedColorType::L8)
        .unwrap();
    let path = file(dir.path(), "g.jpg", &bytes);
    let saved = copy(&path, &Adjustments::default());
    let out = image::open(&saved.path).unwrap();
    assert_eq!(out.color(), image::ColorType::Rgb8);
    let rgb = out.into_rgb8();
    assert!(
        rgb.pixels()
            .all(|p| p[0].abs_diff(p[1]) <= 2 && p[1].abs_diff(p[2]) <= 2)
    );
}

#[test]
fn hostile_exif_in_a_jpeg_never_blocks_the_save() {
    let dir = folder();
    let block = exif(Fixture::default());
    let mut reported = 0;
    for at in (0..block.len()).step_by(3) {
        for value in [0x00u8, 0xFF, 0x7F] {
            let mut mutated = block.clone();
            mutated[at] = value;
            let path = jpeg(dir.path(), "h.jpg", &gradient(16, 16), Some(&mutated), None);
            let saved = copy(&path, &Adjustments::default());
            assert!(
                saved.dropped.is_empty() || saved.dropped == [Dropped::ExifDamaged],
                "{:?}",
                saved.dropped
            );
            reported += usize::from(!saved.dropped.is_empty());
            std::fs::remove_file(&path).unwrap();
            std::fs::remove_file(&saved.path).unwrap();
        }
    }
    assert!(reported > 0, "some of the damage must be noticed");
    assert!(names(dir.path()).is_empty());
}

/// A PNG whose header says `width` x `height` at 16 bits with alpha and whose data is no data.
fn png_header_only(path: &std::path::Path, width: u32, height: u32) {
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Sixteen);
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_chunk(
            png::chunk::IDAT,
            &[0x78, 0x9c, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01],
        )
        .unwrap();
}

#[test]
fn a_png_that_would_take_more_than_the_limit_is_refused_before_its_rows_are_read() {
    let dir = folder();
    let path = dir.path().join("big.png");
    png_header_only(&path, 20_000, 15_000);
    let error = crate::image::save::png_in::read(&path).err().unwrap();
    assert!(error.to_string().contains("too large to edit"), "{error}");
}

#[test]
fn a_two_hundred_megapixel_picture_is_within_the_limit() {
    use crate::image::edit::picture_samples;
    assert!(picture_samples(16_000, 12_500, 3, 1).is_ok());
    assert!(picture_samples(16_000, 12_500, 4, 2).is_ok());
    assert!(picture_samples(20_000, 15_000, 4, 2).is_err());
}

#[test]
fn texts_beyond_the_budget_are_not_unpacked() {
    let dir = folder();
    let path = dir.path().join("texts.png");
    {
        let file = std::fs::File::create(&path).unwrap();
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), 2, 2);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        // Packed once: the same megabyte of zeros in every chunk.
        let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut packed, &vec![b'0'; (1 << 20) - 1]).unwrap();
        let packed = packed.finish().unwrap();
        for i in 0..2000 {
            let chunk = [format!("k{i}").as_bytes(), &[0, 0], &packed].concat();
            writer.write_chunk(png::chunk::zTXt, &chunk).unwrap();
        }
        writer.write_image_data(&[0; 12]).unwrap();
    }
    let began = std::time::Instant::now();
    let decoded = crate::image::save::png_in::read(&path).unwrap();
    assert!(decoded.text_lost);
    // Unpacking every one of them, two gigabytes, takes far longer.
    assert!(
        began.elapsed() < std::time::Duration::from_secs(5),
        "{:?}",
        began.elapsed()
    );
}

#[test]
fn the_generated_display_p3_profile_is_a_complete_version_4_profile() {
    let icc = crate::image::save::profile::display_p3_icc();
    assert_eq!(icc[8], 4);
    assert_eq!(&icc[36..40], b"acsp");
    // The size, the tag table inside the profile, the md5 id left as zeros, the rendering intent.
    assert_eq!(
        u32::from_be_bytes(icc[0..4].try_into().unwrap()) as usize,
        icc.len()
    );
    let tags = u32::from_be_bytes(icc[128..132].try_into().unwrap()) as usize;
    for i in 0..tags {
        let e = 132 + i * 12;
        let at = u32::from_be_bytes(icc[e + 4..e + 8].try_into().unwrap()) as usize;
        let len = u32::from_be_bytes(icc[e + 8..e + 12].try_into().unwrap()) as usize;
        assert!(at.is_multiple_of(4) && at + len <= icc.len());
    }
    // A v4 profile has the chromatic adaptation tag of the primaries it was made with, and a
    // media white point; and it still parses as the colour space it names.
    for tag in [b"wtpt", b"chad", b"desc", b"cprt", b"rXYZ", b"rTRC"] {
        assert!(
            icc[132..132 + tags * 12].chunks(12).any(|e| &e[..4] == tag),
            "{tag:?}"
        );
    }
    assert!(crate::image::edit::ColorSpace::from_icc(&icc).is_ok());
}
