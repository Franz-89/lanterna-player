use std::io::{Cursor, Write};
use std::path::Path;

use flate2::Compression;
use flate2::write::ZlibEncoder;

use super::blocks::{Blocks, Data, read_blocks};
use super::exif::{Parsed, Root, parse};
use super::io::{Budget, MAX_ITEMS};
use super::*;

// ---- builders -------------------------------------------------------------------------------

enum Val {
    Raw(Vec<u8>),
    /// Points to the IFD of that index.
    Ifd(usize),
    /// Writes this offset in the entry whatever the data is.
    Offset(u32),
}

struct E {
    tag: u16,
    kind: u16,
    count: u32,
    val: Val,
}

#[derive(Clone, Copy)]
struct En(bool);

impl En {
    fn u16(self, v: u16) -> [u8; 2] {
        if self.0 {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    }
    fn u32(self, v: u32) -> [u8; 4] {
        if self.0 {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    }
    fn ascii(self, tag: u16, s: &str) -> E {
        let mut d = s.as_bytes().to_vec();
        d.push(0);
        E {
            tag,
            kind: 2,
            count: d.len() as u32,
            val: Val::Raw(d),
        }
    }
    fn short(self, tag: u16, v: u16) -> E {
        E {
            tag,
            kind: 3,
            count: 1,
            val: Val::Raw(self.u16(v).to_vec()),
        }
    }
    fn rationals(self, tag: u16, v: &[(u32, u32)]) -> E {
        let d = v
            .iter()
            .flat_map(|(n, d)| [self.u32(*n), self.u32(*d)])
            .flatten()
            .collect();
        E {
            tag,
            kind: 5,
            count: v.len() as u32,
            val: Val::Raw(d),
        }
    }
}

fn ptr(tag: u16, ifd: usize) -> E {
    E {
        tag,
        kind: 4,
        count: 1,
        val: Val::Ifd(ifd),
    }
}

/// A TIFF payload made of the IFDs in order, the first one being IFD0.
fn build_tiff(big: bool, ifds: &[Vec<E>]) -> Vec<u8> {
    let en = En(big);
    let mut offsets = Vec::new();
    let mut pos = 8u32;
    for ifd in ifds {
        offsets.push(pos);
        pos += 2 + 12 * ifd.len() as u32 + 4;
    }
    let data_start = pos;
    let mut out = Vec::new();
    out.extend_from_slice(if big { b"MM" } else { b"II" });
    out.extend_from_slice(&en.u16(42));
    out.extend_from_slice(&en.u32(8));
    let mut data: Vec<u8> = Vec::new();
    for ifd in ifds {
        out.extend_from_slice(&en.u16(ifd.len() as u16));
        for e in ifd {
            out.extend_from_slice(&en.u16(e.tag));
            out.extend_from_slice(&en.u16(e.kind));
            out.extend_from_slice(&en.u32(e.count));
            match &e.val {
                Val::Ifd(i) => out.extend_from_slice(&en.u32(offsets[*i])),
                Val::Offset(o) => out.extend_from_slice(&en.u32(*o)),
                Val::Raw(d) if d.len() <= 4 => {
                    out.extend_from_slice(d);
                    out.extend_from_slice(&[0, 0, 0, 0][..4 - d.len()]);
                }
                Val::Raw(d) => {
                    out.extend_from_slice(&en.u32(data_start + data.len() as u32));
                    data.extend_from_slice(d);
                }
            }
        }
        out.extend_from_slice(&en.u32(0));
    }
    out.extend_from_slice(&data);
    out
}

fn exif_entries(en: En) -> Vec<E> {
    vec![
        en.rationals(0x829A, &[(1, 250)]),
        en.rationals(0x829D, &[(28, 10)]),
        en.short(0x8827, 200),
        en.ascii(0x9003, "2026:12:21 14:05:09"),
        en.ascii(0x9011, "+01:00"),
        en.rationals(0x920A, &[(35, 1)]),
        en.short(0xA405, 52),
        en.ascii(0xA434, "RF24-70mm F2.8 L IS USM"),
    ]
}

fn gps_entries(en: En) -> Vec<E> {
    vec![
        en.ascii(1, "N"),
        en.rationals(2, &[(45, 1), (30, 1), (0, 1)]),
        en.ascii(3, "E"),
        en.rationals(4, &[(9, 1), (10, 1), (0, 1)]),
    ]
}

fn full_tiff(big: bool) -> Vec<u8> {
    let en = En(big);
    build_tiff(
        big,
        &[
            vec![
                en.ascii(0x010F, "Canon"),
                en.ascii(0x0110, "Canon EOS R5"),
                en.ascii(0x0132, "2026:12:21 14:05:10"),
                ptr(0x8769, 1),
                ptr(0x8825, 2),
            ],
            exif_entries(en),
            gps_entries(en),
        ],
    )
}

fn expected_exif() -> Exif {
    Exif {
        make: Some("Canon".into()),
        model: Some("Canon EOS R5".into()),
        lens: Some("RF24-70mm F2.8 L IS USM".into()),
        taken: Some(Taken {
            year: 2026,
            month: 12,
            day: 21,
            hour: 14,
            minute: 5,
            second: 9,
            offset_minutes: Some(60),
        }),
        exposure_secs: Some((1, 250)),
        f_number: Some(2.8),
        iso: Some(200),
        focal_mm: Some(35.0),
        focal_35mm: Some(52),
        has_gps: true,
    }
}

fn parse_bytes(bytes: &[u8], root: Root) -> Option<Parsed> {
    let len = bytes.len() as u64;
    parse(&mut Cursor::new(bytes), &mut Budget::new(len), 0, len, root)
}

fn exif_of(bytes: &[u8]) -> Exif {
    parse_bytes(bytes, Root::Tiff).expect("a TIFF").exif
}

fn bx(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut v = ((payload.len() + 8) as u32).to_be_bytes().to_vec();
    v.extend_from_slice(kind);
    v.extend_from_slice(payload);
    v
}

fn full_box(kind: &[u8; 4], version: u8, payload: &[u8]) -> Vec<u8> {
    let mut body = vec![version, 0, 0, 0];
    body.extend_from_slice(payload);
    bx(kind, &body)
}

fn jpeg(segments: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let mut v = vec![0xFF, 0xD8];
    for (marker, payload) in segments {
        v.extend_from_slice(&[0xFF, *marker]);
        v.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
        v.extend_from_slice(payload);
    }
    v.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x02, 0x12, 0x34, 0xFF, 0xD9]);
    v
}

