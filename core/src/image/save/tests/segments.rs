//! The bytes of what the encoders write, read back by our own readers and by the `image` and `png`
//! crates.

use std::io::Cursor;

use super::common::*;
use crate::image::edit::{PixelBuf, Samples};
use crate::image::meta;
use crate::image::orientation::{find_tiff_orientation, jpeg_orientation};
use crate::image::save::exif::MAX_JPEG_EXIF;
use crate::image::save::jpeg_in::headers;
use crate::image::save::jpeg_out::{Metadata, QUALITY, encode_jpeg};
use crate::image::save::profile::{Profile, display_p3_icc};
use image::ImageDecoder;

fn profile_bytes(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i * 7 + i / 256) as u8).collect()
}

fn decoder(bytes: &[u8]) -> image::codecs::jpeg::JpegDecoder<Cursor<&[u8]>> {
    image::codecs::jpeg::JpegDecoder::new(Cursor::new(bytes)).unwrap()
}

#[test]
fn exif_and_a_profile_in_many_chunks_are_read_back_by_three_readers() {
    let picture = gradient(48, 32);
    let block = exif(Fixture::default());
    for len in [100, 65_519, 65_520, 200_000] {
        let icc = profile_bytes(len);
        let bytes = encode_jpeg(
            &picture,
            QUALITY,
            Metadata {
                exif: Some(&block),
                icc: Some(&icc),
                ..Metadata::default()
            },
        )
        .unwrap();
        let ours = headers(&bytes).unwrap();
        assert_eq!(
            ours.exif.as_deref(),
            Some(&block[..]),
            "exif, profile of {len}"
        );
        assert_eq!(ours.icc.as_deref(), Some(&icc[..]), "profile of {len}");
        assert_eq!((ours.width, ours.height, ours.components), (48, 32, 3));
        let mut theirs = decoder(&bytes);
        assert_eq!(theirs.icc_profile().unwrap().as_deref(), Some(&icc[..]));
        assert_eq!(theirs.exif_metadata().unwrap().as_deref(), Some(&block[..]));
        assert_eq!(jpeg_orientation(&mut Cursor::new(&bytes)), 6);
    }
}

#[test]
fn the_metadata_reader_of_the_viewer_reads_the_saved_file() {
    let dir = folder();
    let block = exif(Fixture::default());
    let bytes = encode_jpeg(
        &gradient(16, 16),
        QUALITY,
        Metadata {
            exif: Some(&block),
            icc: None,
            ..Metadata::default()
        },
    )
    .unwrap();
    let path = file(dir.path(), "a.jpg", &bytes);
    let read = meta::read(&path);
    assert_eq!(read.exif.make.as_deref(), Some("Acme"));
    assert!(read.exif.has_gps);
    assert_eq!(read.size, Some((16, 16)));
    assert_eq!(meta::read_exif_tiff(&path).as_deref(), Some(&block[..]));
}

#[test]
fn the_segments_come_after_the_jfif_segment_and_before_the_picture() {
    let block = exif(Fixture::default());
    let bytes = encode_jpeg(
        &gradient(8, 8),
        QUALITY,
        Metadata {
            exif: Some(&block),
            icc: Some(&profile_bytes(10)),
            ..Metadata::default()
        },
    )
    .unwrap();
    assert_eq!(&bytes[..4], &[0xFF, 0xD8, 0xFF, 0xE0]);
    assert_eq!(&bytes[6..11], b"JFIF\0");
    let after_jfif = 4 + usize::from(u16::from_be_bytes([bytes[4], bytes[5]]));
    assert_eq!(&bytes[after_jfif..after_jfif + 2], &[0xFF, 0xE1]);
}

#[test]
fn an_exif_block_that_fills_the_segment_fits_and_one_byte_more_is_refused() {
    let mut block = exif(Fixture::default());
    block.resize(MAX_JPEG_EXIF, 0);
    let ok = encode_jpeg(
        &gradient(8, 8),
        QUALITY,
        Metadata {
            exif: Some(&block),
            icc: None,
            ..Metadata::default()
        },
    )
    .unwrap();
    assert_eq!(headers(&ok).unwrap().exif.unwrap().len(), MAX_JPEG_EXIF);
    block.push(0);
    assert!(
        encode_jpeg(
            &gradient(8, 8),
            QUALITY,
            Metadata {
                exif: Some(&block),
                icc: None,
                ..Metadata::default()
            },
        )
        .is_err()
    );
}

#[test]
fn a_profile_of_more_than_255_chunks_is_refused() {
    let icc = profile_bytes(65_519 * 255 + 1);
    let result = encode_jpeg(
        &gradient(8, 8),
        QUALITY,
        Metadata {
            exif: None,
            icc: Some(&icc),
            ..Metadata::default()
        },
    );
    assert!(result.is_err());
}

