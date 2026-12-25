//! TIFFs in tiles or with JPEG inside, which FFmpeg gives as a black picture, read back whole.

use super::*;

/// How the pixels of a test file are stored.
#[derive(Clone, Copy)]
struct Kind {
    compression: u16,
    photometric: u16,
    channels: usize,
    /// 1, 8 or 16.
    bits: u16,
    /// Each channel by itself.
    planar: bool,
    /// Tiles of 32 x 32, else strips of 16 rows.
    tiles: bool,
    big_endian: bool,
    /// What the extra sample is.
    extra: Option<u16>,
}

const PLAIN: Kind = Kind {
    compression: 1,
    photometric: 2,
    channels: 3,
    bits: 8,
    planar: false,
    tiles: true,
    big_endian: false,
    extra: None,
};
const JPEG: Kind = Kind {
    compression: 7,
    ..PLAIN
};

const WIDTH: usize = 100;
const HEIGHT: usize = 70;

/// Smooth, so that a JPEG gives it back almost as it was.
fn colour(x: usize, y: usize) -> [u8; 4] {
    [
        (40 + x * 2) as u8,
        (230 - y * 3) as u8,
        (30 + x + y) as u8,
        (90 + x) as u8,
    ]
}

/// The samples stored for a pixel, of 8 bits.
fn stored(kind: &Kind, x: usize, y: usize) -> Vec<u8> {
    let [r, g, b, a] = colour(x, y);
    let ycc = |kr: f64, kg: f64, kb: f64, more: f64| {
        (f64::from(r) * kr + f64::from(g) * kg + f64::from(b) * kb + more).round() as u8
    };
    let [r, g, b] = if kind.extra == Some(1) {
        [r, g, b].map(|c| ((u32::from(c) * u32::from(a) + 127) / 255) as u8)
    } else {
        [r, g, b]
    };
    match (kind.photometric, kind.channels) {
        (0, 1) => vec![255 - r],
        (1, 1) => vec![r],
        (1, 2) => vec![r, a],
        (2, 3) => vec![r, g, b],
        (2, 4) => vec![r, g, b, a],
        (6, 3) => vec![
            ycc(0.299, 0.587, 0.114, 0.0),
            ycc(-0.168_736, -0.331_264, 0.5, 128.0),
            ycc(0.5, -0.418_688, -0.081_312, 128.0),
        ],
        _ => vec![r; kind.channels],
    }
}

/// The JPEG of `samples`, which are written as they are, whatever they mean.
fn jpeg_of(samples: &[u8], width: usize, height: usize, channels: usize) -> Vec<u8> {
    use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
    let mut out = Vec::new();
    let mut encoder = Encoder::new(&mut out, 100);
    encoder.set_sampling_factor(SamplingFactor::F_1_1);
    let kind = if channels == 1 {
        ColorType::Luma
    } else {
        ColorType::Ycbcr
    };
    encoder
        .encode(samples, width as u16, height as u16, kind)
        .unwrap();
    out
}

/// The tables of a JPEG as a stream of their own, and the JPEG without them, as most writers of
/// such TIFFs have it.
fn without_tables(jpeg: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let (mut tables, mut rest) = (vec![0xFF, 0xD8], vec![0xFF, 0xD8]);
    let mut at = 2;
    loop {
        let marker = jpeg[at + 1];
        if marker == 0xDA {
            break;
        }
        let end = at + 2 + usize::from(u16::from_be_bytes([jpeg[at + 2], jpeg[at + 3]]));
        if matches!(marker, 0xDB | 0xC4) {
            tables.extend(&jpeg[at..end]);
        } else {
            rest.extend(&jpeg[at..end]);
        }
        at = end;
    }
    tables.extend([0xFF, 0xD9]);
    rest.extend(&jpeg[at..]);
    (tables, rest)
}

/// The number of a tag, and its type, count and bytes.
type Entry = (u16, (u16, usize, Vec<u8>));