fn app1(header: &[u8], rest: &[u8]) -> (u8, Vec<u8>) {
    (0xE1, [header, rest].concat())
}

const XMP_HEADER: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const EXT_HEADER: &[u8] = b"http://ns.adobe.com/xmp/extension/\0";
const GUID: &[u8] = b"0123456789ABCDEF0123456789ABCDEF";

fn extension(total: u32, offset: u32, data: &[u8]) -> (u8, Vec<u8>) {
    let mut rest = GUID.to_vec();
    rest.extend_from_slice(&total.to_be_bytes());
    rest.extend_from_slice(&offset.to_be_bytes());
    rest.extend_from_slice(data);
    app1(EXT_HEADER, &rest)
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut v = (data.len() as u32).to_be_bytes().to_vec();
    v.extend_from_slice(kind);
    v.extend_from_slice(data);
    v.extend_from_slice(&[0, 0, 0, 0]);
    v
}

fn png(chunks: &[Vec<u8>]) -> Vec<u8> {
    let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
    v.extend_from_slice(&png_chunk(
        b"IHDR",
        &[0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0],
    ));
    chunks.iter().for_each(|c| v.extend_from_slice(c));
    v.extend_from_slice(&png_chunk(b"IEND", &[]));
    v
}

fn xmp_itxt(compressed: bool, text: &[u8]) -> Vec<u8> {
    let mut data = b"XML:com.adobe.xmp\0".to_vec();
    data.extend_from_slice(&[u8::from(compressed), 0]);
    data.extend_from_slice(b"\0\0");
    if compressed {
        let mut z = ZlibEncoder::new(Vec::new(), Compression::fast());
        z.write_all(text).unwrap();
        data.extend_from_slice(&z.finish().unwrap());
    } else {
        data.extend_from_slice(text);
    }
    png_chunk(b"iTXt", &data)
}

fn riff_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut v = kind.to_vec();
    v.extend_from_slice(&(data.len() as u32).to_le_bytes());
    v.extend_from_slice(data);
    if data.len() % 2 == 1 {
        v.push(0);
    }
    v
}

