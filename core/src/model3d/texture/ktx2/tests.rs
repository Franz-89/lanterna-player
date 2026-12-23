use std::sync::Arc;

use super::*;
use crate::model3d::scene::TextureSource;
use crate::model3d::texture::decode_texture;

/// A UASTC LDR texture with zstd supercompression: a normal map, 1024 x 1024, flat but for a few
/// texels.
/// Flight Helmet, Khronos glTF-Sample-Assets, CC0-1.0.
const UASTC: &[u8] = include_bytes!("../../../../tests/fixtures/model3d/uastc-zstd-1024.ktx2");
/// An ETC1S (BasisLZ) texture, 128 x 128 greys. Car Concept (Dot_C), Khronos glTF-Sample-Assets,
/// CC-BY-4.0, (c) their authors.
const ETC1S: &[u8] = include_bytes!("../../../../tests/fixtures/model3d/etc1s-128.ktx2");

/// Wraps the whole `bytes` as an embedded texture, so `decode_texture` sees the magic bytes only.
fn decode_any(bytes: &[u8]) -> Result<DecodedTexture, ModelError> {
    decode_texture(&TextureSource::Embedded {
        bytes: Arc::from(bytes),
        mime: Some("image/ktx2".into()),
    })
}

/// A plain KTX2 of `width` x `height` with one level of `data`, `keys` as key/value data.
fn plain_file(vk_format: u32, width: u32, height: u32, data: &[u8], keys: &[u8]) -> Vec<u8> {
    let kvd_at = HEADER_LEN + LEVEL_INDEX_ENTRY;
    let level_at = (kvd_at + keys.len()).next_multiple_of(16);
    let mut out = MAGIC.to_vec();
    for v in [vk_format, 1, width, height, 0, 0, 1, 1, 0] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    // No DFD; key/value data; no global data.
    for v in [0u32, 0, kvd_at as u32, keys.len() as u32] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&[0; 16]);
    out.extend_from_slice(&(level_at as u64).to_le_bytes());
    out.extend_from_slice(&(data.len() as u64).to_le_bytes());
    out.extend_from_slice(&(data.len() as u64).to_le_bytes());
    out.extend_from_slice(keys);
    out.resize(level_at, 0);
    out.extend_from_slice(data);
    out
}

/// One key/value entry, padded as the format says.
fn key(name: &str, value: &str) -> Vec<u8> {
    let mut entry = format!("{name}\0{value}\0").into_bytes();
    let mut out = (entry.len() as u32).to_le_bytes().to_vec();
    out.append(&mut entry);
    out.resize(out.len().next_multiple_of(4), 0);
    out
}

/// 2 x 2 pixels: red, green / blue, white.
const PIXELS: [u8; 16] = [
    255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
];

#[test]
fn plain_rgba8_and_rgb8_decode_to_rgba() {
    for format in [VK_R8G8B8A8_UNORM, VK_R8G8B8A8_SRGB] {
        let t = decode_any(&plain_file(format, 2, 2, &PIXELS, &[])).unwrap();
        assert_eq!((t.width, t.height), (2, 2));
        assert_eq!(t.rgba, PIXELS);
    }
    let rgb = [10, 20, 30, 40, 50, 60];
    let t = decode_any(&plain_file(VK_R8G8B8_SRGB, 2, 1, &rgb, &[])).unwrap();
    assert_eq!(t.rgba, [10, 20, 30, 255, 40, 50, 60, 255]);
}