/// The TIFF of the test picture. With `shared` the tables of the JPEGs are in the directory.
fn tiff_of(kind: Kind, shared: bool) -> Vec<u8> {
    let short = |v: u16| {
        if kind.big_endian {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    let long = |v: u32| {
        if kind.big_endian {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    let (across, down) = if kind.tiles { (32, 32) } else { (WIDTH, 16) };
    let planes = if kind.planar { kind.channels } else { 1 };
    let mut tables = Vec::new();
    let mut chunks = Vec::new();
    for plane in 0..planes {
        for top in (0..HEIGHT).step_by(down) {
            for left in (0..WIDTH).step_by(across) {
                // Tiles are whole past the edge; the last strip is short.
                let rows = if kind.tiles {
                    down
                } else {
                    down.min(HEIGHT - top)
                };
                let mut samples = Vec::new();
                for y in top..top + rows {
                    for x in left..left + across {
                        let pixel = stored(&kind, x.min(WIDTH - 1), y.min(HEIGHT - 1));
                        if kind.planar {
                            samples.push(pixel[plane]);
                        } else {
                            samples.extend(pixel);
                        }
                    }
                }
                let channels = if kind.planar { 1 } else { kind.channels };
                chunks.push(match kind.compression {
                    7 => {
                        let whole = jpeg_of(&samples, across, rows, channels);
                        if shared {
                            let (found, rest) = without_tables(&whole);
                            tables = found;
                            rest
                        } else {
                            whole
                        }
                    }
                    compression => {
                        let bytes: Vec<u8> = match kind.bits {
                            1 => samples
                                .chunks(8)
                                .map(|p| p.iter().fold(0, |byte, v| byte << 1 | v >> 7))
                                .collect(),
                            8 => samples,
                            _ => samples
                                .iter()
                                .flat_map(|v| short(u16::from(*v) * 257))
                                .collect(),
                        };
                        match compression {
                            5 => weezl::encode::Encoder::with_tiff_size_switch(
                                weezl::BitOrder::Msb,
                                8,
                            )
                            .encode(&bytes)
                            .unwrap(),
                            8 => {
                                use std::io::Write;
                                let mut out = flate2::write::ZlibEncoder::new(
                                    Vec::new(),
                                    flate2::Compression::fast(),
                                );
                                out.write_all(&bytes).unwrap();
                                out.finish().unwrap()
                            }
                            _ => bytes,
                        }
                    }
                });
            }
        }
    }
    let mut out = if kind.big_endian {
        b"MM\0\x2a\0\0\0\0".to_vec()
    } else {
        b"II\x2a\0\0\0\0\0".to_vec()
    };
    let (mut offsets, mut lengths) = (Vec::new(), Vec::new());
    for chunk in &chunks {
        offsets.push(out.len() as u32);
        lengths.push(chunk.len() as u32);
        out.extend(chunk);
        out.resize(out.len().next_multiple_of(2), 0);
    }
    let shorts = |v: &[u16]| (3u16, v.len(), v.iter().flat_map(|v| short(*v)).collect());
    let longs = |v: &[u32]| (4u16, v.len(), v.iter().flat_map(|v| long(*v)).collect());
    let mut tags: Vec<Entry> = vec![
        (256, shorts(&[WIDTH as u16])),
        (257, shorts(&[HEIGHT as u16])),
        (258, shorts(&vec![kind.bits; kind.channels])),
        (259, shorts(&[kind.compression])),
        (262, shorts(&[kind.photometric])),
        (277, shorts(&[kind.channels as u16])),
        (284, shorts(&[if kind.planar { 2 } else { 1 }])),
    ];
    if kind.tiles {
        tags.push((322, shorts(&[32])));
        tags.push((323, shorts(&[32])));
        tags.push((324, longs(&offsets)));
        tags.push((325, longs(&lengths)));
    } else {
        tags.push((273, longs(&offsets)));
        tags.push((278, shorts(&[16])));
        tags.push((279, longs(&lengths)));
    }
    if let Some(extra) = kind.extra {
        tags.push((338, shorts(&[extra])));
    }
    if kind.photometric == 6 {
        tags.push((530, shorts(&[1, 1])));
    }
    if shared {
        tags.push((347, (7, tables.len(), tables)));
    }
    tags.sort_by_key(|t| t.0);
    let mut directory = short(tags.len() as u16).to_vec();
    for (tag, (form, count, mut value)) in tags {
        directory.extend(short(tag));
        directory.extend(short(form));
        directory.extend(long(count as u32));
        if value.len() <= 4 {
            value.resize(4, 0);
            directory.extend(value);
        } else {
            directory.extend(long(out.len() as u32));
            out.extend(value);
            out.resize(out.len().next_multiple_of(2), 0);
        }
    }
    let at = out.len() as u32;
    out[4..8].copy_from_slice(&long(at));
    out.extend(directory);
    out.extend([0; 4]);
    out
}

/// The colour of a pixel read, in 8 bits, opaque where there is no alpha.
fn seen(picture: &Picture, x: usize, y: usize) -> [i32; 4] {
    let channels = picture.pixels.channels();
    let at = (y * WIDTH + x) * channels;
    let mut out = [0, 0, 0, 255];
    for (c, out) in out.iter_mut().enumerate().take(channels) {
        *out = match picture.pixels.samples() {
            Samples::Eight(v) => i32::from(v[at + c]),
            Samples::Sixteen(v) => i32::from(v[at + c] / 257),
        };
    }
    out
}

fn assert_reads(reader: &mut PictureReader, path: &Path, kind: Kind, name: &str, within: i32) {
    let got = reader
        .read(path, &running())
        .unwrap_or_else(|why| panic!("{name}: {why:?}"));
    assert_eq!(
        (got.pixels.width(), got.pixels.height()),
        (WIDTH as u32, HEIGHT as u32),
        "{name}"
    );
    assert_eq!(got.sixteen, kind.bits == 16, "{name}");
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let [r, g, b, a] = colour(x, y);
            let grey = kind.photometric < 2;
            let mut wanted = [r, if grey { r } else { g }, if grey { r } else { b }, 255];
            if kind.extra.is_some() {
                wanted[3] = a;
            }
            if kind.bits == 1 {
                wanted[..3].fill(if r >= 128 { 255 } else { 0 });
            }
            let found = seen(&got, x, y);
            assert!(
                (0..4).all(|c| (found[c] - i32::from(wanted[c])).abs() <= within),
                "{name} at {x},{y}: {found:?} for {wanted:?}"
            );
        }
    }
}

#[test]
fn tiffs_in_tiles_or_with_jpeg_inside_are_read() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let mut reader = PictureReader::new(Some(lib), &cache);
    let grey = Kind {
        photometric: 1,
        channels: 1,
        ..PLAIN
    };
    let clear = Kind {
        channels: 4,
        extra: Some(2),
        ..PLAIN
    };
    let strips = |kind| Kind {
        tiles: false,
        ..kind
    };
    let jpeg_grey = Kind {
        compression: 7,
        ..grey
    };
    let jpeg_ycc = Kind {
        photometric: 6,
        ..JPEG
    };
    let kinds = [
        ("tiles", PLAIN, false),
        (
            "tiles, LZW",
            Kind {
                compression: 5,
                ..PLAIN
            },
            false,
        ),
        (
            "tiles, deflate",
            Kind {
                compression: 8,
                ..PLAIN
            },
            false,
        ),
        ("tiles, 16 bit", Kind { bits: 16, ..PLAIN }, false),
        (
            "tiles, 16 bit, big endian",
            Kind {
                bits: 16,
                big_endian: true,
                ..PLAIN
            },
            false,
        ),
        (
            "tiles, planes",
            Kind {
                planar: true,
                ..PLAIN
            },
            false,
        ),
        ("tiles, alpha", clear, false),
        (
            "tiles, alpha, planes",
            Kind {
                planar: true,
                ..clear
            },
            false,
        ),
        ("tiles, grey", grey, false),
        (
            "tiles, grey, white is zero",
            Kind {
                photometric: 0,
                ..grey
            },
            false,
        ),
        (
            "tiles, grey and alpha",
            Kind {
                channels: 2,
                extra: Some(2),
                ..grey
            },
            false,
        ),
        ("tiles, one bit", Kind { bits: 1, ..grey }, false),
        ("strips, JPEG", strips(JPEG), false),
        ("strips, JPEG, shared tables", strips(JPEG), true),
        ("strips, JPEG, YCbCr", strips(jpeg_ycc), true),
        ("strips, JPEG, grey", strips(jpeg_grey), true),
        (
            "strips, JPEG, planes",
            strips(Kind {
                planar: true,
                ..JPEG
            }),
            false,
        ),
        ("tiles, JPEG", JPEG, true),
        ("tiles, JPEG, YCbCr", jpeg_ycc, false),
        ("tiles, JPEG, grey", jpeg_grey, false),
    ];
    for (name, kind, shared) in kinds {
        let path = put(dir.path(), "a.tif", &tiff_of(kind, shared));
        let within = if kind.compression == 7 { 5 } else { 0 };
        assert_reads(&mut reader, &path, kind, name, within);
    }
}

#[test]
fn a_tiff_that_would_come_out_black_is_refused() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let mut reader = PictureReader::new(Some(lib), &cache);
    let mut old_jpeg = tiff_of(
        Kind {
            tiles: false,
            ..PLAIN
        },
        false,
    );
    // The compression is the fourth entry of the directory.
    let directory = u32::from_le_bytes(old_jpeg[4..8].try_into().unwrap()) as usize;
    old_jpeg[directory + 2 + 3 * 12 + 8] = 6;
    let four = Kind {
        photometric: 5,
        channels: 4,
        ..PLAIN
    };
    let big = {
        let mut big = b"II\x2b\0\x08\0\0\0\x10\0\0\0\0\0\0\0".to_vec();
        big.resize(200, 0);
        big
    };
    for (name, bytes) in [
        ("JPEG of the old kind", old_jpeg),
        (
            "palette in tiles",
            tiff_of(
                Kind {
                    photometric: 3,
                    channels: 1,
                    ..PLAIN
                },
                false,
            ),
        ),
        ("CMYK in tiles", tiff_of(four, false)),
        ("BigTIFF", big),
    ] {
        let path = put(dir.path(), "a.tif", &bytes);
        let got = reader.read(&path, &running()).map(|p| p.format);
        assert!(
            matches!(got, Err(Failure::Refused(Refusal::Unsupported(_)))),
            "{name}: {got:?}"
        );
    }
    // One whose tiles are not all in the file is damaged.
    let mut cut = tiff_of(PLAIN, false);
    let directory = u32::from_le_bytes(cut[4..8].try_into().unwrap()) as usize;
    let entries = cut.split_off(directory);
    cut.drain(200..4200);
    let at = cut.len() as u32;
    cut[4..8].copy_from_slice(&at.to_le_bytes());
    cut.extend(entries);
    let path = put(dir.path(), "a.tif", &cut);
    let got = reader.read(&path, &running()).map(|p| p.format);
    assert!(
        matches!(got, Err(Failure::Refused(Refusal::Unreadable(_)))),
        "{got:?}"
    );
}