#[test]
fn the_generated_display_p3_profile_is_display_p3() {
    use crate::image::edit::ColorSpace;
    let space = ColorSpace::from_icc(&display_p3_icc()).unwrap();
    let p3 = ColorSpace::display_p3();
    for r in 0..3 {
        for c in 0..3 {
            assert!((space.to_srgb()[r][c] - p3.to_srgb()[r][c]).abs() < 2e-3);
        }
    }
    assert_eq!(space.transfer(), p3.transfer());
}

#[test]
fn a_jpeg_has_no_alpha_so_the_picture_is_laid_over_white() {
    // Four blocks of 16 pixels: half transparent red, opaque blue, and two that are transparent.
    let quadrant = |x: u32, y: u32| match (x / 16, y / 16) {
        (0, 0) => [255, 0, 0, 128],
        (1, 0) => [0, 0, 255, 255],
        (0, 1) => [10, 20, 30, 0],
        _ => [0, 0, 0, 0],
    };
    let data = (0..32)
        .flat_map(|y| (0..32).flat_map(move |x| quadrant(x, y)))
        .collect();
    let picture = PixelBuf::new(32, 32, 4, Samples::Eight(data)).unwrap();
    let bytes = encode_jpeg(&picture, 100, Metadata::default()).unwrap();
    let rgb = image::load_from_memory(&bytes).unwrap().into_rgb8();
    let near = |x: u32, y: u32, want: [i32; 3]| {
        let p = rgb.get_pixel(x, y);
        assert!(
            (0..3).all(|c| (i32::from(p[c]) - want[c]).abs() <= 4),
            "{p:?} for {want:?}"
        );
    };
    near(8, 8, [255, 127, 127]);
    near(24, 8, [0, 0, 255]);
    near(8, 24, [255, 255, 255]);
    near(24, 24, [255, 255, 255]);
}

#[test]
fn sixteen_bit_pictures_become_eight_bit_jpegs() {
    let data: Vec<u16> = (0..16 * 16)
        .flat_map(|i| [i * 200, 65_535 - i * 200, 30_000])
        .collect();
    let picture = PixelBuf::new(16, 16, 3, Samples::Sixteen(data)).unwrap();
    let bytes = encode_jpeg(&picture, 100, Metadata::default()).unwrap();
    let rgb = image::load_from_memory(&bytes).unwrap().into_rgb8();
    let p = rgb.get_pixel(15, 15);
    assert!((i32::from(p[2]) - 117).abs() <= 4, "{p:?}");
}

fn read_png(path: &std::path::Path) -> png::Reader<std::io::BufReader<std::fs::File>> {
    png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()))
        .read_info()
        .unwrap()
}

#[test]
fn a_png_keeps_sixteen_bits_the_profile_and_the_exif() {
    let dir = folder();
    let data: Vec<u16> = (0..40 * 30 * 4)
        .map(|i| (i as u16).wrapping_mul(997))
        .collect();
    let picture = PixelBuf::new(40, 30, 4, Samples::Sixteen(data.clone())).unwrap();
    let block = exif(Fixture::default());
    let icc = display_p3_icc();
    let path = dir.path().join("a.png");
    encode_png(&picture, &Profile::Icc(icc.clone()), Some(&block), &path).unwrap();
    let mut reader = read_png(&path);
    {
        let info = reader.info();
        assert_eq!(info.bit_depth, png::BitDepth::Sixteen);
        assert_eq!(info.color_type, png::ColorType::Rgba);
        assert_eq!(info.icc_profile.as_deref(), Some(&icc[..]));
        assert_eq!(info.exif_metadata.as_deref(), Some(&block[..]));
        assert_eq!(
            find_tiff_orientation(info.exif_metadata.as_deref().unwrap()),
            Some(6)
        );
    }
    let mut bytes = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut bytes).unwrap();
    let back: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_be_bytes(*b))
        .collect();
    assert_eq!(back, data);
}

#[test]
fn a_png_of_display_p3_code_points_says_them_and_an_8_bit_one_is_rgb() {
    let dir = folder();
    let picture = gradient(10, 10);
    let path = dir.path().join("b.png");
    encode_png(&picture, &Profile::Cicp([12, 13, 0, 1]), None, &path).unwrap();
    let reader = read_png(&path);
    let info = reader.info();
    let cicp = info.coding_independent_code_points.unwrap();
    assert_eq!((cicp.color_primaries, cicp.transfer_function), (12, 13));
    assert_eq!(info.color_type, png::ColorType::Rgb);
    assert_eq!(info.bit_depth, png::BitDepth::Eight);
    assert!(info.icc_profile.is_none() && info.exif_metadata.is_none());
}
