use std::sync::Arc;

use super::*;
use crate::model3d::scene::{TextureRole, Wrap};

fn png(color: png::ColorType, width: u32, height: u32, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(color);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(data)
        .unwrap();
    out
}

fn embedded(bytes: Vec<u8>, mime: Option<&str>) -> TextureSource {
    TextureSource::Embedded {
        bytes: Arc::from(bytes),
        mime: mime.map(String::from),
    }
}

#[test]
fn png_rgba_and_rgb_decode_to_rgba() {
    let rgba = [255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 0, 1, 2, 3, 4];
    let decoded = decode_texture(&embedded(png(png::ColorType::Rgba, 2, 2, &rgba), None)).unwrap();
    assert_eq!((decoded.width, decoded.height), (2, 2));
    assert_eq!(decoded.rgba, rgba);

    let rgb = [10, 20, 30, 40, 50, 60];
    let decoded = decode_texture(&embedded(png(png::ColorType::Rgb, 2, 1, &rgb), None)).unwrap();
    assert_eq!(decoded.rgba, [10, 20, 30, 255, 40, 50, 60, 255]);

    let gray = [7, 9];
    let decoded = decode_texture(&embedded(
        png(png::ColorType::GrayscaleAlpha, 1, 1, &gray),
        None,
    ))
    .unwrap();
    assert_eq!(decoded.rgba, [7, 7, 7, 9]);
}

#[test]
fn the_format_comes_from_the_bytes_not_from_the_mime_type() {
    let bytes = png(png::ColorType::Rgb, 1, 1, &[1, 2, 3]);
    let decoded = decode_texture(&embedded(bytes, Some("image/jpeg"))).unwrap();
    assert_eq!(decoded.rgba, [1, 2, 3, 255]);
}

#[test]
fn jpeg_decodes() {
    let mut bytes = Vec::new();
    let pixels = ::image::RgbImage::from_pixel(8, 8, ::image::Rgb([200, 40, 40]));
    ::image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 95)
        .encode_image(&pixels)
        .unwrap();
    let decoded = decode_texture(&embedded(bytes, None)).unwrap();
    assert_eq!((decoded.width, decoded.height), (8, 8));
    assert_eq!(decoded.rgba.len(), 8 * 8 * 4);
    let p = &decoded.rgba[..4];
    assert!(p[0] > 180 && p[1] < 70 && p[2] < 70 && p[3] == 255, "{p:?}");
}

#[test]
fn files_and_unknown_formats() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tex.dat");
    std::fs::write(&path, png(png::ColorType::Rgb, 1, 1, &[5, 6, 7])).unwrap();
    assert_eq!(
        decode_texture(&TextureSource::File(path)).unwrap().rgba,
        [5, 6, 7, 255]
    );
    assert!(matches!(
        decode_texture(&TextureSource::File(dir.path().join("missing.png"))),
        Err(ModelError::Io(_))
    ));
    assert!(matches!(
        decode_texture(&embedded(b"RIFF\0\0\0\0WEBPVP8 ".to_vec(), None)),
        Err(ModelError::Malformed(_))
    ));
    assert!(matches!(
        decode_texture(&embedded(b"BM garbage".to_vec(), None)),
        Err(ModelError::Unsupported(_))
    ));
    let truncated = png(png::ColorType::Rgb, 4, 4, &[0; 48]);
    assert!(matches!(
        decode_texture(&embedded(truncated[..40].to_vec(), None)),
        Err(ModelError::Malformed(_))
    ));
}

#[test]
fn decode_all_keeps_the_order() {
    let textures: Vec<Texture> = (0..5u8)
        .map(|i| Texture {
            source: embedded(png(png::ColorType::Rgb, 1, 1, &[i, i, i]), None),
            wrap_s: Wrap::Repeat,
            wrap_t: Wrap::Clamp,
            role: TextureRole::Color,
        })
        .collect();
    let decoded = decode_all(&textures);
    for (i, d) in decoded.iter().enumerate() {
        assert_eq!(d.as_ref().unwrap().rgba[0], i as u8);
    }
}

#[test]
fn jpeg_pixels_are_spread_in_place_exactly_like_the_image_crate_does() {
    let encode = |image: &::image::DynamicImage| {
        let mut bytes = Vec::new();
        image
            .write_with_encoder(::image::codecs::jpeg::JpegEncoder::new_with_quality(
                &mut bytes, 90,
            ))
            .unwrap();
        bytes
    };
    let rgb = ::image::RgbImage::from_fn(37, 21, |x, y| {
        ::image::Rgb([(x * 7) as u8, (y * 11) as u8, (x * y) as u8])
    });
    let grey = ::image::GrayImage::from_fn(19, 13, |x, y| ::image::Luma([(x * 13 + y) as u8]));
    for image in [
        ::image::DynamicImage::ImageRgb8(rgb),
        ::image::DynamicImage::ImageLuma8(grey),
    ] {
        let bytes = encode(&image);
        let want = ::image::load_from_memory_with_format(&bytes, ::image::ImageFormat::Jpeg)
            .unwrap()
            .into_rgba8();
        let got = decode_texture(&embedded(bytes, None)).unwrap();
        assert_eq!((got.width, got.height), (want.width(), want.height()));
        assert_eq!(got.rgba, want.into_raw());
    }
}