fn webp(chunks: &[Vec<u8>]) -> Vec<u8> {
    let body: Vec<u8> = chunks.concat();
    let mut v = b"RIFF".to_vec();
    v.extend_from_slice(&((body.len() + 4) as u32).to_le_bytes());
    v.extend_from_slice(b"WEBP");
    v.extend_from_slice(&body);
    v
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn blocks_of(bytes: &[u8]) -> Blocks {
    let len = bytes.len() as u64;
    read_blocks(&mut Cursor::new(bytes), &mut Budget::new(len))
}

fn bytes_of(block: &super::blocks::ExifBlock) -> &[u8] {
    match &block.data {
        Data::Bytes(b) => b,
        Data::File { .. } => panic!("a block read into memory"),
    }
}

// ---- the TIFF reader --------------------------------------------------------------------------

#[test]
fn reads_every_field_in_both_byte_orders() {
    for big in [false, true] {
        assert_eq!(
            exif_of(&full_tiff(big)),
            expected_exif(),
            "big endian: {big}"
        );
    }
}

#[test]
fn a_leading_exif_header_is_skipped() {
    let mut bytes = b"Exif\0\0".to_vec();
    bytes.extend_from_slice(&full_tiff(false));
    assert_eq!(exif_of(&bytes), expected_exif());
}

#[test]
fn the_date_falls_back_and_is_checked() {
    let taken = |mut ifd0: Vec<E>, exif: Vec<E>| {
        ifd0.push(ptr(0x8769, 1));
        exif_of(&build_tiff(false, &[ifd0, exif])).taken
    };
    let en = En(false);
    // Original first, then digitized, then the plain date time.
    let t = taken(
        vec![en.ascii(0x0132, "2020:01:02 03:04:05")],
        vec![
            en.ascii(0x9004, "2021:02:03 04:05:06"),
            en.ascii(0x9003, "2022:03:04 05:06:07"),
        ],
    );
    assert_eq!(t.map(|t| t.year), Some(2022));
    let t = taken(
        vec![en.ascii(0x0132, "2020:01:02 03:04:05")],
        vec![
            en.ascii(0x9003, "0000:00:00 00:00:00"),
            en.ascii(0x9004, "2021:02:03 04:05:06"),
        ],
    );
    assert_eq!(t.map(|t| t.year), Some(2021));
    let t = taken(
        vec![en.ascii(0x0132, "2020:01:02 03:04:05")],
        vec![en.ascii(0x9003, "garbage")],
    );
    assert_eq!(t.map(|t| t.year), Some(2020));
    // Invalid calendar and clock values are no date.
    for bad in [
        "2025:02:29 10:00:00",
        "2026:13:01 10:00:00",
        "2026:12:32 10:00:00",
        "2026:12:21 24:00:00",
        "2026:12:21 10:60:00",
        "2026:12:21 10:00:61",
        "2026-12-21",
        "",
    ] {
        assert_eq!(taken(vec![en.ascii(0x0132, bad)], vec![]), None, "{bad}");
    }
    let leap = taken(vec![en.ascii(0x0132, "2024:02:29 23:59:59")], vec![]).unwrap();
    assert_eq!((leap.month, leap.day, leap.offset_minutes), (2, 29, None));
    // An impossible offset is dropped and the date stays.
    let t = taken(
        vec![],
        vec![
            en.ascii(0x9003, "2026:12:21 10:00:00"),
            en.ascii(0x9011, "+25:00"),
        ],
    )
    .unwrap();
    assert_eq!(t.offset_minutes, None);
}

#[test]
fn text_is_cleaned_and_capped() {
    let en = En(false);
    let long = "x".repeat(300);
    let exif = exif_of(&build_tiff(
        false,
        &[vec![
            en.ascii(0x010F, "  Maker\u{7}\u{1b}name \t "),
            en.ascii(0x0110, &long),
        ]],
    ));
    assert_eq!(exif.make.as_deref(), Some("Makername"));
    assert_eq!(exif.model.map(|m| m.chars().count()), Some(200));
    let nul = E {
        tag: 0x010F,
        kind: 2,
        count: 8,
        val: Val::Raw(b"Ab\0junk\0".to_vec()),
    };
    assert_eq!(
        exif_of(&build_tiff(false, &[vec![nul]])).make.as_deref(),
        Some("Ab")
    );
    assert_eq!(
        exif_of(&build_tiff(false, &[vec![En(false).ascii(0x010F, "   ")]])).make,
        None
    );
}

#[test]
fn a_location_needs_both_latitude_and_longitude_and_a_place() {
    let en = En(false);
    let gps =
        |entries: Vec<E>| exif_of(&build_tiff(false, &[vec![ptr(0x8825, 1)], entries])).has_gps;
    assert!(gps(gps_entries(en)));
    assert!(!gps(vec![en.rationals(2, &[(45, 1), (30, 1), (0, 1)])]));
    assert!(!gps(vec![en.rationals(4, &[(9, 1), (10, 1), (0, 1)])]));
    let zeros = [(0, 1), (0, 1), (0, 1)];
    assert!(!gps(vec![en.rationals(2, &zeros), en.rationals(4, &zeros)]));
    // A zero denominator is no number.
    let broken = [(1, 0), (0, 1), (0, 1)];
    assert!(!gps(vec![
        en.rationals(2, &broken),
        en.rationals(4, &broken)
    ]));
}

#[test]
fn iso_65535_falls_back_to_the_extended_tag() {
    let en = En(false);
    let long = E {
        tag: 0x8833,
        kind: 4,
        count: 1,
        val: Val::Raw(En(false).u32(51_200).to_vec()),
    };
    let exif = exif_of(&build_tiff(
        false,
        &[vec![ptr(0x8769, 1)], vec![en.short(0x8827, 65_535), long]],
    ));
    assert_eq!(exif.iso, Some(51_200));
}

#[test]
fn a_cr3_style_alone_ifd_is_read_in_its_role() {
    let en = En(false);
    let exif = parse_bytes(&build_tiff(false, &[exif_entries(en)]), Root::Exif)
        .unwrap()
        .exif;
    assert_eq!(exif.iso, Some(200));
    assert!(!exif.has_gps);
    let gps = parse_bytes(&build_tiff(false, &[gps_entries(en)]), Root::Gps)
        .unwrap()
        .exif;
    assert!(gps.has_gps);
    // IFD0 alone does not follow its pointers.
    let alone = build_tiff(false, &[vec![ptr(0x8769, 1)], exif_entries(en)]);
    assert_eq!(parse_bytes(&alone, Root::Ifd0).unwrap().exif.iso, None);
    assert_eq!(parse_bytes(&alone, Root::Tiff).unwrap().exif.iso, Some(200));
}

#[test]
fn damaged_tiff_never_panics_and_gives_what_it_can() {
    let full = full_tiff(false);
    for cut in 0..full.len() {
        let _ = parse_bytes(&full[..cut], Root::Tiff);
    }
    let en = En(false);
    // A pointer back to IFD0 and one to itself: no loop.
    let looped = build_tiff(
        false,
        &[vec![
            en.ascii(0x010F, "Loop"),
            ptr(0x8769, 0),
            ptr(0x8825, 0),
        ]],
    );
    assert_eq!(exif_of(&looped).make.as_deref(), Some("Loop"));
    let self_pointing = build_tiff(
        false,
        &[
            vec![en.ascii(0x010F, "Me"), ptr(0x8769, 1)],
            vec![ptr(0x8769, 1)],
        ],
    );
    assert_eq!(exif_of(&self_pointing).make.as_deref(), Some("Me"));
    // A count of four billion, an offset outside the file, an IFD far away.
    let huge = E {
        tag: 0x010F,
        kind: 2,
        count: u32::MAX,
        val: Val::Raw(vec![0; 8]),
    };
    assert_eq!(exif_of(&build_tiff(false, &[vec![huge]])).make, None);
    let outside = E {
        tag: 0x010F,
        kind: 2,
        count: 10,
        val: Val::Offset(0xFFFF_FF00),
    };
    let model = en.ascii(0x0110, "Kept");
    assert_eq!(
        exif_of(&build_tiff(false, &[vec![outside, model]]))
            .model
            .as_deref(),
        Some("Kept")
    );
    let mut far = full_tiff(false);
    far[4..8].copy_from_slice(&0xFFFF_FFF0u32.to_le_bytes());
    assert!(parse_bytes(&far, Root::Tiff).is_none());
    // 65535 entries announced in a file that holds two.
    let mut many = build_tiff(false, &[vec![en.ascii(0x010F, "A"), en.ascii(0x0110, "B")]]);
    many[8..10].copy_from_slice(&65_535u16.to_le_bytes());
    assert_eq!(exif_of(&many).make.as_deref(), Some("A"));
    // Not a TIFF at all, or the BigTIFF number.
    assert!(parse_bytes(b"XX\x2a\0\x08\0\0\0\0\0", Root::Tiff).is_none());
    assert!(parse_bytes(b"II\x2b\0\x08\0\0\0\0\0", Root::Tiff).is_none());
}

// ---- the containers -------------------------------------------------------------------------

#[test]
fn jpeg_gives_exif_xmp_and_joined_extended_xmp() {
    let tiff = full_tiff(true);
    let bytes = jpeg(&[
        (0xE0, b"JFIF\0".to_vec()),
        app1(b"Exif\0\0", &tiff),
        app1(XMP_HEADER, b"<main/>"),
        // Out of order, and with an unrelated APP1 between them.
        extension(10, 6, b"BBBB"),
        app1(b"other\0", b"junk"),
        extension(10, 0, b"AAAAAA"),
    ]);
    let found = blocks_of(&bytes);
    assert_eq!(found.exif.len(), 1);
    assert_eq!(bytes_of(&found.exif[0]), tiff.as_slice());
    assert_eq!(found.xmp, vec![b"<main/>".to_vec(), b"AAAAAABBBB".to_vec()]);
    let dir = tempfile::tempdir().unwrap();
    let meta = read(&write(dir.path(), "a.jpg", &bytes));
    assert_eq!(meta.exif, expected_exif());
    assert_eq!(
        meta.xmp,
        vec!["<main/>".to_owned(), "AAAAAABBBB".to_owned()]
    );
}

#[test]
fn extended_xmp_with_a_hole_or_a_wrong_length_is_dropped() {
    let hole = jpeg(&[
        app1(XMP_HEADER, b"<main/>"),
        extension(12, 0, b"AAAAAA"),
        extension(12, 8, b"BBBB"),
    ]);
    assert_eq!(blocks_of(&hole).xmp, vec![b"<main/>".to_vec()]);
    let short = jpeg(&[extension(12, 0, b"AAAAAA")]);
    assert!(blocks_of(&short).xmp.is_empty());
    let long = jpeg(&[extension(4, 0, b"AAAAAA")]);
    assert!(blocks_of(&long).xmp.is_empty());
    let disagree = jpeg(&[extension(6, 0, b"AAAAAA"), extension(7, 6, b"B")]);
    assert!(blocks_of(&disagree).xmp.is_empty());
    let huge = jpeg(&[extension(u32::MAX, 0, b"AAAAAA")]);
    assert!(blocks_of(&huge).xmp.is_empty());
}

#[test]
fn jpeg_stops_at_the_scan_and_survives_damage() {
    let tiff = full_tiff(false);
    let mut bytes = jpeg(&[app1(b"Exif\0\0", &tiff)]);
    // An APP1 after the scan is not read.
    bytes.extend_from_slice(&[0xFF, 0xE1, 0x00, 0x0A]);
    bytes.extend_from_slice(b"Exif\0\0abcd");
    assert_eq!(blocks_of(&bytes).exif.len(), 1);
    for cut in 0..bytes.len() {
        let _ = blocks_of(&bytes[..cut]);
    }
    // A segment length that passes the end of the file, and one of 0.
    let mut long = vec![0xFF, 0xD8, 0xFF, 0xE1, 0xFF, 0xFF];
    long.extend_from_slice(b"Exif\0\0");
    assert!(blocks_of(&long).exif.is_empty());
    assert!(
        blocks_of(&[0xFF, 0xD8, 0xFF, 0xE1, 0x00, 0x00, 1, 2, 3])
            .exif
            .is_empty()
    );
}

#[test]
fn png_gives_exif_and_plain_or_deflated_xmp() {
    let tiff = full_tiff(false);
    let text = png_chunk(b"tEXt", b"Comment\0hello");
    let bytes = png(&[
        text,
        xmp_itxt(false, b"<plain/>"),
        xmp_itxt(true, b"<deflated/>"),
        png_chunk(b"IDAT", &[1, 2, 3]),
        png_chunk(b"eXIf", &tiff),
    ]);
    let found = blocks_of(&bytes);
    assert_eq!(bytes_of(&found.exif[0]), tiff.as_slice());
    assert_eq!(
        found.xmp,
        vec![b"<plain/>".to_vec(), b"<deflated/>".to_vec()]
    );
}

#[test]
fn png_inflation_is_capped_and_chunks_are_counted() {
    // 20 MiB of zeros deflate to a few KiB: the output cap stops it.
    let bomb = xmp_itxt(true, &vec![0u8; 20 * 1024 * 1024]);
    assert!(blocks_of(&png(&[bomb])).xmp.is_empty());
    // More chunks than the limit: the eXIf after them is never reached.
    let mut chunks: Vec<Vec<u8>> = (0..MAX_ITEMS + 10)
        .map(|_| png_chunk(b"tEXt", b""))
        .collect();
    chunks.push(png_chunk(b"eXIf", &full_tiff(false)));
    assert!(blocks_of(&png(&chunks)).exif.is_empty());
    // A chunk longer than the file.
    let mut lie = png(&[]);
    lie.truncate(lie.len() - 12);
    lie.extend_from_slice(&[0x7F, 0xFF, 0xFF, 0xFF]);
    lie.extend_from_slice(b"eXIf");
    assert!(blocks_of(&lie).exif.is_empty());
}

#[test]
fn png_metadata_after_many_picture_data_chunks_is_found() {
    let tiff = full_tiff(false);
    let mut chunks: Vec<Vec<u8>> = (0..MAX_ITEMS + 10)
        .map(|_| png_chunk(b"IDAT", &[0; 8]))
        .collect();
    chunks.push(png_chunk(b"eXIf", &tiff));
    assert_eq!(
        bytes_of(&blocks_of(&png(&chunks)).exif[0]),
        tiff.as_slice()
    );
}

#[test]
fn webp_gives_exif_and_xmp_with_padding() {
    let tiff = full_tiff(false);
    let mut with_header = b"Exif\0\0".to_vec();
    with_header.extend_from_slice(&tiff);
    // An odd length makes a pad byte; the next chunk must still be found.
    let bytes = webp(&[
        riff_chunk(b"VP8 ", b"abc"),
        riff_chunk(b"EXIF", &with_header),
        riff_chunk(b"XMP ", b"<webp/>"),
    ]);
    let found = blocks_of(&bytes);
    assert_eq!(found.xmp, vec![b"<webp/>".to_vec()]);
    // The header is kept in the block and skipped by the reader.
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        read(&write(dir.path(), "a.webp", &bytes)).exif,
        expected_exif()
    );
}

