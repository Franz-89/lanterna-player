use std::sync::Arc;

use super::*;
use crate::model3d::scene::Wrap;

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
        Err(ModelError::Unsupported(m)) if m.contains("WebP")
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
        })
        .collect();
    let decoded = decode_all(&textures);
    for (i, d) in decoded.iter().enumerate() {
        assert_eq!(d.as_ref().unwrap().rgba[0], i as u8);
    }
}
