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
    size: (usize, usize),
    /// Tiles, of this side, else strips of 16 rows.
    tiles: bool,
    side: usize,
    big_endian: bool,
    /// What the extra sample is.
    extra: Option<u16>,
    /// Samples after those, that say nothing of what they are.
    more: usize,
    /// Differences are stored.
    differences: bool,
    /// Half the colours, each way.
    halved: bool,
}

const PLAIN: Kind = Kind {
    compression: 1,
    photometric: 2,
    channels: 3,
    bits: 8,
    planar: false,
    size: (WIDTH, HEIGHT),
    tiles: true,
    side: 32,
    big_endian: false,
    extra: None,
    more: 0,
    differences: false,
    halved: false,
};
const JPEG: Kind = Kind {
    compression: 7,
    ..PLAIN
};

const WIDTH: usize = 100;
const HEIGHT: usize = 70;

/// Smooth, so that a JPEG gives it back almost as it was.
fn colour(x: usize, y: usize) -> [u8; 4] {
    // There and back.
    let (x, y) = (x % 200, y % 140);
    let (x, y) = (x.min(200 - x), y.min(140 - y));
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
    let mut out = match (kind.photometric, kind.channels) {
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
    };
    out.extend((0..kind.more).map(|n| ((x * 71 + y * 113) % 251 + n) as u8));
    out
}

