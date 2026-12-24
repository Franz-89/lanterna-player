use std::cell::Cell;
use std::io::Cursor;

use super::*;

fn sniff_bytes(bytes: &[u8], name: &str) -> Option<Sniffed> {
    let mut cursor = Cursor::new(bytes);
    sniff_reader(&mut cursor, format_of_path(Path::new(name)))
}

fn png_chunk(ctype: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + data.len());
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(ctype);
    out.extend_from_slice(data);
    out.extend_from_slice(&[0, 0, 0, 0]); // CRC ignored by sniffer
    out
}

fn tiff_orientation(orientation: u16) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"II");
    out.extend_from_slice(&42u16.to_le_bytes());
    out.extend_from_slice(&8u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&0x0112u16.to_le_bytes());
    out.extend_from_slice(&3u16.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&orientation.to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    out
}

fn ftyp_box(major: &[u8; 4], compatible: &[&[u8; 4]]) -> Vec<u8> {
    let size = (16 + compatible.len() * 4) as u32;
    let mut out = Vec::with_capacity(size as usize);
    out.extend_from_slice(&size.to_be_bytes());
    out.extend_from_slice(b"ftyp");
    out.extend_from_slice(major);
    out.extend_from_slice(&0u32.to_be_bytes());
    for brand in compatible {
        out.extend_from_slice(*brand);
    }
    out
}

fn gif_frame(delay_cs: u16) -> Vec<u8> {
    let mut out = Vec::new();
    // Graphic Control Extension
    out.extend_from_slice(&[0x21, 0xF9, 0x04, 0x00]);
    out.extend_from_slice(&delay_cs.to_le_bytes());
    out.extend_from_slice(&[0x00, 0x00]);
    // Image Descriptor (1x1, no LCT)
    out.extend_from_slice(&[0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0]);
    // LZW min code size + 1-byte sub-block + terminator
    out.extend_from_slice(&[0x02, 0x01, 0x00, 0x00]);
    out
}

#[test]
fn content_wins_over_extension_and_non_images_return_none() {
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    png.extend_from_slice(&png_chunk(b"IEND", &[]));
    assert_eq!(
        sniff_bytes(&png, "misnamed.jpg"),
        Some(Sniffed::still(ImageFormat::Png, 1))
    );

    // An MP4 named .gif must not be treated as an image.
    let mp4 = ftyp_box(b"isom", &[b"mp42"]);
    assert_eq!(sniff_bytes(&mp4, "video.gif"), None);
    assert_eq!(sniff_bytes(&mp4, "video.tga"), None);

    // Plain text named .jpg must not be treated as an image.
    assert_eq!(sniff_bytes(b"hello world", "notes.jpg"), None);
    assert_eq!(sniff_bytes(b"", "empty.tga"), None);

    // Format without a reliable signature falls back on extension.
    assert_eq!(
        sniff_bytes(b"\x00\x00\x02\x00\x00", "texture.tga"),
        Some(Sniffed::still(ImageFormat::Tga, 1))
    );
}

#[test]
fn gif_animation_delays_and_loop_counts() {
    let mut header = b"GIF89a".to_vec();
    header.extend_from_slice(&[1, 0, 1, 0, 0x00, 0, 0]); // 1x1, no GCT

    // Still GIF (1 frame)
    let mut still = header.clone();
    still.extend_from_slice(&gif_frame(0));
    still.push(0x3B);
    assert_eq!(
        sniff_bytes(&still, "a.gif"),
        Some(Sniffed::still(ImageFormat::Gif, 1))
    );

    // Animated GIF without NETSCAPE2.0 -> 1 pass; 0 and 1 cs delays count as 10 cs each.
    let mut once = header.clone();
    once.extend_from_slice(&gif_frame(0));
    once.extend_from_slice(&gif_frame(1));
    once.extend_from_slice(&gif_frame(25));
    once.push(0x3B);
    assert_eq!(
        sniff_bytes(&once, "once.gif"),
        Some(Sniffed {
            format: ImageFormat::Gif,
            animated: true,
            frame_count: Some(3),
            loop_count: Some(1),
            duration: Some(0.45),
            orientation: 1,
            tiled: false,
        })
    );

    // NETSCAPE2.0 loop = 0 -> forever.
    let mut forever = header.clone();
    forever.extend_from_slice(&[0x21, 0xFF, 0x0B]);
    forever.extend_from_slice(b"NETSCAPE2.0");
    forever.extend_from_slice(&[0x03, 0x01, 0x00, 0x00, 0x00]);
    forever.extend_from_slice(&gif_frame(50));
    forever.extend_from_slice(&gif_frame(50));
    forever.push(0x3B);
    let s = sniff_bytes(&forever, "inf.gif").unwrap();
    assert_eq!(
        (s.animated, s.frame_count, s.loop_count),
        (true, Some(2), Some(0))
    );
    assert!((s.duration.unwrap() - 1.0).abs() < 1e-9);

    // ANIMEXTS1.0 with raw loop 2 -> 3 passes total (1 initial + 2 repeats).
    let mut three = header;
    three.extend_from_slice(&[0x21, 0xFF, 0x0B]);
    three.extend_from_slice(b"ANIMEXTS1.0");
    three.extend_from_slice(&[0x03, 0x01, 0x02, 0x00, 0x00]);
    three.extend_from_slice(&gif_frame(20));
    three.extend_from_slice(&gif_frame(30));
    // Truncated before trailer still reports what was read.
    let s = sniff_bytes(&three, "three.gif").unwrap();
    assert_eq!(
        (s.animated, s.frame_count, s.loop_count),
        (true, Some(2), Some(3))
    );
    assert!((s.duration.unwrap() - 0.5).abs() < 1e-9);
}