/// A HEIF file with an Exif item, an XMP `mime` item and an image item that has no data.
fn heif(tiff: &[u8], xmp: &[u8], in_idat: bool, v3: bool) -> Vec<u8> {
    let ftyp = bx(b"ftyp", b"heic\0\0\0\0mif1heic");
    let exif_item = [&[0u8, 0, 0, 0][..], tiff].concat();
    let infe = |id: u32, kind: &[u8; 4], extra: &[u8]| {
        let mut p = if v3 {
            id.to_be_bytes().to_vec()
        } else {
            (id as u16).to_be_bytes().to_vec()
        };
        p.extend_from_slice(&[0, 0]);
        p.extend_from_slice(kind);
        p.extend_from_slice(b"\0");
        p.extend_from_slice(extra);
        full_box(b"infe", if v3 { 3 } else { 2 }, &p)
    };
    let mut iinf = 3u16.to_be_bytes().to_vec();
    iinf.extend_from_slice(&infe(1, b"hvc1", b""));
    iinf.extend_from_slice(&infe(2, b"Exif", b""));
    iinf.extend_from_slice(&infe(3, b"mime", b"application/rdf+xml\0"));
    let iinf = full_box(b"iinf", 0, &iinf);
    let meta = |exif_at: u32, xmp_at: u32| {
        let mut iloc = vec![0x44, 0x00];
        iloc.extend_from_slice(&if v3 {
            2u32.to_be_bytes().to_vec()
        } else {
            2u16.to_be_bytes().to_vec()
        });
        for (id, at, len) in [(2u32, exif_at, exif_item.len()), (3, xmp_at, xmp.len())] {
            iloc.extend_from_slice(&if v3 {
                id.to_be_bytes().to_vec()
            } else {
                (id as u16).to_be_bytes().to_vec()
            });
            iloc.extend_from_slice(&u16::from(in_idat).to_be_bytes());
            iloc.extend_from_slice(&[0, 0, 0, 1]);
            iloc.extend_from_slice(&at.to_be_bytes());
            iloc.extend_from_slice(&(len as u32).to_be_bytes());
        }
        let iloc = full_box(b"iloc", if v3 { 2 } else { 1 }, &iloc);
        let mut body = iinf.clone();
        body.extend_from_slice(&iloc);
        if in_idat {
            body.extend_from_slice(&bx(b"idat", &[exif_item.as_slice(), xmp].concat()));
        }
        full_box(b"meta", 0, &body)
    };
    let size = meta(0, 0).len();
    let data_at = (ftyp.len() + size) as u32;
    let mut out = ftyp;
    if in_idat {
        out.extend_from_slice(&meta(0, exif_item.len() as u32));
    } else {
        out.extend_from_slice(&meta(data_at, data_at + exif_item.len() as u32));
        out.extend_from_slice(&exif_item);
        out.extend_from_slice(xmp);
    }
    out
}