/// The JPEG of `samples`, which are written as they are, whatever they mean.
fn jpeg_of(samples: &[u8], width: usize, height: usize, channels: usize, halved: bool) -> Vec<u8> {
    use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
    let mut out = Vec::new();
    let mut encoder = Encoder::new(&mut out, 100);
    encoder.set_sampling_factor(if halved {
        SamplingFactor::F_2_2
    } else {
        SamplingFactor::F_1_1
    });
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
    let (width, height) = kind.size;
    let (across, down) = if kind.tiles {
        (kind.side, kind.side)
    } else {
        (width, 16)
    };
    let per_pixel = kind.channels + kind.more;
    let planes = if kind.planar { per_pixel } else { 1 };
    let mut tables = Vec::new();
    let mut chunks = Vec::new();
    for plane in 0..planes {
        for top in (0..height).step_by(down) {
            for left in (0..width).step_by(across) {
                // Tiles are whole past the edge; the last strip is short.
                let rows = if kind.tiles {
                    down
                } else {
                    down.min(height - top)
                };
                let mut samples = Vec::new();
                for y in top..top + rows {
                    for x in left..left + across {
                        let pixel = stored(&kind, x.min(width - 1), y.min(height - 1));
                        if kind.planar {
                            samples.push(pixel[plane]);
                        } else {
                            samples.extend(pixel);
                        }
                    }
                }
                let channels = if kind.planar { 1 } else { per_pixel };
                chunks.push(match kind.compression {
                    7 => {
                        let whole = jpeg_of(&samples, across, rows, channels, kind.halved);
                        if shared {
                            let (found, rest) = without_tables(&whole);
                            tables = found;
                            rest
                        } else {
                            whole
                        }
                    }
                    compression => {
                        let mut wide: Vec<u16> =
                            samples.iter().map(|v| u16::from(*v) * 257).collect();
                        if kind.differences {
                            for row in samples.chunks_mut(across * channels) {
                                for at in (channels..row.len()).rev() {
                                    row[at] = row[at].wrapping_sub(row[at - channels]);
                                }
                            }
                            for row in wide.chunks_mut(across * channels) {
                                for at in (channels..row.len()).rev() {
                                    row[at] = row[at].wrapping_sub(row[at - channels]);
                                }
                            }
                        }
                        let bytes: Vec<u8> = match kind.bits {
                            1 => samples
                                .chunks(across * channels)
                                .flat_map(|row| row.chunks(8))
                                .map(|p| {
                                    p.iter().fold(0, |byte, v| byte << 1 | v >> 7) << (8 - p.len())
                                })
                                .collect(),
                            8 => samples,
                            _ => wide.iter().flat_map(|v| short(*v)).collect(),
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
        (256, shorts(&[width as u16])),
        (257, shorts(&[height as u16])),
        (258, shorts(&vec![kind.bits; per_pixel])),
        (259, shorts(&[kind.compression])),
        (262, shorts(&[kind.photometric])),
        (277, shorts(&[per_pixel as u16])),
        (284, shorts(&[if kind.planar { 2 } else { 1 }])),
    ];
    if kind.tiles {
        tags.push((322, shorts(&[kind.side as u16])));
        tags.push((323, shorts(&[kind.side as u16])));
        tags.push((324, longs(&offsets)));
        tags.push((325, longs(&lengths)));
    } else {
        tags.push((273, longs(&offsets)));
        tags.push((278, shorts(&[16])));
        tags.push((279, longs(&lengths)));
    }
    let extra: Vec<u16> = kind.extra.into_iter().chain(vec![0; kind.more]).collect();
    if !extra.is_empty() {
        tags.push((338, shorts(&extra)));
    }
    if kind.differences {
        tags.push((317, shorts(&[2])));
    }
    if kind.photometric == 6 {
        tags.push((530, shorts(&[if kind.halved { 2 } else { 1 }; 2])));
        // As libtiff has them.
        let rationals = |v: &[[u32; 2]]| {
            (
                5u16,
                v.len(),
                v.iter().flatten().flat_map(|v| long(*v)).collect(),
            )
        };
        tags.push((529, rationals(&[[299, 1000], [587, 1000], [114, 1000]])));
        tags.push((
            532,
            rationals(&[[0, 1], [255, 1], [128, 1], [255, 1], [128, 1], [255, 1]]),
        ));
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
    let at = (y * picture.pixels.width() as usize + x) * channels;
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
        (kind.size.0 as u32, kind.size.1 as u32),
        "{name}"
    );
    assert_eq!(got.sixteen, kind.bits == 16, "{name}");
    for y in 0..kind.size.1 {
        for x in 0..kind.size.0 {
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
    let halved = Kind {
        halved: true,
        ..jpeg_ycc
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
        ("tiles, JPEG, half the colours", halved, true),
        ("strips, JPEG, half the colours", strips(halved), true),
    ];
    for (name, kind, shared) in kinds {
        let path = put(dir.path(), "a.tif", &tiff_of(kind, shared));
        let within = if kind.compression == 7 { 5 } else { 0 };
        assert_reads(&mut reader, &path, kind, name, within);
    }
}

/// Samples that say nothing of what they are lie between the colours, and count for the differences.
#[test]
fn tiffs_that_store_differences_are_read_whatever_samples_they_have() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(Some(lib), &dir.path().join("cache"));
    let clear = Kind {
        channels: 4,
        extra: Some(2),
        ..PLAIN
    };
    let differences = Kind {
        compression: 5,
        differences: true,
        ..PLAIN
    };
    let another = Kind {
        more: 1,
        ..differences
    };
    let kinds = [
        ("tiles, differences", differences),
        (
            "tiles, differences, deflate",
            Kind {
                compression: 8,
                ..another
            },
        ),
        (
            "tiles, differences, deflate, 16 bit, big endian",
            Kind {
                compression: 8,
                bits: 16,
                big_endian: true,
                more: 2,
                ..another
            },
        ),
        (
            "tiles, planes, LZW",
            Kind {
                planar: true,
                compression: 5,
                ..PLAIN
            },
        ),
        ("tiles, differences, a sample more", another),
        (
            "tiles, differences, samples more, 16 bit, big endian",
            Kind {
                bits: 16,
                big_endian: true,
                more: 3,
                ..another
            },
        ),
        (
            "tiles, differences, alpha and more",
            Kind {
                more: 1,
                differences: true,
                ..clear
            },
        ),
        (
            "tiles, planes, a sample more",
            Kind {
                planar: true,
                ..another
            },
        ),
    ];
    let mut wrong = Vec::new();
    for (name, kind) in kinds {
        let path = put(dir.path(), "a.tif", &tiff_of(kind, false));
        let read = || assert_reads(&mut reader, &path, kind, name, 0);
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(read)).is_err() {
            wrong.push(name);
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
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

/// A page with a margin of one colour, in tiles that go past its edges.
#[test]
fn a_flat_tile_of_lzw_is_read_past_the_edge() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(Some(lib), &dir.path().join("cache"));
    let lzw = |bits, photometric, channels| Kind {
        compression: 5,
        bits,
        photometric,
        channels,
        ..PLAIN
    };
    for kind in [
        lzw(8, 2, 3),
        lzw(16, 2, 3),
        lzw(8, 1, 1),
        lzw(8, 0, 1),
        lzw(1, 0, 1),
        lzw(1, 1, 1),
    ] {
        let mut bytes = tiff_of(kind, false);
        let row = (32 * kind.channels * usize::from(kind.bits)).div_ceil(8);
        let flat = weezl::encode::Encoder::with_tiff_size_switch(weezl::BitOrder::Msb, 8)
            .encode(&vec![255; row * 32])
            .unwrap();
        // Every tile is this one.
        let at = bytes.len() as u32;
        bytes.extend(&flat);
        for (tag, value) in [(324, at), (325, flat.len() as u32)] {
            let entry = entry(&mut bytes, tag);
            let count = u32::from_le_bytes(entry[4..8].try_into().unwrap()) as usize;
            let list = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
            for one in bytes[list..list + count * 4].as_chunks_mut::<4>().0 {
                *one = value.to_le_bytes();
            }
        }
        let path = put(dir.path(), "a.tif", &bytes);
        let name = format!("{} bits of {}", kind.bits, kind.photometric);
        let got = reader
            .read(&path, &running())
            .unwrap_or_else(|why| panic!("{name}: {why:?}"));
        let wanted = if kind.photometric == 0 { 0 } else { 255 };
        for (x, y) in [(0, 0), (WIDTH - 1, 0), (50, 40), (WIDTH - 1, HEIGHT - 1)] {
            assert_eq!(seen(&got, x, y), [wanted, wanted, wanted, 255], "{name}");
        }
        // One that is really cut is still not whole.
        let list = u32::from_le_bytes(entry(&mut bytes, 325)[8..12].try_into().unwrap()) as usize;
        bytes[list..list + 4].copy_from_slice(&(flat.len() as u32 / 2).to_le_bytes());
        let why = refusal(&mut reader, dir.path(), &bytes);
        assert!(matches!(why, Refusal::Unreadable(_)), "{name}: {why:?}");
    }
}

/// The entry of `tag` in the directory of a little-endian TIFF.
fn entry(tiff: &mut [u8], tag: u16) -> &mut [u8] {
    let directory = u32::from_le_bytes(tiff[4..8].try_into().unwrap()) as usize;
    let entries = tiff[directory + 2..].as_chunks_mut::<12>().0;
    entries
        .iter_mut()
        .find(|e| e[..2] == tag.to_le_bytes())
        .unwrap()
}

fn refusal(reader: &mut PictureReader, dir: &Path, bytes: &[u8]) -> Refusal {
    let path = put(dir, "a.tif", bytes);
    match reader.read(&path, &running()).map(|p| p.format) {
        Err(Failure::Refused(why)) => why,
        got => panic!("{got:?}"),
    }
}

/// One that made room for what the file says would end the whole program.
#[test]
fn a_tiff_that_lies_about_its_sizes_takes_no_memory_for_them() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(Some(lib), &dir.path().join("cache"));
    let ycc = Kind {
        photometric: 6,
        ..JPEG
    };
    let lying = |tag, count: u32| {
        let mut bytes = tiff_of(ycc, true);
        entry(&mut bytes, tag)[4..8].copy_from_slice(&count.to_le_bytes());
        bytes
    };
    for tag in [529, 532, 258, 324, 325, 347, 530] {
        for count in [u32::MAX, 0x1000_0000, 0x10_0000] {
            let why = refusal(&mut reader, dir.path(), &lying(tag, count));
            assert!(
                matches!(why, Refusal::Unreadable(_)),
                "{tag} {count}: {why:?}"
            );
        }
    }
    // A pixel of 65,535 samples, all of 8 bits, in tiles as wide as they may be.
    let mut wide = tiff_of(PLAIN, false);
    entry(&mut wide, 277)[8..10].copy_from_slice(&u16::MAX.to_le_bytes());
    let bits = entry(&mut wide, 258);
    bits[4..8].copy_from_slice(&1u32.to_le_bytes());
    bits[8..12].copy_from_slice(&8u32.to_le_bytes());
    let mut extra = tiff_of(Kind { more: 9, ..PLAIN }, false);
    entry(&mut extra, 322)[8..10].copy_from_slice(&64u16.to_le_bytes());
    for bytes in [wide, extra, tiff_of(Kind { more: 9, ..PLAIN }, false)] {
        refusal(&mut reader, dir.path(), &bytes);
    }
    // Nothing divided by zero is a weight.
    let mut nothing = tiff_of(ycc, true);
    let at = u32::from_le_bytes(entry(&mut nothing, 529)[8..12].try_into().unwrap()) as usize;
    nothing[at + 4..at + 8].fill(0);
    let why = refusal(&mut reader, dir.path(), &nothing);
    assert!(matches!(why, Refusal::Unsupported(_)), "{why:?}");
}

#[test]
fn a_jpeg_that_is_not_of_the_size_of_its_part_is_refused() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(Some(lib), &dir.path().join("cache"));
    let strips = Kind {
        tiles: false,
        ..JPEG
    };
    // One strip, of 16 rows as `said` in the directory and as `real` in the JPEG.
    let one_strip = |said: usize, real: (usize, usize)| {
        let mut bytes = tiff_of(strips, false);
        let samples = vec![90; real.0 * real.1 * 3];
        let jpeg = jpeg_of(&samples, real.0, real.1, 3, false);
        let at = bytes.len() as u32;
        for (tag, value) in [
            (256, said as u32),
            (257, 16),
            (273, at),
            (279, jpeg.len() as u32),
        ] {
            let entry = entry(&mut bytes, tag);
            entry[2..4].copy_from_slice(&4u16.to_le_bytes());
            entry[4..8].copy_from_slice(&1u32.to_le_bytes());
            entry[8..12].copy_from_slice(&value.to_le_bytes());
        }
        bytes.extend(jpeg);
        bytes
    };
    let path = put(dir.path(), "a.tif", &one_strip(300, (300, 16)));
    assert!(reader.read(&path, &running()).is_ok());
    for (name, bytes) in [
        (
            "wider than the decoder takes",
            one_strip(16_400, (16_400, 16)),
        ),
        ("narrower than the strip", one_strip(300, (200, 16))),
        ("wider than the strip", one_strip(300, (400, 16))),
        ("higher than the strip", one_strip(300, (300, 2000))),
    ] {
        let why = refusal(&mut reader, dir.path(), &bytes);
        assert!(matches!(why, Refusal::Unsupported(_)), "{name}: {why:?}");
    }
}

/// A tile is whole however little of the picture it holds; the last strip may be short.
#[test]
fn a_jpeg_tile_larger_than_the_picture_is_read() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(Some(lib), &dir.path().join("cache"));
    let mut wrong = Vec::new();
    for size in [(100, 70), (70, 100), (1000, 130), (130, 1000)] {
        for (tiles, photometric, halved) in [
            (true, 2, false),
            (true, 6, false),
            (true, 6, true),
            (false, 6, false),
            (false, 6, true),
        ] {
            let kind = Kind {
                size,
                side: 256,
                tiles,
                photometric,
                halved,
                ..JPEG
            };
            let name = format!("{size:?}, tiles {tiles}, {photometric}, halved {halved}");
            let path = put(dir.path(), "a.tif", &tiff_of(kind, true));
            let read = || assert_reads(&mut reader, &path, kind, &name, 6);
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(read)).is_err() {
                wrong.push(name);
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    // The decoder makes room for the whole tile, and nobody has one like this.
    let mut huge = tiff_of(JPEG, false);
    for tag in [322, 323] {
        entry(&mut huge, tag)[8..10].copy_from_slice(&16_000u16.to_le_bytes());
    }
    let jpeg = jpeg_of(&vec![90; 16 * 16 * 3], 16, 16, 3, false);
    let frame = jpeg.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap();
    let mut lying = jpeg.clone();
    lying[frame + 5..frame + 9].copy_from_slice(&[0x3E, 0x80, 0x3E, 0x80]);
    let at = huge.len() as u32;
    huge.extend(&lying);
    for (tag, value) in [(324, at), (325, lying.len() as u32)] {
        let entry = entry(&mut huge, tag);
        entry[4..8].copy_from_slice(&1u32.to_le_bytes());
        entry[8..12].copy_from_slice(&value.to_le_bytes());
    }
    let why = refusal(&mut reader, dir.path(), &huge);
    assert!(matches!(why, Refusal::Unsupported(_)), "{why:?}");
}

/// What is refused in any other packing is refused in LZW, and not read as something else.
#[test]
fn lzw_that_does_not_hold_a_sample_for_each_pixel_is_refused() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(Some(lib), &dir.path().join("cache"));
    let ycc = Kind {
        photometric: 6,
        compression: 5,
        ..PLAIN
    };
    let path = put(dir.path(), "a.tif", &tiff_of(ycc, false));
    assert_reads(&mut reader, &path, ycc, "4:4:4", 2);
    let bits = Kind {
        photometric: 1,
        channels: 1,
        bits: 1,
        side: 20,
        ..ycc
    };
    let path = put(dir.path(), "a.tif", &tiff_of(bits, false));
    assert_reads(&mut reader, &path, bits, "rows that end inside a byte", 0);
    let sampled = |across: u16, down: u16| {
        let mut bytes = tiff_of(ycc, false);
        let value = [across.to_le_bytes(), down.to_le_bytes()].concat();
        entry(&mut bytes, 530)[8..12].copy_from_slice(&value);
        bytes
    };
    let mut unsaid = tiff_of(ycc, false);
    entry(&mut unsaid, 530)[..2].copy_from_slice(&531u16.to_le_bytes());
    let grey_white = Kind {
        photometric: 0,
        channels: 2,
        extra: Some(2),
        ..ycc
    };
    let mut wrong = Vec::new();
    for (name, bytes) in [
        ("4:2:0", sampled(2, 2)),
        ("4:2:2", sampled(2, 1)),
        ("4:4:0", sampled(1, 2)),
        ("4:2:0 as nothing is said", unsaid),
        ("white is zero, with alpha", tiff_of(grey_white, false)),
    ] {
        let path = put(dir.path(), "a.tif", &bytes);
        let got = reader.read(&path, &running()).map(|p| p.format);
        if !matches!(got, Err(Failure::Refused(Refusal::Unsupported(_)))) {
            wrong.push((name, got));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn an_lzw_tile_costs_what_it_holds_and_not_what_it_says() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(Some(lib), &dir.path().join("cache"));
    let many = Kind {
        compression: 5,
        size: (1024, 1024),
        side: 16,
        ..PLAIN
    };
    let honest = tiff_of(many, false);
    let mut lying = honest.clone();
    let list = u32::from_le_bytes(entry(&mut lying, 325)[8..12].try_into().unwrap()) as usize;
    lying.resize(8 << 20, 0);
    for one in lying[list..list + 4096 * 4].as_chunks_mut::<4>().0 {
        *one = (4u32 << 20).to_le_bytes();
    }
    let mut seconds = |bytes: &[u8]| {
        let path = put(dir.path(), "a.tif", bytes);
        let started = std::time::Instant::now();
        assert!(reader.read(&path, &running()).is_ok());
        let took = started.elapsed().as_secs_f64();
        assert_reads(&mut reader, &path, many, "many", 0);
        took
    };
    let (honest, lying) = (seconds(&honest), seconds(&lying));
    println!("{honest} s, and {lying} s with lengths that lie");
    assert!(lying < honest * 3.0 + 0.5, "{lying} for {honest}");
}

/// The longest that a stream of LZW gets: samples of noise, and a table begun again at each one.
#[test]
fn a_tile_that_lzw_makes_larger_is_not_cut() {
    let Some(lib) = libmpv() else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(Some(lib), &dir.path().join("cache"));
    let kind = Kind {
        compression: 5,
        size: (256, 256),
        side: 256,
        ..PLAIN
    };
    let mut state = 7u32;
    let noise: Vec<u8> = (0..256 * 256 * 3)
        .map(|_| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 16) as u8
        })
        .collect();
    let usual = weezl::encode::Encoder::with_tiff_size_switch(weezl::BitOrder::Msb, 8)
        .encode(&noise)
        .unwrap();
    assert!(usual.len() > noise.len());
    // Codes of 9 bits: 256 begins the table again, 257 ends.
    let (mut again, mut held, mut bits) = (Vec::new(), 0u32, 0);
    for code in noise
        .iter()
        .flat_map(|v| [256, u32::from(*v)])
        .chain([257, 0])
    {
        held = held << 9 | code;
        bits += 9;
        while bits >= 8 {
            bits -= 8;
            again.push((held >> bits) as u8);
        }
        held &= (1 << bits) - 1;
    }
    for (name, packed) in [("noise", usual), ("a table for each", again)] {
        let mut bytes = tiff_of(kind, false);
        let at = bytes.len() as u32;
        entry(&mut bytes, 324)[8..12].copy_from_slice(&at.to_le_bytes());
        entry(&mut bytes, 325)[8..12].copy_from_slice(&(packed.len() as u32).to_le_bytes());
        bytes.extend(&packed);
        let path = put(dir.path(), "a.tif", &bytes);
        let got = reader
            .read(&path, &running())
            .unwrap_or_else(|why| panic!("{name}: {why:?}"));
        let Samples::Eight(got) = got.pixels.samples() else {
            panic!("{name}")
        };
        assert!(got[..] == noise[..], "{name}");
    }
}