#[test]
fn a_black_picture_of_a_file_that_holds_more_is_refused() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let mut reader = PictureReader::new(Some(lib), &cache);
    // A PSD saved without its composite, which is then blank: the picture is in the layers.
    let (width, height) = (300u32, 200u32);
    let mut state = 1u32;
    let layers: Vec<u8> = (0..600_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect();
    let with_layers = |layers: &[u8]| {
        let mut out = b"8BPS\0\x01\0\0\0\0\0\0\0\x03".to_vec();
        out.extend(height.to_be_bytes());
        out.extend(width.to_be_bytes());
        out.extend([0, 8, 0, 3]);
        out.extend([0; 8]);
        out.extend((layers.len() as u32).to_be_bytes());
        out.extend(layers);
        out.extend([0, 0]);
        out.resize(out.len() + (width * height * 3) as usize, 255);
        out
    };
    let blank = put(dir.path(), "blank.psd", &with_layers(&layers));
    let got = reader.read(&blank, &running()).map(|p| p.format);
    assert!(
        matches!(got, Err(Failure::Refused(Refusal::Unsupported(_)))),
        "{got:?}"
    );
    // One that is white, and one of many pixels: nothing else is in the file.
    let white = put(dir.path(), "white.psd", &with_layers(&[]));
    assert!(reader.read(&white, &running()).is_ok());
    let large = put(dir.path(), "large.bmp", &bmp(3_000, 2_000));
    assert!(reader.read(&large, &running()).is_ok());
}

#[test]
fn colours_multiplied_by_the_alpha_are_divided_again() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(Some(lib), &dir.path().join("cache"));
    let multiplied = Kind {
        channels: 4,
        extra: Some(1),
        ..PLAIN
    };
    for tiles in [true, false] {
        for bits in [8, 16] {
            let kind = Kind {
                tiles,
                bits,
                ..multiplied
            };
            let path = put(dir.path(), "a.tif", &tiff_of(kind, false));
            assert_reads(&mut reader, &path, kind, &format!("{tiles} {bits}"), 2);
        }
    }
    // Straight alpha is left as it is.
    let kind = Kind {
        extra: Some(2),
        tiles: false,
        ..multiplied
    };
    let path = put(dir.path(), "a.tif", &tiff_of(kind, false));
    assert_reads(&mut reader, &path, kind, "straight", 0);
}