#[test]
fn images_above_8192_by_8192_pixels_are_refused_before_decoding() {
    // 8193 x 8192 one-bit pixels: a few KiB of PNG that promise 67 million pixels.
    let (width, height) = (8193u32, 8192u32);
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::One);
    encoder.set_compression(png::Compression::Fast);
    let row = vec![0u8; width.div_ceil(8) as usize];
    let mut writer = encoder.write_header().unwrap();
    let mut stream = writer.stream_writer().unwrap();
    for _ in 0..height {
        std::io::Write::write_all(&mut stream, &row).unwrap();
    }
    stream.finish().unwrap();
    drop(writer);
    match decode_texture(&embedded(out, None)) {
        Err(ModelError::Malformed(m)) => assert!(m.contains("8192"), "{m}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_texture_file_that_is_not_a_regular_file_is_an_io_error() {
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(
        decode_texture(&TextureSource::File(dir.path().to_path_buf())),
        Err(ModelError::Io(_))
    ));
}

#[test]
fn grayscale_png_and_a_bigger_image_spread_in_place() {
    let decoded = decode_texture(&embedded(
        png(png::ColorType::Grayscale, 3, 2, &[0, 1, 2, 3, 4, 5]),
        None,
    ))
    .unwrap();
    assert_eq!(decoded.rgba.len(), 24);
    assert_eq!(&decoded.rgba[20..], [5, 5, 5, 255]);
    assert_eq!(&decoded.rgba[4..8], [1, 1, 1, 255]);
    let data: Vec<u8> = (0..64 * 64 * 3).map(|i| (i % 251) as u8).collect();
    let decoded = decode_texture(&embedded(png(png::ColorType::Rgb, 64, 64, &data), None)).unwrap();
    for (i, px) in decoded.rgba.chunks(4).enumerate() {
        assert_eq!(px[..3], data[i * 3..i * 3 + 3]);
        assert_eq!(px[3], 255);
    }
}

#[test]
fn decode_all_refuses_textures_past_the_total_budget_and_waits_for_room() {
    let budget = Budget::default();
    let kept = AtomicUsize::new(TOTAL_BYTES - 8);
    let one = embedded(png(png::ColorType::Rgb, 2, 2, &[0; 12]), None);
    // 16 bytes of pixels do not fit in the 8 that are left.
    assert!(decode_then(&one, &budget, &kept, &|t| t).is_err());
    assert_eq!(
        kept.load(Relaxed),
        TOTAL_BYTES - 8,
        "a refusal gives its share back"
    );
    // Many small ones at once all finish.
    let textures: Vec<Texture> = (0..64)
        .map(|_| Texture {
            source: embedded(png(png::ColorType::Rgb, 4, 4, &[9; 48]), None),
            wrap_s: Wrap::Repeat,
            wrap_t: Wrap::Repeat,
            role: TextureRole::Color,
        })
        .collect();
    assert!(decode_all(&textures).iter().all(Result::is_ok));
}

/// A choice of a WebP header that promises pixels it does not have, then a real PNG.
fn choice_with_a_broken_first() -> TextureSource {
    let mut broken = b"RIFF\x20\0\0\0WEBPVP8 ".to_vec();
    broken.extend_from_slice(&[0; 40]);
    let good = png(png::ColorType::Rgb, 2, 1, &[10, 20, 30, 40, 50, 60]);
    TextureSource::Choice(Arc::from(vec![
        embedded(broken, Some("image/webp")),
        embedded(b"\xABKTX 20\xBB\r\n\x1A\ngarbage".to_vec(), None),
        embedded(good, Some("image/png")),
    ]))
}

#[test]
fn a_choice_uses_the_first_image_that_decodes() {
    let source = choice_with_a_broken_first();
    let expected = [10, 20, 30, 255, 40, 50, 60, 255];
    assert_eq!(decode_texture(&source).unwrap().rgba, expected);
    let texture = Texture {
        source: source.clone(),
        wrap_s: Wrap::Repeat,
        wrap_t: Wrap::Repeat,
        role: TextureRole::Color,
    };
    assert_eq!(decode_scene_texture(&texture).unwrap().rgba, expected);
    assert_eq!(decode_all(&[texture]).remove(0).unwrap().rgba, expected);
    let sources = [&source];
    let reduced = decode_reduced(&sources, |t| t.rgba.len());
    assert_eq!(reduced.into_iter().next().unwrap().unwrap(), 8);
}

#[test]
fn a_choice_where_none_decodes_reports_the_first_error() {
    let source = TextureSource::Choice(Arc::from(vec![
        embedded(b"RIFF\x20\0\0\0WEBPVP8 ".to_vec(), None),
        embedded(b"not an image".to_vec(), None),
    ]));
    assert!(matches!(
        decode_texture(&source),
        Err(ModelError::Malformed(_))
    ));
    let sources = [&source];
    assert!(decode_reduced(&sources, |t| t).remove(0).is_err());
}

#[test]
fn a_panic_in_a_decoder_that_is_not_ours_is_an_error_of_that_texture() {
    let result = guarded(|| panic!("a decoder bug"));
    assert!(matches!(result, Err(ModelError::Malformed(m)) if m.contains("decoder failed")));
    let fine = guarded(|| {
        Ok(DecodedTexture {
            width: 1,
            height: 1,
            rgba: vec![0; 4],
        })
    });
    assert!(fine.is_ok());
}
