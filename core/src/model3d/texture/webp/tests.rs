use std::sync::Arc;

use super::super::{decode_texture, header_pixels};
use crate::model3d::error::ModelError;
use crate::model3d::scene::TextureSource;

const LOSSY: &[u8] = include_bytes!("../../../../tests/fixtures/model3d/lossy.webp");
const LOSSY_ALPHA: &[u8] = include_bytes!("../../../../tests/fixtures/model3d/lossy-alpha.webp");
const LOSSLESS_ALPHA: &[u8] =
    include_bytes!("../../../../tests/fixtures/model3d/lossless-alpha.webp");
const ANIMATED: &[u8] = include_bytes!("../../../../tests/fixtures/model3d/animated.webp");

fn decode(bytes: &[u8]) -> Result<super::DecodedTexture, ModelError> {
    decode_texture(&TextureSource::Embedded {
        bytes: Arc::from(bytes),
        mime: None,
    })
}

fn pixel(t: &super::DecodedTexture, x: usize, y: usize) -> [u8; 4] {
    let at = (y * t.width as usize + x) * 4;
    t.rgba[at..at + 4].try_into().unwrap()
}

fn near(a: [u8; 4], b: [u8; 4], tolerance: i32) -> bool {
    a.iter()
        .zip(b)
        .all(|(&a, b)| (i32::from(a) - i32::from(b)).abs() <= tolerance)
}

#[test]
fn lossy_without_alpha_is_opaque_rgba() {
    let t = decode(LOSSY).unwrap();
    assert_eq!((t.width, t.height), (16, 16));
    assert!(
        near(pixel(&t, 2, 5), [220, 30, 30, 255], 14),
        "{:?}",
        pixel(&t, 2, 5)
    );
    assert!(
        near(pixel(&t, 13, 5), [30, 30, 220, 255], 14),
        "{:?}",
        pixel(&t, 13, 5)
    );
}

#[test]
fn lossless_keeps_every_value() {
    let t = decode(LOSSLESS_ALPHA).unwrap();
    assert_eq!(pixel(&t, 0, 0), [220, 30, 30, 255]);
    assert_eq!(pixel(&t, 15, 15), [30, 30, 220, 255]);
}

#[test]
fn lossy_with_alpha_keeps_the_alpha_plane() {
    let t = decode(LOSSY_ALPHA).unwrap();
    assert_eq!(pixel(&t, 2, 5)[3], 255);
    assert_eq!(pixel(&t, 13, 5)[3], 100);
}

#[test]
fn a_file_is_read_by_its_bytes_whatever_its_name() {
    // The OBJ and MTL texture names carry no promise either.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("diffuse.png");
    std::fs::write(&path, LOSSLESS_ALPHA).unwrap();
    let t = decode_texture(&TextureSource::File(path)).unwrap();
    assert_eq!(pixel(&t, 0, 0), [220, 30, 30, 255]);
}

#[test]
fn an_animated_file_gives_its_first_frame() {
    let t = decode(ANIMATED).unwrap();
    assert_eq!((t.width, t.height), (16, 16));
    assert_eq!(pixel(&t, 4, 4), [220, 30, 30, 255]);
}

#[test]
fn the_header_gives_the_pixel_count_before_decoding() {
    assert_eq!(header_pixels(LOSSY), Some(256));
    assert_eq!(header_pixels(&LOSSY[..10]), None);
}

/// A lossless file whose header promises `width` x `height` pixels.
fn promising(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = LOSSLESS_ALPHA.to_vec();
    let chunk = bytes.windows(4).position(|w| w == b"VP8L").unwrap();
    let bits = (width - 1) | (height - 1) << 14 | 1 << 28;
    bytes[chunk + 9..chunk + 13].copy_from_slice(&bits.to_le_bytes());
    bytes
}

#[test]
fn a_header_that_promises_too_many_pixels_is_refused_before_any_allocation() {
    // 16384 x 16384 is 1 GiB of RGBA from a few bytes; the data is not even there.
    assert!(matches!(
        decode(&promising(16384, 16384)),
        Err(ModelError::Malformed(m)) if m.contains("more than 8192")
    ));
}

#[test]
fn damaged_files_are_errors_and_never_panic() {
    for valid in [LOSSY, LOSSY_ALPHA, LOSSLESS_ALPHA, ANIMATED] {
        for cut in 0..valid.len() {
            let _ = decode(&valid[..cut]);
        }
        let mut state = 0x9E37_79B9_7F4A_7C15u64 ^ valid.len() as u64;
        for _ in 0..3000 {
            let mut bytes = valid.to_vec();
            for _ in 0..1 + state % 4 {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                let at = (state % bytes.len() as u64) as usize;
                bytes[at] = (state >> 32) as u8;
            }
            let _ = decode(&bytes);
        }
    }
}
