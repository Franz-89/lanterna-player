//! Fast, bounded content sniffing for still and animated images.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use super::format::{ImageFormat, format_of_path};
use super::heif::TileColours;
use super::orientation::{
    MAX_EXIF_BYTES, jpeg_orientation, parse_tiff_orientation, tiff_file_orientation,
};

/// Maximum number of container blocks/chunks walked before stopping.
const MAX_BLOCKS: usize = 65_536;
/// A GIF has no lengths to jump by (its data is a chain of 255-byte blocks), so walking it reads the
/// whole file: past this many bytes the length and the frame count stay unknown.
const MAX_GIF_BYTES: u64 = 64 * 1024 * 1024;
/// Maximum bytes read from an ISO BMFF `ftyp` box.
const MAX_FTYP_BYTES: usize = 4096;
/// Maximum bytes scanned when sniffing an SVG document.
const MAX_SVG_SNIFF_BYTES: usize = 4096;

/// Facts gathered from inspecting the bytes of an image file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sniffed {
    pub format: ImageFormat,
    pub animated: bool,
    pub frame_count: Option<u32>,
    /// `Some(0)` = loop forever, `Some(n)` = `n` passes.
    pub loop_count: Option<u32>,
    /// Single-pass duration in seconds.
    pub duration: Option<f64>,
    /// EXIF orientation (`1..=8`), `1` when absent or invalid. HEIC and AVIF say it in their own way.
    pub orientation: u8,
    /// The colours of a picture put together from tiles inside the file (HEIC and AVIF), `None` for any
    /// other. mpv joins the tiles but loses the colours and `orientation`: nothing of them is made
    /// unless the caller asks for it.
    pub tiles: Option<TileColours>,
}

impl Sniffed {
    const fn still(format: ImageFormat, orientation: u8) -> Self {
        Self {
            format,
            animated: false,
            frame_count: None,
            loop_count: None,
            duration: None,
            orientation,
            tiles: None,
        }
    }
}

/// Inspects `path` by reading its header and container blocks with seeks over payloads.
/// Returns `None` when the file is unreadable, empty, or does not look like an image.
pub fn sniff(path: &Path) -> Option<Sniffed> {
    let file = File::open(path).ok()?;
    let mut reader = BufReader::new(file);
    sniff_reader(&mut reader, format_of_path(path))
}