#[test]
fn heif_items_are_found_in_the_file_and_in_idat() {
    let tiff = full_tiff(true);
    for (in_idat, v3) in [(false, false), (true, false), (false, true), (true, true)] {
        let bytes = heif(&tiff, b"<heif/>", in_idat, v3);
        let found = blocks_of(&bytes);
        assert_eq!(found.exif.len(), 1, "idat {in_idat} v3 {v3}");
        assert_eq!(
            bytes_of(&found.exif[0]),
            tiff.as_slice(),
            "idat {in_idat} v3 {v3}"
        );
        assert_eq!(
            found.xmp,
            vec![b"<heif/>".to_vec()],
            "idat {in_idat} v3 {v3}"
        );
    }
    let dir = tempfile::tempdir().unwrap();
    let bytes = heif(&tiff, b"<heif/>", false, false);
    assert_eq!(
        read(&write(dir.path(), "a.heic", &bytes)).exif,
        expected_exif()
    );
}

#[test]
fn damaged_heif_gives_nothing_and_does_not_panic() {
    let bytes = heif(&full_tiff(false), b"<heif/>", false, false);
    for cut in 0..bytes.len() {
        let _ = blocks_of(&bytes[..cut]);
    }
    // An item that points outside the file.
    let mut outside = bytes.clone();
    let at = outside.windows(4).position(|w| w == b"iloc").unwrap();
    // After the box type: version and flags, two size bytes, the count, then the first item's id,
    // method, data reference, extent count and offset.
    let offset = at + 4 + 4 + 2 + 2 + 2 + 2 + 2 + 2;
    outside[offset..offset + 4].copy_from_slice(&0xFFFF_FFF0u32.to_be_bytes());
    assert!(blocks_of(&outside).exif.is_empty());
    // A meta box that claims more than the file holds.
    let mut lie = bytes;
    let at = lie.windows(4).position(|w| w == b"meta").unwrap();
    lie[at - 4..at].copy_from_slice(&0x7FFF_FFFFu32.to_be_bytes());
    assert!(blocks_of(&lie).exif.is_empty());
}