#[test]
fn apng_animation_one_frame_still_and_exif() {
    let sig = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

    // APNG with 2 frames, 0 plays, denominator 0 -> 100, plus eXIf orientation 6.
    let mut apng = sig.to_vec();
    apng.extend_from_slice(&png_chunk(b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]));
    let mut fctl1 = [0u8; 26];
    fctl1[20..22].copy_from_slice(&50u16.to_be_bytes());
    fctl1[22..24].copy_from_slice(&0u16.to_be_bytes()); // den 0 -> 100 => 0.5 s
    apng.extend_from_slice(&png_chunk(b"fcTL", &fctl1));
    apng.extend_from_slice(&png_chunk(b"IDAT", &[1, 2, 3]));
    let mut fctl2 = [0u8; 26];
    fctl2[20..22].copy_from_slice(&1u16.to_be_bytes());
    fctl2[22..24].copy_from_slice(&4u16.to_be_bytes()); // 0.25 s
    apng.extend_from_slice(&png_chunk(b"fcTL", &fctl2));
    apng.extend_from_slice(&png_chunk(b"eXIf", &tiff_orientation(6)));
    apng.extend_from_slice(&png_chunk(b"IEND", &[]));

    let s = sniff_bytes(&apng, "a.png").unwrap();
    assert_eq!(s.format, ImageFormat::Png);
    assert!(s.animated);
    assert_eq!(s.frame_count, Some(2));
    assert_eq!(s.loop_count, Some(0));
    assert!((s.duration.unwrap() - 0.75).abs() < 1e-9);
    assert_eq!(s.orientation, 6);

    // One-frame acTL counts as still; acTL after IDAT is ignored.
    let mut one = sig.to_vec();
    one.extend_from_slice(&png_chunk(b"acTL", &[0, 0, 0, 1, 0, 0, 0, 0]));
    one.extend_from_slice(&png_chunk(b"IDAT", &[1]));
    one.extend_from_slice(&png_chunk(b"IEND", &[]));
    assert!(!sniff_bytes(&one, "one.apng").unwrap().animated);

    let mut late = sig.to_vec();
    late.extend_from_slice(&png_chunk(b"IDAT", &[1]));
    late.extend_from_slice(&png_chunk(b"acTL", &[0, 0, 0, 5, 0, 0, 0, 0]));
    late.extend_from_slice(&png_chunk(b"IEND", &[]));
    assert!(!sniff_bytes(&late, "late.png").unwrap().animated);
}

#[test]
fn webp_animation_and_exif() {
    let mut body = Vec::new();
    // VP8X with animation (0x02) + EXIF (0x08) flags
    let mut vp8x = [0u8; 10];
    vp8x[0] = 0x0A;
    body.extend_from_slice(b"VP8X");
    body.extend_from_slice(&10u32.to_le_bytes());
    body.extend_from_slice(&vp8x);

    // ANIM with loop_count = 2
    body.extend_from_slice(b"ANIM");
    body.extend_from_slice(&6u32.to_le_bytes());
    body.extend_from_slice(&[0, 0, 0, 0, 2, 0]);

    // Two ANMF frames: 300 ms + 700 ms = 1.0 s
    for ms in [300u32, 700u32] {
        let mut anmf = [0u8; 16];
        anmf[12] = (ms & 0xFF) as u8;
        anmf[13] = ((ms >> 8) & 0xFF) as u8;
        anmf[14] = ((ms >> 16) & 0xFF) as u8;
        body.extend_from_slice(b"ANMF");
        body.extend_from_slice(&16u32.to_le_bytes());
        body.extend_from_slice(&anmf);
    }

    // EXIF chunk (odd length tested for RIFF padding)
    let mut exif = tiff_orientation(3);
    exif.push(0); // make odd
    body.extend_from_slice(b"EXIF");
    body.extend_from_slice(&(exif.len() as u32).to_le_bytes());
    body.extend_from_slice(&exif);
    if exif.len() % 2 == 1 {
        body.push(0);
    }

    let mut webp = b"RIFF".to_vec();
    webp.extend_from_slice(&((body.len() + 4) as u32).to_le_bytes());
    webp.extend_from_slice(b"WEBP");
    webp.extend_from_slice(&body);

    let s = sniff_bytes(&webp, "anim.webp").unwrap();
    assert_eq!(s.format, ImageFormat::Webp);
    assert!(s.animated);
    assert_eq!(s.frame_count, Some(2));
    assert_eq!(s.loop_count, Some(2));
    assert!((s.duration.unwrap() - 1.0).abs() < 1e-9);
    assert_eq!(s.orientation, 3);
}

