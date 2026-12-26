use std::path::PathBuf;

use super::*;

fn png(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    let pixels: Vec<u8> = (0..width * height).flat_map(|_| rgba).collect();
    writer.write_image_data(&pixels).unwrap();
    writer.finish().unwrap();
    out
}

/// A 2 x 2 bitmap entry of 32 bits with the alpha 255, 0, 128 and 255 (bottom row first).
fn bitmap_2x2() -> Vec<u8> {
    let mut b = Vec::new();
    for field in [40u32, 2, 4] {
        b.extend_from_slice(&field.to_le_bytes());
    }
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&32u16.to_le_bytes());
    b.extend_from_slice(&[0; 24]);
    // Bottom row (blue, 255 / green, 0), then the top row (red, 128 / white, 255).
    b.extend_from_slice(&[255, 0, 0, 255, 0, 255, 0, 0]);
    b.extend_from_slice(&[0, 0, 255, 128, 255, 255, 255, 255]);
    // The mask: one row of 4 bytes each.
    b.extend_from_slice(&[0; 8]);
    b
}

/// An ICO of `(side byte, bits, data)` entries, the data after the directory.
fn ico(entries: &[(u8, u16, Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![0, 0, 1, 0];
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    let mut at = (HEADER_BYTES + entries.len() * ENTRY_BYTES) as u32;
    for (side, bits, data) in entries {
        out.extend_from_slice(&[*side, *side, 0, 0, 1, 0]);
        out.extend_from_slice(&bits.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&at.to_le_bytes());
        at += data.len() as u32;
    }
    for (.., data) in entries {
        out.extend_from_slice(data);
    }
    out
}

fn converted(bytes: &[u8], cursor: bool) -> Result<(u32, u32, Vec<u8>)> {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join(if cursor { "a.cur" } else { "a.ico" });
    std::fs::write(&source, bytes).unwrap();
    let out = dir.path().join("a.png");
    convert(&source, cursor, &out)?;
    let decoder = png::Decoder::new(std::io::BufReader::new(File::open(&out).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgba);
    Ok((info.width, info.height, pixels))
}

#[test]
fn the_largest_entry_wins_over_a_deeper_smaller_one() {
    let file = ico(&[
        (16, 32, png(16, 16, [1, 2, 3, 255])),
        (64, 8, png(64, 64, [9, 9, 9, 255])),
        (32, 32, png(32, 32, [4, 5, 6, 255])),
    ]);
    let (w, h, pixels) = converted(&file, false).unwrap();
    assert_eq!((w, h), (64, 64));
    assert_eq!(&pixels[..4], &[9, 9, 9, 255]);
}

#[test]
fn of_equal_size_the_most_bits_win_whatever_the_order() {
    let deep = png(32, 32, [1, 2, 3, 255]);
    let shallow = png(32, 32, [7, 7, 7, 255]);
    for entries in [
        vec![(32, 8, shallow.clone()), (32, 32, deep.clone())],
        vec![(32, 32, deep.clone()), (32, 8, shallow.clone())],
    ] {
        let (_, _, pixels) = converted(&ico(&entries), false).unwrap();
        assert_eq!(&pixels[..4], &[1, 2, 3, 255]);
    }
}

#[test]
fn the_size_the_player_showed_before_is_the_one_converted() {
    // The test files of the player suites: a 16 and a 64 pixel entry of 24 bits.
    let file = ico(&[
        (16, 24, png(16, 16, [0x10, 0x20, 0x30, 255])),
        (64, 24, png(64, 64, [0xC0, 0x40, 0x20, 255])),
    ]);
    assert_eq!(converted(&file, false).unwrap().0, 64);
}

#[test]
fn a_bitmap_entry_keeps_its_transparency() {
    let (w, h, pixels) = converted(&ico(&[(2, 32, bitmap_2x2())]), false).unwrap();
    assert_eq!((w, h), (2, 2));
    // The top row first: red at 128, white; then blue, green at 0.
    let alpha: Vec<u8> = pixels.chunks(4).map(|p| p[3]).collect();
    assert_eq!(alpha, [128, 255, 255, 0]);
    assert_eq!(&pixels[..3], &[255, 0, 0]);
}

#[test]
fn a_cursor_becomes_a_picture_through_the_same_decoder() {
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/image/pointer.cur");
    let bytes = std::fs::read(fixture).unwrap();
    let (w, h, pixels) = converted(&bytes, true).unwrap();
    assert!(w > 0 && h > 0);
    assert_eq!(pixels.len() as u32, w * h * 4);
}

#[test]
fn damaged_directories_are_errors() {
    let good = ico(&[(16, 32, png(16, 16, [1, 2, 3, 255]))]);
    let mut lies_about_the_count = good.clone();
    lies_about_the_count[4] = 200;
    let mut offset_past_the_end = good.clone();
    offset_past_the_end[HEADER_BYTES + 12..HEADER_BYTES + 16]
        .copy_from_slice(&u32::MAX.to_le_bytes());
    let mut size_zero = good.clone();
    size_zero[HEADER_BYTES + 8..HEADER_BYTES + 12].copy_from_slice(&0u32.to_le_bytes());
    let mut inside_the_directory = good.clone();
    inside_the_directory[HEADER_BYTES + 12..HEADER_BYTES + 16].copy_from_slice(&2u32.to_le_bytes());
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("empty", Vec::new()),
        ("header only cut", good[..4].to_vec()),
        ("no entries", vec![0, 0, 1, 0, 0, 0]),
        ("directory cut", good[..HEADER_BYTES + 5].to_vec()),
        ("data cut", good[..good.len() - 20].to_vec()),
        ("count too big", lies_about_the_count),
        ("offset past the end", offset_past_the_end),
        ("size zero", size_zero),
        ("data inside the directory", inside_the_directory),
        ("garbage data", ico(&[(16, 32, vec![0xAB; 64])])),
        ("empty data", ico(&[(16, 32, vec![0])])),
    ];
    for (what, bytes) in cases {
        for cursor in [false, true] {
            assert!(
                converted(&bytes, cursor).is_err(),
                "{what} (cursor {cursor})"
            );
        }
    }
}

#[test]
fn a_length_too_long_does_not_hide_a_picture_that_is_all_there() {
    let mut bytes = ico(&[(16, 32, png(16, 16, [1, 2, 3, 255]))]);
    bytes[HEADER_BYTES + 8..HEADER_BYTES + 12].copy_from_slice(&u32::MAX.to_le_bytes());
    let (width, height, _) = converted(&bytes, false).unwrap();
    assert_eq!((width, height), (16, 16));
}

#[test]
fn a_png_entry_has_its_own_size_within_a_limit() {
    // The directory cannot say more than 256: the picture inside does.
    let (width, height, _) =
        converted(&ico(&[(0, 32, png(512, 512, [1, 2, 3, 255]))]), false).unwrap();
    assert_eq!((width, height), (512, 512));
    assert!(converted(&ico(&[(16, 32, png(4097, 1, [1, 2, 3, 255]))]), false).is_err());
}

#[test]
fn a_file_over_the_size_limit_is_refused_before_it_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("big.ico");
    let file = File::create(&source).unwrap();
    file.set_len(MAX_SOURCE_BYTES + 1).unwrap();
    assert!(convert(&source, false, &dir.path().join("out.png")).is_err());
}

#[test]
fn a_png_entry_of_any_colour_type_is_shown() {
    let rgb = |color: png::ColorType, samples: &[u8]| {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, 2, 2);
        encoder.set_color(color);
        encoder.set_depth(png::BitDepth::Eight);
        if color == png::ColorType::Indexed {
            encoder.set_palette(vec![10, 20, 30, 40, 50, 60]);
        }
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(samples).unwrap();
        writer.finish().unwrap();
        out
    };
    let cases = [
        (png::ColorType::Rgb, [1, 2, 3].repeat(4), [1, 2, 3, 255]),
        (png::ColorType::Grayscale, vec![7; 4], [7, 7, 7, 255]),
        (
            png::ColorType::GrayscaleAlpha,
            [7, 9].repeat(4),
            [7, 7, 7, 9],
        ),
        (png::ColorType::Indexed, vec![1; 4], [40, 50, 60, 255]),
    ];
    for (color, samples, first) in cases {
        let file = ico(&[(2, 32, rgb(color, &samples))]);
        let (w, h, pixels) = converted(&file, false).unwrap();
        assert_eq!((w, h), (2, 2), "{color:?}");
        assert_eq!(&pixels[..4], &first, "{color:?}");
    }
}