#[test]
fn jpeg_xl_boxes_give_exif_and_xml_and_skip_brotli_boxes() {
    let tiff = full_tiff(false);
    let mut bytes = b"\0\0\0\x0cJXL \r\n\x87\n".to_vec();
    bytes.extend_from_slice(&bx(b"ftyp", b"jxl \0\0\0\0jxl "));
    bytes.extend_from_slice(&bx(b"jxlc", &[0xFF, 0x0A, 1, 2, 3]));
    bytes.extend_from_slice(&bx(b"brob", b"Exif compressed"));
    bytes.extend_from_slice(&bx(b"Exif", &[&[0u8, 0, 0, 0][..], &tiff].concat()));
    bytes.extend_from_slice(&bx(b"xml ", b"<jxl/>"));
    let found = blocks_of(&bytes);
    assert_eq!(bytes_of(&found.exif[0]), tiff.as_slice());
    assert_eq!(found.xmp, vec![b"<jxl/>".to_vec()]);
    // The naked codestream has no boxes.
    assert_eq!(
        blocks_of(&[0xFF, 0x0A, 0, 0, 0, 0, 0, 0]),
        Blocks::default()
    );
}

#[test]
fn tiff_files_are_read_in_place_with_their_xmp() {
    let en = En(false);
    let xmp = E {
        tag: 700,
        kind: 1,
        count: 12,
        val: Val::Raw(b"<tiff-xmp/>\n".to_vec()),
    };
    let mut ifd0 = vec![en.ascii(0x010F, "Canon"), ptr(0x8769, 1), xmp];
    ifd0.push(en.ascii(0x0110, "Canon EOS 5D"));
    let tiff = build_tiff(false, &[ifd0, exif_entries(en)]);
    let found = blocks_of(&tiff);
    assert_eq!(found.exif.len(), 1);
    assert_eq!(
        found.exif[0].data,
        Data::File {
            start: 0,
            len: tiff.len() as u64
        }
    );
    let dir = tempfile::tempdir().unwrap();
    let meta = read(&write(dir.path(), "a.tif", &tiff));
    assert_eq!(meta.exif.model.as_deref(), Some("Canon EOS 5D"));
    assert_eq!(meta.exif.iso, Some(200));
    assert_eq!(meta.xmp, vec!["<tiff-xmp/>".to_owned()]);
    // Olympus, Panasonic and big-endian Olympus starts.
    for (name, magic) in [
        ("a.orf", *b"IIRO"),
        ("a.rw2", *b"IIU\0"),
        ("a.orf2", *b"IIRS"),
    ] {
        let mut file = tiff.clone();
        file[..4].copy_from_slice(&magic);
        assert_eq!(
            read(&write(dir.path(), name, &file)).exif.model.as_deref(),
            Some("Canon EOS 5D"),
            "{name}"
        );
    }
    let mut big = build_tiff(true, &[vec![En(true).ascii(0x0110, "BE")]]);
    big[..4].copy_from_slice(b"MMOR");
    assert_eq!(
        read(&write(dir.path(), "b.orf", &big))
            .exif
            .model
            .as_deref(),
        Some("BE")
    );
}