#[test]
fn avif_and_heif_brand_precedence() {
    let avif_with_mif1 = ftyp_box(b"mif1", &[b"avif"]);
    assert_eq!(
        sniff_bytes(&avif_with_mif1, "a.avif"),
        Some(Sniffed::still(ImageFormat::Avif, 1))
    );

    let avis = ftyp_box(b"avif", &[b"avis", b"mif1"]);
    assert_eq!(
        sniff_bytes(&avis, "anim.avif"),
        Some(Sniffed {
            format: ImageFormat::Avif,
            animated: true,
            frame_count: None,
            loop_count: None,
            duration: None,
            orientation: 1,
            tiled: false,
        })
    );

    let heic = ftyp_box(b"heic", &[b"mif1"]);
    assert_eq!(
        sniff_bytes(&heic, "photo.heic"),
        Some(Sniffed::still(ImageFormat::Heif, 1))
    );
}

#[test]
fn damaged_files_do_not_panic_or_loop() {
    // Huge PNG chunk length
    let mut bad_png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    bad_png.extend_from_slice(&0xFFFF_FFFFu32.to_be_bytes());
    bad_png.extend_from_slice(b"IDAT");
    assert_eq!(
        sniff_bytes(&bad_png, "bad.png"),
        Some(Sniffed::still(ImageFormat::Png, 1))
    );

    // Truncated GIF header
    assert_eq!(
        sniff_bytes(b"GIF89a\x01", "short.gif"),
        Some(Sniffed::still(ImageFormat::Gif, 1))
    );

    // Huge WebP chunk size
    let mut bad_webp = b"RIFF".to_vec();
    bad_webp.extend_from_slice(&u32::MAX.to_le_bytes());
    bad_webp.extend_from_slice(b"WEBP");
    bad_webp.extend_from_slice(b"JUNK");
    bad_webp.extend_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(
        sniff_bytes(&bad_webp, "bad.webp"),
        Some(Sniffed::still(ImageFormat::Webp, 1))
    );
}

#[test]
fn a_long_gif_is_read_once() {
    struct Counting<'a>(Cursor<Vec<u8>>, &'a Cell<usize>);
    impl Read for Counting<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.0.read(buf)?;
            self.1.set(self.1.get() + n);
            Ok(n)
        }
    }
    impl Seek for Counting<'_> {
        fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
            self.0.seek(pos)
        }
    }

    let mut gif = b"GIF89a\x01\x00\x01\x00\x00\x00\x00".to_vec();
    for _ in 0..2 {
        gif.extend_from_slice(&[0x21, 0xF9, 4, 0, 50, 0, 0, 0]);
        gif.extend_from_slice(&[0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2]);
        for _ in 0..2_000 {
            gif.push(255);
            gif.extend_from_slice(&[0; 255]);
        }
        gif.push(0);
    }
    gif.push(0x3B);
    let size = gif.len();
    let read = Cell::new(0);
    let sniffed =
        sniff_reader(&mut BufReader::new(Counting(Cursor::new(gif), &read)), None).unwrap();
    assert_eq!(
        (sniffed.frame_count, sniffed.duration),
        (Some(2), Some(1.0))
    );
    assert!(read.get() < size + size / 2, "{} of {size}", read.get());
}

