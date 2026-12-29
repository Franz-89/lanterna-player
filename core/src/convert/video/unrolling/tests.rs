use std::io::Cursor;

use super::*;

#[test]
fn the_rates_of_television_are_exact() {
    assert_eq!(rate(25.0), (25, 1));
    assert_eq!(rate(30.0), (30, 1));
    assert_eq!(rate(29.970_03), (30_000, 1001));
    assert_eq!(rate(23.976), (24_000, 1001));
    assert_eq!(rate(59.94), (60_000, 1001));
    assert_eq!(rate(12.5), (12_500, 1000));
}

#[test]
fn a_stored_png_of_several_chunks_and_blocks_is_read_back() {
    // Written by the png crate, without compression or filter.
    let (width, height) = (300u32, 250u32);
    let picture: Vec<u8> = (0..width * height).map(|i| (i % 251) as u8).collect();
    let mut file = Vec::new();
    let mut encoder = ::png::Encoder::new(&mut file, width, height);
    encoder.set_color(::png::ColorType::Grayscale);
    encoder.set_compression(::png::Compression::NoCompression);
    encoder.set_filter(::png::Filter::NoFilter);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&picture).unwrap();
    writer.finish().unwrap();

    let two = [file.clone(), file].concat();
    let mut input = Cursor::new(two);
    let mut row = vec![0; width as usize];
    for _ in 0..2 {
        let mut read = Vec::new();
        let more = png::read(&mut input, (width, height), 8, &mut row, |_, row| {
            read.extend_from_slice(row);
        });
        assert!(more.unwrap());
        assert_eq!(read, picture);
    }
    let end = png::read(&mut input, (width, height), 8, &mut row, |_, _| {});
    assert!(!end.unwrap());
}

#[test]
fn a_cut_png_is_an_error() {
    let mut row = vec![0; 2];
    let mut input = Cursor::new(b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec());
    assert!(png::read(&mut input, (2, 2), 8, &mut row, |_, _| {}).is_err());
}