#[test]
fn a_raf_file_gives_the_exif_of_its_jpeg() {
    let tiff = full_tiff(false);
    let inner = jpeg(&[app1(b"Exif\0\0", &tiff)]);
    let mut bytes = b"FUJIFILMCCD-RAW 0201".to_vec();
    bytes.resize(84, 0);
    bytes.extend_from_slice(&160u32.to_be_bytes());
    bytes.extend_from_slice(&(inner.len() as u32).to_be_bytes());
    bytes.resize(160, 0);
    bytes.extend_from_slice(&inner);
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        read(&write(dir.path(), "a.raf", &bytes)).exif,
        expected_exif()
    );
    // A JPEG that is announced past the end of the file.
    bytes[84..88].copy_from_slice(&0xFFFF_0000u32.to_be_bytes());
    assert_eq!(
        read(&write(dir.path(), "b.raf", &bytes)).exif,
        Exif::default()
    );
}

#[test]
fn a_cr3_file_gives_its_ifds_apart_and_its_xmp() {
    const CANON: &[u8] = b"\x85\xc0\xb6\x87\x82\x0f\x11\xe0\x81\x11\xf4\xce\x46\x2b\x6a\x48";
    const XMP: &[u8] = b"\xbe\x7a\xcf\xcb\x97\xa9\x42\xe8\x9c\x71\x99\x94\x91\xe3\xaf\xac";
    let en = En(false);
    let cmt1 = build_tiff(
        false,
        &[vec![
            en.ascii(0x010F, "Canon"),
            en.ascii(0x0110, "Canon EOS R6"),
        ]],
    );
    let cmt2 = build_tiff(false, &[exif_entries(en)]);
    let cmt4 = build_tiff(false, &[gps_entries(en)]);
    let cmts = [
        bx(b"CMT1", &cmt1),
        bx(b"CMT2", &cmt2),
        bx(b"CMT3", b"maker note"),
        bx(b"CMT4", &cmt4),
    ]
    .concat();
    let moov = bx(
        b"moov",
        &[bx(b"mvhd", &[0; 8]), bx(b"uuid", &[CANON, &cmts].concat())].concat(),
    );
    let mut bytes = bx(b"ftyp", b"crx \0\0\0\0crx isom");
    bytes.extend_from_slice(&moov);
    bytes.extend_from_slice(&bx(b"uuid", &[XMP, b"<cr3/>"].concat()));
    bytes.extend_from_slice(&bx(b"mdat", &[0; 32]));
    let found = blocks_of(&bytes);
    let roots: Vec<_> = found.exif.iter().map(|b| b.root).collect();
    assert_eq!(roots, [Root::Ifd0, Root::Exif, Root::Gps]);
    let dir = tempfile::tempdir().unwrap();
    let meta = read(&write(dir.path(), "a.cr3", &bytes));
    assert_eq!(meta.exif.model.as_deref(), Some("Canon EOS R6"));
    assert_eq!(meta.exif.iso, Some(200));
    assert_eq!(meta.exif.focal_35mm, Some(52));
    assert!(meta.exif.has_gps);
    assert_eq!(meta.xmp, vec!["<cr3/>".to_owned()]);
}