#[test]
fn the_orientation_key_turns_the_image_to_rows_down_and_columns_right() {
    let at = |t: &DecodedTexture, x: usize, y: usize| t.rgba[(y * 2 + x) * 4..][..3].to_vec();
    let red = vec![255, 0, 0];
    let with = |value: &str| {
        decode_any(&plain_file(
            VK_R8G8B8A8_UNORM,
            2,
            2,
            &PIXELS,
            &key("KTXorientation", value),
        ))
        .unwrap()
    };
    assert_eq!(at(&with("rd"), 0, 0), red);
    // Rows up: the first row in the file is the bottom of the picture.
    assert_eq!(at(&with("ru"), 0, 1), red);
    assert_eq!(at(&with("ru"), 0, 0), vec![0, 0, 255]);
    // Columns running to the left.
    assert_eq!(at(&with("ld"), 1, 0), red);
    assert_eq!(at(&with("lu"), 1, 1), red);
    // Other keys before it, and a key that is cut off, change nothing wrong.
    let mut keys = key("KTXwriter", "a test");
    keys.extend(key("KTXorientation", "ru"));
    let t = decode_any(&plain_file(VK_R8G8B8A8_UNORM, 2, 2, &PIXELS, &keys)).unwrap();
    assert_eq!(at(&t, 0, 1), red);
    let cut = &key("KTXorientation", "ru")[..9];
    let t = decode_any(&plain_file(VK_R8G8B8A8_UNORM, 2, 2, &PIXELS, cut)).unwrap();
    assert_eq!(at(&t, 0, 0), red);
}

#[test]
fn odd_sizes_flip_without_touching_the_middle() {
    // 3 x 3: the middle column and row stay where they are.
    let mut rgba: Vec<u8> = (0..9u8).flat_map(|i| [i, i, i, 255]).collect();
    flip(&mut rgba, 3, true, true);
    let order: Vec<u8> = rgba.chunks(4).map(|p| p[0]).collect();
    assert_eq!(order, [8, 7, 6, 5, 4, 3, 2, 1, 0]);
}

#[test]
fn what_is_not_a_2d_rgba_texture_is_unsupported_or_damaged() {
    let good = plain_file(VK_R8G8B8A8_UNORM, 2, 2, &PIXELS, &[]);
    let set = |at: usize, v: u32| {
        let mut b = good.clone();
        b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        b
    };
    // faceCount 6 (a cube map), layerCount 2, pixelDepth 2.
    for bytes in [set(36, 6), set(32, 2), set(28, 2)] {
        assert!(
            matches!(decode_any(&bytes), Err(ModelError::Unsupported(m)) if m.contains("cube"))
        );
    }
    // Another pixel format, and zstd on a plain format.
    assert!(matches!(
        decode_any(&set(12, 109)),
        Err(ModelError::Unsupported(_))
    ));
    assert!(matches!(
        decode_any(&set(44, 2)),
        Err(ModelError::Unsupported(_))
    ));
    // No size, or one that is far too big for the few bytes there are.
    assert!(matches!(
        decode_any(&set(20, 0)),
        Err(ModelError::Malformed(_))
    ));
    assert!(matches!(
        decode_any(&set(20, 1 << 30)),
        Err(ModelError::Malformed(_))
    ));
}

#[test]
fn a_cut_level_is_damage() {
    let good = plain_file(VK_R8G8B8A8_UNORM, 2, 2, &PIXELS, &[]);
    for cut in 0..good.len() {
        let result = decode_any(&good[..cut]);
        if cut < good.len() {
            assert!(result.is_err(), "cut at {cut}");
        }
    }
}

#[test]
fn the_header_gives_the_size_before_anything_is_decoded() {
    assert_eq!(dimensions(UASTC), Some((1024, 1024)));
    assert_eq!(dimensions(ETC1S), Some((128, 128)));
    assert_eq!(dimensions(&UASTC[..40]), None);
    assert_eq!(super::super::header_pixels(ETC1S), Some(128 * 128));
}

#[test]
fn a_uastc_texture_with_zstd_decodes_to_its_nearly_flat_normal_map() {
    let t = decode_any(UASTC).unwrap();
    assert_eq!((t.width, t.height), (1024, 1024));
    assert_eq!(t.rgba.len(), 1024 * 1024 * 4);
    // Within one level of the flat value (127, 127, 255): the encoder stores it block by block.
    let off = t.rgba.chunks(4).filter(|p| {
        !(p[0].abs_diff(127) <= 1 && p[1].abs_diff(127) <= 1 && p[2] >= 254 && p[3] == 255)
    });
    // Eight texels of the lens differ; the transcoder is bit-exact, so the count is fixed.
    assert_eq!(off.count(), 8);
}