#[test]
fn camera_files_are_known_by_extension_and_start_before_the_tiff_and_ftyp_checks() {
    let raw = |orientation| Some(Sniffed::still(orientation, 1));
    let tiff = tiff_orientation(1);
    for name in ["a.nef", "A.DNG", "b.cr2", "c.ARW", "d.pef", "e.3fr"] {
        assert_eq!(sniff_bytes(&tiff, name), raw(ImageFormat::Raw), "{name}");
    }
    // The same bytes under a TIFF name stay a TIFF.
    assert_eq!(sniff_bytes(&tiff, "a.tif"), raw(ImageFormat::Tiff));
    assert_eq!(sniff_bytes(&tiff, "a.tiff"), raw(ImageFormat::Tiff));
    for (head, name) in [
        (&b"IIRO\x08\0\0\0"[..], "a.orf"),
        (b"IIRS\x08\0\0\0", "a.orf"),
        (b"MMOR\0\0\0\x08", "a.orf"),
        (b"IIU\x00\x18\0\0\0", "a.rw2"),
        (b"FUJIFILMCCD-RAW 0201", "a.raf"),
        (b"\x00MRM\0\0\0\x10", "a.mrw"),
        (b"FOVb\x00\x00\x03\x00", "a.x3f"),
        (b"II\x1a\0\0\0HEAPCCDR\x02\x00", "a.crw"),
        (&ftyp_box(b"crx ", &[b"crx ", b"isom"]), "a.cr3"),
    ] {
        assert_eq!(sniff_bytes(head, name), raw(ImageFormat::Raw), "{name}");
    }
    // A camera name over something else keeps the content's format.
    assert_eq!(
        sniff_bytes(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 0, 0], "a.nef"),
        raw(ImageFormat::Jpeg)
    );
    assert_eq!(
        sniff_bytes(&ftyp_box(b"heic", &[b"mif1"]), "a.cr3"),
        raw(ImageFormat::Heif)
    );
    assert_eq!(
        sniff_bytes(b"not a camera file at all, sorry", "a.nef"),
        None
    );
    // The camera headers under another name are not claimed by the extension rule.
    assert_eq!(sniff_bytes(b"FUJIFILMCCD-RAW 0201", "a.bin"), None);
}

#[test]
fn jxl_cur_and_svg_signatures_and_disambiguation() {
    // JPEG XL: naked codestream and ISO BMFF container.
    assert_eq!(
        sniff_bytes(&[0xFF, 0x0A, 0x00, 0x00], "pic.jxl"),
        Some(Sniffed::still(ImageFormat::JpegXl, 1))
    );
    assert_eq!(
        sniff_bytes(
            &[
                0x00, 0x00, 0x00, 0x0C, 0x4A, 0x58, 0x4C, 0x20, 0x0D, 0x0A, 0x87, 0x0A, 0x00
            ],
            "box.bin"
        ),
        Some(Sniffed::still(ImageFormat::JpegXl, 1))
    );

    // CUR: type 2, count in 1..=256, reserved byte 9 == 0.
    let mut cur = [0u8; 22];
    cur[2] = 2;
    cur[4] = 1;
    assert_eq!(
        sniff_bytes(&cur, "arrow.cur"),
        Some(Sniffed::still(ImageFormat::Cur, 1))
    );
    // TGA with image type 2 and non-zero byte 9 (or count 0) stays TGA.
    let mut tga = [0u8; 18];
    tga[2] = 2;
    tga[4] = 1;
    tga[9] = 1;
    assert_eq!(
        sniff_bytes(&tga, "image.tga"),
        Some(Sniffed::still(ImageFormat::Tga, 1))
    );
    let mut tga_zero_count = [0u8; 18];
    tga_zero_count[2] = 2;
    assert_eq!(
        sniff_bytes(&tga_zero_count, "truecolor.tga"),
        Some(Sniffed::still(ImageFormat::Tga, 1))
    );

    // SVG: optional BOM + whitespace, XML header, <svg> or <ns:svg>.
    assert_eq!(
        sniff_bytes(
            b"\xEF\xBB\xBF  \n<?xml version=\"1.0\"?><svg width=\"1\"/>",
            "a.bin"
        ),
        Some(Sniffed::still(ImageFormat::Svg, 1))
    );
    assert_eq!(
        sniff_bytes(
            b"<ns:svg xmlns:ns=\"http://www.w3.org/2000/svg\"></ns:svg>",
            "b.svg"
        ),
        Some(Sniffed::still(ImageFormat::Svg, 1))
    );

    // HTML with an inline <svg> is not an image.
    assert_eq!(
        sniff_bytes(
            b"<!DOCTYPE html><html><body><svg></svg></body></html>",
            "page.html"
        ),
        None
    );
    assert_eq!(
        sniff_bytes(b"  <html lang=\"en\"><svg></svg></html>", "page.svg"),
        None
    );

    // Gzipped SVG only matches with .svgz or .svg extension.
    assert_eq!(
        sniff_bytes(&[0x1F, 0x8B, 0x08, 0x00], "vector.svgz"),
        Some(Sniffed::still(ImageFormat::Svg, 1))
    );
    assert_eq!(
        sniff_bytes(&[0x1F, 0x8B, 0x08, 0x00], "vector.svg"),
        Some(Sniffed::still(ImageFormat::Svg, 1))
    );
    assert_eq!(sniff_bytes(&[0x1F, 0x8B, 0x08, 0x00], "archive.gz"), None);
}
