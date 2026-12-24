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

mod combined {
    use super::*;
    use crate::model3d::scene::{Combine, Fill};

    fn combined(rgba: [Fill; 4]) -> TextureSource {
        TextureSource::Combined(Arc::new(Combine { rgba }))
    }

    #[test]
    fn channels_of_two_images_meet_in_one() {
        let rough = embedded(
            png(png::ColorType::Rgb, 2, 1, &[10, 11, 12, 20, 21, 22]),
            None,
        );
        let metal = embedded(png(png::ColorType::Grayscale, 2, 1, &[200, 100]), None);
        let source = combined([
            Fill::Value(255),
            Fill::channel(rough.clone(), 0),
            Fill::channel(metal.clone(), 0),
            Fill::Value(7),
        ]);
        let d = decode_texture(&source).unwrap();
        assert_eq!((d.width, d.height), (2, 1));
        assert_eq!(d.rgba, [255, 10, 200, 7, 255, 20, 100, 7]);
        // Through the budgeted path as well.
        let all = decode_all(&[Texture {
            source,
            wrap_s: Wrap::Repeat,
            wrap_t: Wrap::Repeat,
            role: TextureRole::Data,
        }]);
        assert_eq!(all[0].as_ref().unwrap(), &d);
    }

    #[test]
    fn scale_bias_and_constants() {
        let image = embedded(png(png::ColorType::Grayscale, 1, 1, &[100]), None);
        let source = combined([
            Fill::Channel {
                source: image.clone(),
                channel: 0,
                scale: -1.0,
                bias: 1.0,
            },
            Fill::Channel {
                source: image.clone(),
                channel: 0,
                scale: 2.0,
                bias: 0.0,
            },
            Fill::Value(0),
            Fill::Value(255),
        ]);
        let d = decode_texture(&source).unwrap();
        assert_eq!(d.rgba, [155, 200, 0, 255]);
    }

    #[test]
    fn the_smaller_image_is_scaled_to_the_bigger() {
        let big = embedded(png(png::ColorType::Grayscale, 4, 4, &[9; 16]), None);
        let small = embedded(
            png(png::ColorType::Grayscale, 2, 2, &[0, 100, 100, 200]),
            None,
        );
        let d = decode_texture(&combined([
            Fill::channel(big, 0),
            Fill::channel(small, 0),
            Fill::Value(0),
            Fill::Value(255),
        ]))
        .unwrap();
        assert_eq!((d.width, d.height), (4, 4));
        assert!(d.rgba.as_chunks::<4>().0.iter().all(|p| p[0] == 9));
        assert_eq!(d.rgba[1], 0);
        assert_eq!(d.rgba[(15 * 4) + 1], 200);
        assert!(d.rgba.as_chunks::<4>().0.iter().all(|p| p[1] <= 200));
    }

    #[test]
    fn a_broken_image_leaves_the_others_and_full_channels() {
        let good = embedded(png(png::ColorType::Grayscale, 1, 1, &[100]), None);
        let d = decode_texture(&combined([
            Fill::channel(embedded(b"nope".to_vec(), None), 0),
            Fill::channel(good, 0),
            Fill::Value(0),
            Fill::Value(9),
        ]))
        .unwrap();
        assert_eq!(d.rgba, [255, 100, 0, 9]);
    }

    #[test]
    fn constants_only_make_one_pixel_and_a_broken_part_is_an_error() {
        let d = decode_texture(&combined([
            Fill::Value(1),
            Fill::Value(2),
            Fill::Value(3),
            Fill::Value(4),
        ]))
        .unwrap();
        assert_eq!(d.rgba, [1, 2, 3, 4]);
        let broken = embedded(b"nope".to_vec(), None);
        let r = decode_texture(&combined([
            Fill::channel(broken, 0),
            Fill::Value(0),
            Fill::Value(0),
            Fill::Value(0),
        ]));
        assert!(r.is_err());
    }

    #[test]
    fn two_images_of_8k_are_never_whole_in_memory_together() {
        let side = 8192u32;
        let flat = |v: u8| {
            embedded(
                png(
                    png::ColorType::Grayscale,
                    side,
                    side,
                    &vec![v; (side * side) as usize],
                ),
                None,
            )
        };
        let source = combined([
            Fill::channel(flat(30), 0),
            Fill::channel(flat(60), 0),
            Fill::Value(0),
            Fill::Value(255),
        ]);
        let budget = Budget::default();
        let kept = AtomicUsize::new(0);
        let (w, first) = decode_then(&source, &budget, &kept, &|d| {
            (d.width, d.rgba[..4].to_vec())
        })
        .unwrap();
        assert_eq!((w, first), (side, vec![30, 60, 0, 255]));
        // One 8K image is 256 MiB: the peak is one of them, not the two and the result.
        assert!(
            budget.peak.load(Relaxed) <= 300 << 20,
            "{}",
            budget.peak.load(Relaxed)
        );
        assert_eq!(kept.load(Relaxed), (side * side * 4) as usize);
        // A kept total that has no room left refuses the texture.
        let full = AtomicUsize::new(TOTAL_BYTES);
        assert!(decode_then(&source, &Budget::default(), &full, &|d| d.width).is_err());
    }
}