pub(crate) fn sniff_reader<R: BufRead + Seek>(
    reader: &mut R,
    ext_format: Option<ImageFormat>,
) -> Option<Sniffed> {
    let mut head = [0u8; 32];
    let n = read_up_to(reader, &mut head);
    if n == 0 {
        return None;
    }
    let h = &head[..n];

    // PNG / APNG
    if h.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some(sniff_png(reader));
    }
    // JPEG-LS (SOI + SOF55) and JPEG
    if h.starts_with(&[0xFF, 0xD8, 0xFF]) {
        let format = if h.get(3) == Some(&0xF7) {
            ImageFormat::JpegLs
        } else {
            ImageFormat::Jpeg
        };
        let orientation = jpeg_orientation(reader);
        return Some(Sniffed::still(format, orientation));
    }
    // GIF
    if h.starts_with(b"GIF87a") || h.starts_with(b"GIF89a") {
        return Some(sniff_gif(reader));
    }
    // WebP
    if h.len() >= 12 && &h[0..4] == b"RIFF" && &h[8..12] == b"WEBP" {
        let riff_size = u32::from_le_bytes([h[4], h[5], h[6], h[7]]);
        return Some(sniff_webp(reader, riff_size));
    }
    // JPEG XR: a TIFF-like header with its own magic, so it comes before the TIFF check.
    if h.starts_with(b"II\xBC\x01") || h.starts_with(b"II\xBC\x00") {
        return Some(Sniffed::still(ImageFormat::JpegXr, 1));
    }
    // Camera RAW: the extension names one and the start fits the makers' files. Checked before the
    // generic TIFF and `ftyp` ones, which would take it for a TIFF or a HEIF.
    if ext_format == Some(ImageFormat::Raw) && is_raw_start(h) {
        return Some(Sniffed::still(ImageFormat::Raw, 1));
    }
    // ISO BMFF (`ftyp`): AVIF / HEIF, or a non-image container (MP4, MOV, M4A) which returns None.
    if h.len() >= 12 && &h[4..8] == b"ftyp" {
        return sniff_ftyp(reader, h);
    }
    // BMP
    if is_bmp_header(h) {
        return Some(Sniffed::still(ImageFormat::Bmp, 1));
    }
    // TIFF / BigTIFF
    if h.starts_with(b"II\x2A\x00")
        || h.starts_with(b"MM\x00\x2A")
        || h.starts_with(b"II\x2B\x00")
        || h.starts_with(b"MM\x00\x2B")
    {
        let orientation = tiff_file_orientation(reader);
        return Some(Sniffed::still(ImageFormat::Tiff, orientation));
    }
    // ICO (type 1) with at least one image entry
    if h.len() >= 6 && h[0..4] == [0x00, 0x00, 0x01, 0x00] && u16::from_le_bytes([h[4], h[5]]) >= 1
    {
        return Some(Sniffed::still(ImageFormat::Ico, 1));
    }
    // CUR (type 2) with 1..=256 entries and reserved byte 0 in the first directory entry
    // (a TGA with image type 2 can share the first four bytes).
    if h.len() >= 10
        && h[0..4] == [0x00, 0x00, 0x02, 0x00]
        && (1..=256).contains(&u16::from_le_bytes([h[4], h[5]]))
        && h[9] == 0
    {
        return Some(Sniffed::still(ImageFormat::Cur, 1));
    }
    // JPEG XL (naked codestream or ISO BMFF container)
    if h.starts_with(&[0xFF, 0x0A])
        || h.starts_with(&[
            0x00, 0x00, 0x00, 0x0C, 0x4A, 0x58, 0x4C, 0x20, 0x0D, 0x0A, 0x87, 0x0A,
        ])
    {
        return Some(Sniffed::still(ImageFormat::JpegXl, 1));
    }
    // Gzipped SVG (only when the extension is .svg or .svgz)
    if h.starts_with(&[0x1F, 0x8B]) && ext_format == Some(ImageFormat::Svg) {
        return Some(Sniffed::still(ImageFormat::Svg, 1));
    }
    // QOI
    if h.starts_with(b"qoif") {
        return Some(Sniffed::still(ImageFormat::Qoi, 1));
    }
    // OpenEXR
    if h.starts_with(&[0x76, 0x2F, 0x31, 0x01]) {
        return Some(Sniffed::still(ImageFormat::Exr, 1));
    }
    // Radiance HDR
    if h.starts_with(b"#?RADIANCE") || h.starts_with(b"#?RGBE") {
        return Some(Sniffed::still(ImageFormat::Hdr, 1));
    }
    // DirectDraw Surface
    if h.starts_with(b"DDS ") {
        return Some(Sniffed::still(ImageFormat::Dds, 1));
    }
    // Photoshop PSD
    if h.starts_with(b"8BPS") {
        return Some(Sniffed::still(ImageFormat::Psd, 1));
    }
    // JPEG 2000 (JP2 container or J2K codestream)
    if h.starts_with(&[
        0x00, 0x00, 0x00, 0x0C, 0x6A, 0x50, 0x20, 0x20, 0x0D, 0x0A, 0x87, 0x0A,
    ]) || h.starts_with(&[0xFF, 0x4F, 0xFF, 0x51])
    {
        return Some(Sniffed::still(ImageFormat::Jpeg2000, 1));
    }
    // Sun Raster
    if h.starts_with(&[0x59, 0xA6, 0x6A, 0x95]) {
        return Some(Sniffed::still(ImageFormat::SunRaster, 1));
    }
    // DPX
    if h.starts_with(b"SDPX") || h.starts_with(b"XPDS") {
        return Some(Sniffed::still(ImageFormat::Dpx, 1));
    }
    // Uncompressed SVG document
    if looks_like_xml_start(h) && is_svg_document(h, reader) {
        return Some(Sniffed::still(ImageFormat::Svg, 1));
    }

    // Formats without a reliable signature fall back on the file extension.
    if let Some(format) = ext_format
        && format.allows_extension_fallback()
    {
        return Some(Sniffed::still(format, 1));
    }
    None
}