// ---- the limits and the entry point -----------------------------------------------------------

#[test]
fn the_budget_refuses_what_passes_a_limit() {
    let data = vec![7u8; 100];
    let mut budget = Budget::new(100);
    let mut r = Cursor::new(&data);
    assert_eq!(budget.read_at(&mut r, 90, 10).map(|v| v.len()), Some(10));
    assert!(budget.read_at(&mut r, 90, 11).is_none());
    assert!(budget.read_at(&mut r, u64::MAX, 2).is_none());
    assert!(
        budget
            .read_at(&mut r, 0, super::io::MAX_BLOCK + 1)
            .is_none()
    );
    let mut items = Budget::new(0);
    assert_eq!(
        (0..MAX_ITEMS + 5).filter(|_| items.item()).count(),
        MAX_ITEMS
    );
}

#[test]
fn read_never_fails() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(read(&dir.path().join("missing.jpg")), ImageMeta::default());
    assert_eq!(read(dir.path()), ImageMeta::default());
    assert_eq!(
        read(&write(dir.path(), "empty.jpg", b"")),
        ImageMeta::default()
    );
    assert_eq!(
        read(&write(
            dir.path(),
            "text.png",
            b"hello world, not a picture"
        )),
        ImageMeta::default()
    );
    let svg = write(
        dir.path(),
        "a.svg",
        b"<svg xmlns='http://www.w3.org/2000/svg'/>",
    );
    assert_eq!(read(&svg), ImageMeta::default());
}

/// Reads every file of `LANTERNA_RAW_SAMPLES` (when it is set and exists) and prints its rows.
/// The files are other people's data: they are only read.
#[test]
fn prints_the_rows_of_the_sample_files() {
    use crate::image::{InfoFacts, info_rows, sniff};
    let Some(dir) = std::env::var_os("LANTERNA_RAW_SAMPLES").map(std::path::PathBuf::from) else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    let mut files: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    files.sort();
    for path in files {
        let meta = read(&path);
        let facts = InfoFacts {
            file_name: path.file_name().map(|n| n.to_string_lossy().into_owned()),
            format: sniff(&path).map(|s| s.format),
            size: None,
            file_size: std::fs::metadata(&path).ok().map(|m| m.len()),
            frames: None,
            exif: meta.exif,
        };
        println!("== {}", path.display());
        for row in info_rows(&facts) {
            println!("   {:?}: {:?}", row.field, row.value);
        }
        println!("   xmp packets: {}", meta.xmp.len());
    }
}

#[test]
fn jpeg_and_png_give_the_size_of_the_picture() {
    let frame = |marker: u8, w: u16, h: u16| {
        let mut p = vec![8];
        p.extend_from_slice(&h.to_be_bytes());
        p.extend_from_slice(&w.to_be_bytes());
        p.extend_from_slice(&[1, 1, 0x11, 0]);
        (marker, p)
    };
    // Tables and other segments between the start of the image and its frame do not count.
    let baseline = jpeg(&[
        (0xDB, vec![0; 65]),
        (0xC4, vec![0; 17]),
        frame(0xC0, 8000, 4000),
    ]);
    assert_eq!(blocks_of(&baseline).size, Some((8000, 4000)));
    assert_eq!(
        blocks_of(&jpeg(&[frame(0xC2, 640, 480)])).size,
        Some((640, 480))
    );
    assert_eq!(blocks_of(&jpeg(&[app1(XMP_HEADER, b"<x/>")])).size, None);
    assert_eq!(blocks_of(&jpeg(&[frame(0xC0, 0, 480)])).size, None);
    // A frame header cut short gives nothing.
    assert_eq!(blocks_of(&jpeg(&[(0xC0, vec![8, 0, 1])])).size, None);
    assert_eq!(blocks_of(&png(&[])).size, Some((1, 1)));
    let dir = tempfile::tempdir().unwrap();
    let meta = read(&write(dir.path(), "a.jpg", &baseline));
    assert_eq!(meta.size, Some((8000, 4000)));
    // The picture inside a camera file is not the file's.
    let mut raf = b"FUJIFILMCCD-RAW".to_vec();
    raf.resize(84, 0);
    let inner = jpeg(&[frame(0xC0, 100, 50)]);
    raf.extend_from_slice(&100u32.to_be_bytes());
    raf.extend_from_slice(&(inner.len() as u32).to_be_bytes());
    raf.resize(100, 0);
    raf.extend_from_slice(&inner);
    assert_eq!(blocks_of(&raf).size, None);
}