#[test]
fn an_etc1s_texture_decodes_to_the_same_pixels_every_time() {
    let t = decode_any(ETC1S).unwrap();
    assert_eq!((t.width, t.height), (128, 128));
    assert!(
        t.rgba
            .chunks(4)
            .all(|p| p[0] == p[1] && p[1] == p[2] && p[3] == 255)
    );
    let sum: u64 = t.rgba.chunks(4).map(|p| u64::from(p[0])).sum();
    assert_eq!(sum, 2_537_505, "the transcoder output changed");
    assert_eq!(&t.rgba[..4], &[0, 0, 0, 255]);
    assert_eq!(decode_any(ETC1S).unwrap(), t);
}

#[test]
fn damaged_basis_files_are_errors_and_never_panic() {
    for valid in [ETC1S, UASTC] {
        for cut in (0..valid.len()).step_by(3) {
            let _ = decode_any(&valid[..cut]);
        }
        let mut state = 0x9E37_79B9_7F4A_7C15u64 ^ valid.len() as u64;
        for _ in 0..500 {
            let mut bytes = valid.to_vec();
            for _ in 0..1 + state % 5 {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                // Mostly the header and the start of the data, where the sizes are.
                let at = (state % (bytes.len() as u64).min(400 + state % 64)) as usize;
                bytes[at] = (state >> 32) as u8;
            }
            let started = std::time::Instant::now();
            let _ = decode_any(&bytes);
            assert!(
                started.elapsed().as_secs() < 10,
                "a damaged file took {:?}",
                started.elapsed()
            );
        }
    }
}

/// Sets the 64-bit field at `at` of a copy of `bytes`.
fn with_u64(bytes: &[u8], at: usize, value: u64) -> Vec<u8> {
    let mut b = bytes.to_vec();
    b[at..at + 8].copy_from_slice(&value.to_le_bytes());
    b
}

fn with_u32(bytes: &[u8], at: usize, value: u32) -> Vec<u8> {
    let mut b = bytes.to_vec();
    b[at..at + 4].copy_from_slice(&value.to_le_bytes());
    b
}

#[test]
fn a_level_that_unpacks_to_more_than_its_texels_can_need_is_refused_before_decoding() {
    // The first level index entry: offset, length, uncompressed length.
    let at = HEADER_LEN + 16;
    // 2047 MiB of zstd output for a 1024 x 1024 texture whose blocks need 16 MiB.
    let huge = with_u64(UASTC, at, 2047 << 20);
    let result = decode_any(&huge);
    assert!(
        matches!(&result, Err(ModelError::Malformed(m)) if m.contains("more data than its texels")),
        "{result:?}"
    );
    assert_eq!(
        extra_bytes(&huge),
        0,
        "nothing is reserved for a header that is refused"
    );
    // What the file really states is counted for the room the decode takes.
    let real = u64::from_le_bytes(UASTC[at..at + 8].try_into().unwrap());
    assert_eq!(extra_bytes(UASTC) as u64, real);
    assert!(real <= block_bytes(1024, 1024) + LEVEL_MARGIN);
}

#[test]
fn the_sizes_of_the_header_are_checked_against_the_file() {
    // Level count, a level that reaches past the end, global data and descriptors out of the file.
    let cases = [
        with_u32(UASTC, 40, 15),
        with_u32(UASTC, 40, 500),
        with_u64(UASTC, HEADER_LEN, u64::MAX - 4),
        with_u64(UASTC, HEADER_LEN + 8, 1 << 40),
        with_u64(UASTC, 72, 1 << 40),
        with_u64(UASTC, 64, u64::MAX),
        with_u32(UASTC, 52, u32::MAX),
        with_u32(UASTC, 60, u32::MAX),
    ];
    for (i, bytes) in cases.iter().enumerate() {
        assert!(
            matches!(decode_any(bytes), Err(ModelError::Malformed(_))),
            "case {i}"
        );
    }
    // The ETC1S file keeps its global data (the codebooks) inside the allowed size.
    assert!(decode_any(ETC1S).is_ok());
}