/// Whether `h`, the first bytes of a file, starts like a camera RAW file: a TIFF (most makers and
/// DNG), the Olympus, Panasonic, Fujifilm, Canon (CRW and CR3), Minolta and Sigma headers.
fn is_raw_start(h: &[u8]) -> bool {
    h.starts_with(b"II\x2A\x00")
        || h.starts_with(b"MM\x00\x2A")
        || h.starts_with(b"IIRO")
        || h.starts_with(b"IIRS")
        || h.starts_with(b"MMOR")
        || h.starts_with(b"IIU\x00")
        || h.starts_with(b"FUJIFILMCCD-RAW")
        || h.starts_with(b"\x00MRM")
        || h.starts_with(b"FOVb")
        || (h.starts_with(b"II") && h.get(6..14) == Some(b"HEAPCCDR"))
        || (h.get(4..8) == Some(b"ftyp") && h.get(8..12) == Some(b"crx "))
}

fn is_bmp_header(h: &[u8]) -> bool {
    if h.len() < 18 || &h[0..2] != b"BM" {
        return false;
    }
    let file_size = u32::from_le_bytes([h[2], h[3], h[4], h[5]]);
    let dib_size = u32::from_le_bytes([h[14], h[15], h[16], h[17]]);
    file_size >= 14 && matches!(dib_size, 12 | 16 | 40 | 52 | 56 | 64 | 108 | 124)
}

fn looks_like_xml_start(h: &[u8]) -> bool {
    let rest = h.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(h);
    let trimmed = rest
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .map(|i| &rest[i..]);
    matches!(trimmed, None | Some([b'<', ..]))
}

fn is_svg_document<R: Read>(head: &[u8], reader: &mut R) -> bool {
    let mut buf = [0u8; MAX_SVG_SNIFF_BYTES];
    let head_len = head.len().min(MAX_SVG_SNIFF_BYTES);
    buf[..head_len].copy_from_slice(&head[..head_len]);
    let extra = if head_len < MAX_SVG_SNIFF_BYTES {
        read_up_to(reader, &mut buf[head_len..])
    } else {
        0
    };
    let slice = &buf[..head_len + extra];
    let text = match std::str::from_utf8(slice) {
        Ok(s) => s,
        // A multi-byte UTF-8 character cut at the 4 KB boundary is still valid text.
        Err(e) if e.error_len().is_none() => match std::str::from_utf8(&slice[..e.valid_up_to()]) {
            Ok(s) => s,
            Err(_) => return false,
        },
        Err(_) => return false,
    };
    let trimmed = text.strip_prefix('\u{FEFF}').unwrap_or(text).trim_start();
    if !trimmed.starts_with('<') || starts_with_html(trimmed) {
        return false;
    }
    has_svg_element(trimmed)
}

fn strip_ascii_prefix<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &s[prefix.len()..])
}

fn starts_with_html(s: &str) -> bool {
    if let Some(rest) = strip_ascii_prefix(s, "<html") {
        return rest.is_empty()
            || rest.starts_with(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/');
    }
    if let Some(rest) = strip_ascii_prefix(s, "<!doctype") {
        let after = rest.trim_start();
        if let Some(tail) = strip_ascii_prefix(after, "html") {
            return tail.is_empty()
                || tail.starts_with(|c: char| c.is_ascii_whitespace() || c == '>');
        }
    }
    false
}

fn has_svg_element(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut i = 0;
    while let Some(rel) = bytes[i..].iter().position(|&b| b == b'<') {
        let start = i + rel + 1;
        i = start;
        let rest = &s[start..];
        if let Some(after) = rest.strip_prefix("svg") {
            if is_tag_delimiter(after) {
                return true;
            }
        } else if let Some(colon) = rest.find(':') {
            let prefix = &rest[..colon];
            if !prefix.is_empty()
                && prefix
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
                && let Some(after) = rest[colon + 1..].strip_prefix("svg")
                && is_tag_delimiter(after)
            {
                return true;
            }
        }
    }
    false
}

fn is_tag_delimiter(after: &str) -> bool {
    after.starts_with(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/')
}

fn read_up_to<R: Read>(reader: &mut R, buf: &mut [u8]) -> usize {
    let mut total = 0;
    while total < buf.len() {
        match reader.read(&mut buf[total..]) {
            Ok(0) => break,
            Ok(k) => total += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    total
}

/// Skips `bytes`. Short skips stay in the buffer, because a seek of a `BufReader` throws it away.
fn seek_rel<R: BufRead + Seek>(reader: &mut R, bytes: u64) -> bool {
    if let Ok(buffered) = reader.fill_buf()
        && let Ok(n) = usize::try_from(bytes)
        && n <= buffered.len()
    {
        reader.consume(n);
        return true;
    }
    i64::try_from(bytes)
        .ok()
        .and_then(|delta| reader.seek(SeekFrom::Current(delta)).ok())
        .is_some()
}

fn sniff_ftyp<R: BufRead + Seek>(reader: &mut R, head: &[u8]) -> Option<Sniffed> {
    let raw_size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
    let (payload_start, payload_len) = match raw_size {
        0 => (8u64, MAX_FTYP_BYTES),
        1 => {
            if head.len() < 16 {
                return None;
            }
            let ext_size = u64::from_be_bytes([
                head[8], head[9], head[10], head[11], head[12], head[13], head[14], head[15],
            ]);
            let len = ext_size.checked_sub(16)?;
            (16u64, len.min(MAX_FTYP_BYTES as u64) as usize)
        }
        size if size >= 12 => (8u64, ((size - 8) as usize).min(MAX_FTYP_BYTES)),
        _ => return None,
    };
    if reader.seek(SeekFrom::Start(payload_start)).is_err() {
        return None;
    }
    let mut buf = vec![0u8; payload_len];
    let n = read_up_to(reader, &mut buf);
    if n < 4 {
        return None;
    }
    let payload = &buf[..n];
    let mut is_avis = false;
    let mut is_avif = false;
    let mut is_heif = false;

    let mut check_brand = |brand: &[u8]| match brand {
        b"avis" => is_avis = true,
        b"avif" => is_avif = true,
        b"heic" | b"heix" | b"hevc" | b"hevx" | b"heim" | b"heis" | b"mif1" | b"msf1" => {
            is_heif = true;
        }
        _ => {}
    };

    check_brand(&payload[0..4]);
    if payload.len() >= 12 {
        for brand in payload[8..].as_chunks::<4>().0 {
            check_brand(brand);
        }
    }

    if is_avis {
        Some(Sniffed {
            format: ImageFormat::Avif,
            animated: true,
            frame_count: None,
            loop_count: None,
            duration: None,
            orientation: 1,
            tiles: None,
        })
    } else if is_avif {
        Some(sniff_items(reader, ImageFormat::Avif))
    } else if is_heif {
        Some(sniff_items(reader, ImageFormat::Heif))
    } else {
        None
    }
}

fn sniff_items<R: BufRead + Seek>(reader: &mut R, format: ImageFormat) -> Sniffed {
    let main = reader
        .seek(SeekFrom::End(0))
        .ok()
        .and_then(|len| super::heif::main_picture(reader, len));
    main.map_or(Sniffed::still(format, 1), |main| Sniffed {
        tiles: main.tiles,
        ..Sniffed::still(format, main.orientation)
    })
}

fn skip_gif_subblocks<R: BufRead + Seek>(reader: &mut R, budget: &mut u64) -> bool {
    let mut len = [0u8; 1];
    while *budget > 0 {
        if reader.read_exact(&mut len).is_err() {
            return false;
        }
        if len[0] == 0 {
            return true;
        }
        *budget = budget.saturating_sub(u64::from(len[0]) + 1);
        if !seek_rel(reader, u64::from(len[0])) {
            return false;
        }
    }
    false
}

fn sniff_gif<R: BufRead + Seek>(reader: &mut R) -> Sniffed {
    if reader.seek(SeekFrom::Start(6)).is_err() {
        return Sniffed::still(ImageFormat::Gif, 1);
    }
    let mut lsd = [0u8; 7];
    if reader.read_exact(&mut lsd).is_err() {
        return Sniffed::still(ImageFormat::Gif, 1);
    }
    if (lsd[4] & 0x80) != 0 {
        let gct_bytes = 3u64 << ((lsd[4] & 0x07) + 1);
        if !seek_rel(reader, gct_bytes) {
            return Sniffed::still(ImageFormat::Gif, 1);
        }
    }

    let mut budget = MAX_GIF_BYTES;
    let mut frames: u32 = 0;
    let mut total_delay_cs: u64 = 0;
    let mut pending_delay_cs: Option<u16> = None;
    let mut netscape_loop: Option<u32> = None;

    for _ in 0..MAX_BLOCKS {
        let mut introducer = [0u8; 1];
        if reader.read_exact(&mut introducer).is_err() {
            break;
        }
        match introducer[0] {
            0x3B => break, // Trailer
            0x2C => {
                let mut desc = [0u8; 9];
                if reader.read_exact(&mut desc).is_err() {
                    break;
                }
                if (desc[8] & 0x80) != 0 {
                    let lct_bytes = 3u64 << ((desc[8] & 0x07) + 1);
                    if !seek_rel(reader, lct_bytes) {
                        break;
                    }
                }
                let mut min_code_size = [0u8; 1];
                if reader.read_exact(&mut min_code_size).is_err() {
                    break;
                }
                frames = frames.saturating_add(1);
                if let Some(delay) = pending_delay_cs.take() {
                    total_delay_cs = total_delay_cs.saturating_add(u64::from(delay));
                }
                if !skip_gif_subblocks(reader, &mut budget) {
                    break;
                }
            }
            0x21 => {
                let mut label = [0u8; 1];
                if reader.read_exact(&mut label).is_err() {
                    break;
                }
                match label[0] {
                    0xF9 => {
                        let mut size = [0u8; 1];
                        if reader.read_exact(&mut size).is_err() {
                            break;
                        }
                        if size[0] >= 4 {
                            let mut gce = [0u8; 4];
                            if reader.read_exact(&mut gce).is_err() {
                                break;
                            }
                            let raw_delay = u16::from_le_bytes([gce[1], gce[2]]);
                            let effective = if raw_delay <= 1 { 10 } else { raw_delay };
                            pending_delay_cs = Some(effective);
                            if size[0] > 4 && !seek_rel(reader, u64::from(size[0] - 4)) {
                                break;
                            }
                            if !skip_gif_subblocks(reader, &mut budget) {
                                break;
                            }
                        } else if size[0] > 0
                            && (!seek_rel(reader, u64::from(size[0]))
                                || !skip_gif_subblocks(reader, &mut budget))
                        {
                            break;
                        }
                    }
                    0xFF => {
                        let mut size = [0u8; 1];
                        if reader.read_exact(&mut size).is_err() {
                            break;
                        }
                        if size[0] == 11 {
                            let mut app = [0u8; 11];
                            if reader.read_exact(&mut app).is_err() {
                                break;
                            }
                            if &app == b"NETSCAPE2.0" || &app == b"ANIMEXTS1.0" {
                                let mut sub_len = [0u8; 1];
                                if reader.read_exact(&mut sub_len).is_err() {
                                    break;
                                }
                                if sub_len[0] >= 3 {
                                    let mut sub = [0u8; 3];
                                    if reader.read_exact(&mut sub).is_err() {
                                        break;
                                    }
                                    if sub[0] == 1 {
                                        let raw = u16::from_le_bytes([sub[1], sub[2]]);
                                        // NETSCAPE2.0 counts extra repeats after the first pass; 0 = forever.
                                        netscape_loop =
                                            Some(if raw == 0 { 0 } else { u32::from(raw) + 1 });
                                    }
                                    if sub_len[0] > 3
                                        && !seek_rel(reader, u64::from(sub_len[0] - 3))
                                    {
                                        break;
                                    }
                                    if !skip_gif_subblocks(reader, &mut budget) {
                                        break;
                                    }
                                } else if sub_len[0] > 0
                                    && (!seek_rel(reader, u64::from(sub_len[0]))
                                        || !skip_gif_subblocks(reader, &mut budget))
                                {
                                    break;
                                }
                            } else if !skip_gif_subblocks(reader, &mut budget) {
                                break;
                            }
                        } else if size[0] > 0
                            && (!seek_rel(reader, u64::from(size[0]))
                                || !skip_gif_subblocks(reader, &mut budget))
                        {
                            break;
                        }
                    }
                    _ => {
                        if !skip_gif_subblocks(reader, &mut budget) {
                            break;
                        }
                    }
                }
            }
            _ => break,
        }
    }

    let whole = budget > 0;
    if frames > 1 {
        Sniffed {
            format: ImageFormat::Gif,
            animated: true,
            frame_count: whole.then_some(frames),
            loop_count: Some(netscape_loop.unwrap_or(1)),
            duration: (whole && total_delay_cs > 0).then(|| total_delay_cs as f64 / 100.0),
            orientation: 1,
            tiles: None,
        }
    } else {
        Sniffed::still(ImageFormat::Gif, 1)
    }
}

fn sniff_png<R: BufRead + Seek>(reader: &mut R) -> Sniffed {
    if reader.seek(SeekFrom::Start(8)).is_err() {
        return Sniffed::still(ImageFormat::Png, 1);
    }
    let mut actl: Option<(u32, u32)> = None;
    let mut total_duration = 0.0f64;
    let mut fctl_count: u32 = 0;
    let mut orientation: u8 = 1;

    for _ in 0..MAX_BLOCKS {
        let mut header = [0u8; 8];
        if reader.read_exact(&mut header).is_err() {
            break;
        }
        let len = u32::from_be_bytes([header[0], header[1], header[2], header[3]]);
        if len > 0x7FFF_FFFF {
            break;
        }
        let ctype = [header[4], header[5], header[6], header[7]];
        match &ctype {
            b"acTL" if len == 8 => {
                let mut data = [0u8; 8];
                if reader.read_exact(&mut data).is_err() {
                    break;
                }
                let num_frames = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                let num_plays = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
                actl = Some((num_frames, num_plays));
                if !seek_rel(reader, 4) {
                    break;
                }
            }
            b"fcTL" if len == 26 => {
                let mut data = [0u8; 26];
                if reader.read_exact(&mut data).is_err() {
                    break;
                }
                let delay_num = u16::from_be_bytes([data[20], data[21]]);
                let delay_den = u16::from_be_bytes([data[22], data[23]]);
                let den = if delay_den == 0 {
                    100.0
                } else {
                    f64::from(delay_den)
                };
                total_duration += f64::from(delay_num) / den;
                fctl_count = fctl_count.saturating_add(1);
                if !seek_rel(reader, 4) {
                    break;
                }
            }
            b"eXIf" => {
                let to_read = (len as usize).min(MAX_EXIF_BYTES);
                let mut buf = vec![0u8; to_read];
                if reader.read_exact(&mut buf).is_err() {
                    break;
                }
                orientation = parse_tiff_orientation(&buf);
                let skip = u64::from(len) - to_read as u64 + 4;
                if !seek_rel(reader, skip) {
                    break;
                }
            }
            // Everything a still needs comes before its data.
            b"IDAT" if actl.is_none() => break,
            b"IDAT" => {
                if !seek_rel(reader, u64::from(len) + 4) {
                    break;
                }
            }
            b"IEND" => break,
            _ => {
                if !seek_rel(reader, u64::from(len) + 4) {
                    break;
                }
            }
        }
    }

    if let Some((num_frames, num_plays)) = actl
        && num_frames > 1
    {
        Sniffed {
            format: ImageFormat::Png,
            animated: true,
            frame_count: Some(num_frames),
            loop_count: Some(num_plays),
            duration: (fctl_count > 0 && total_duration > 0.0).then_some(total_duration),
            orientation,
            tiles: None,
        }
    } else {
        Sniffed::still(ImageFormat::Png, orientation)
    }
}

fn sniff_webp<R: BufRead + Seek>(reader: &mut R, riff_size: u32) -> Sniffed {
    if reader.seek(SeekFrom::Start(12)).is_err() {
        return Sniffed::still(ImageFormat::Webp, 1);
    }
    let riff_end = u64::from(riff_size).saturating_add(8);
    let mut offset = 12u64;
    let mut seen_vp8x = false;
    let mut has_anim = false;
    let mut anim_loops: Option<u32> = None;
    let mut anmf_frames: u32 = 0;
    let mut total_ms: u64 = 0;
    let mut orientation: u8 = 1;

    for _ in 0..MAX_BLOCKS {
        if offset >= riff_end {
            break;
        }
        let mut hdr = [0u8; 8];
        if reader.read_exact(&mut hdr).is_err() {
            break;
        }
        let fourcc = [hdr[0], hdr[1], hdr[2], hdr[3]];
        let chunk_size = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
        let padded = u64::from(chunk_size).saturating_add(u64::from(chunk_size & 1));

        match &fourcc {
            b"VP8X" if chunk_size >= 10 => {
                seen_vp8x = true;
                let mut data = [0u8; 10];
                if reader.read_exact(&mut data).is_err() {
                    break;
                }
                let flags = data[0];
                has_anim = (flags & 0x02) != 0;
                let has_exif = (flags & 0x08) != 0;
                if !seek_rel(reader, padded - 10) {
                    break;
                }
                if !has_anim && !has_exif {
                    break;
                }
            }
            b"ANIM" if chunk_size >= 6 => {
                let mut data = [0u8; 6];
                if reader.read_exact(&mut data).is_err() {
                    break;
                }
                anim_loops = Some(u32::from(u16::from_le_bytes([data[4], data[5]])));
                if !seek_rel(reader, padded - 6) {
                    break;
                }
            }
            b"ANMF" if chunk_size >= 16 => {
                let mut data = [0u8; 16];
                if reader.read_exact(&mut data).is_err() {
                    break;
                }
                let dur_ms =
                    u32::from(data[12]) | (u32::from(data[13]) << 8) | (u32::from(data[14]) << 16);
                anmf_frames = anmf_frames.saturating_add(1);
                total_ms = total_ms.saturating_add(u64::from(dur_ms));
                if !seek_rel(reader, padded - 16) {
                    break;
                }
            }
            b"EXIF" => {
                let to_read = (chunk_size as usize).min(MAX_EXIF_BYTES);
                let mut buf = vec![0u8; to_read];
                if reader.read_exact(&mut buf).is_err() {
                    break;
                }
                orientation = parse_tiff_orientation(&buf);
                if !seek_rel(reader, padded - to_read as u64) {
                    break;
                }
            }
            b"VP8 " | b"VP8L" if !seen_vp8x => break,
            _ => {
                if !seek_rel(reader, padded) {
                    break;
                }
            }
        }
        offset = offset.saturating_add(8).saturating_add(padded);
    }

    if has_anim {
        Sniffed {
            format: ImageFormat::Webp,
            animated: true,
            frame_count: (anmf_frames > 0).then_some(anmf_frames),
            loop_count: anim_loops,
            duration: (total_ms > 0).then(|| total_ms as f64 / 1000.0),
            orientation,
            tiles: None,
        }
    } else {
        Sniffed::still(ImageFormat::Webp, orientation)
    }
}

#[cfg(test)]
mod tests;
