//! The size, alpha and depth a picture file says in its headers. Every read is small and bounded,
//! whatever the size of the file.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::common::binary::bytes::{Endian, be16, be32, le32};
use crate::image::convert;
use crate::image::format::ImageFormat;
use crate::image::heif;

/// The start of a file, where all but a few formats say what they are.
const HEAD: u64 = 64 * 1024;
/// Most chunks, markers or blocks walked.
const MAX_STEPS: usize = 4096;

fn le16(bytes: &[u8], at: usize) -> Option<u16> {
    bytes
        .get(at..at + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
}

/// What the headers say of the picture as it is stored.
#[derive(Debug, Default)]
pub(super) struct Header {
    pub(super) size: Option<(u32, u32)>,
    pub(super) transparent: Option<bool>,
    pub(super) sixteen: bool,
    /// Text chunks of a PNG, before its picture data.
    pub(super) texts: bool,
    /// A print size of a PNG, with its unit.
    pub(super) density: bool,
}

impl Header {
    fn new(size: Option<(u32, u32)>, transparent: bool, sixteen: bool) -> Self {
        Self {
            size,
            transparent: Some(transparent),
            sixteen,
            ..Self::default()
        }
    }

    /// Only the size is known.
    fn sized(size: Option<(u32, u32)>) -> Self {
        Self {
            size,
            ..Self::default()
        }
    }
}

/// The `n` bytes of `file` at `at`, or fewer where it ends.
fn read_at(file: &mut File, at: u64, n: u64) -> Option<Vec<u8>> {
    file.seek(SeekFrom::Start(at)).ok()?;
    let mut bytes = Vec::new();
    file.take(n).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// What the headers of the picture of `path`, of `format`, say. A JPEG is read elsewhere: its
/// segments also tell of what is lost.
pub(super) fn read(path: &Path, format: ImageFormat) -> Header {
    read_of(path, format).unwrap_or_default()
}

/// The print size the headers of a JPEG (its JFIF segment) or a TIFF give, in pixels for each metre
/// across and down the picture as it is stored.
pub(super) fn print_size(path: &Path, format: ImageFormat) -> Option<(u32, u32)> {
    let mut file = File::open(path).ok()?;
    let head = read_at(&mut file, 0, HEAD)?;
    // Dots for each inch or centimetre, as a fraction, to dots for each metre.
    let metres = |(dots, of): (u32, u32), inches: bool| {
        let per = if inches { 10_000.0 / 254.0 } else { 100.0 };
        let value = (f64::from(dots) / f64::from(of) * per).round();
        (value >= 1.0 && value <= f64::from(u32::MAX)).then_some(value as u32)
    };
    let (x, y, inches) = match format {
        ImageFormat::Jpeg => jfif_density(&head)?,
        ImageFormat::Tiff => tiff_density(&mut file, &head)?,
        _ => return None,
    };
    metres(x, inches).zip(metres(y, inches))
}

/// Two densities and whether their unit is the inch, else the centimetre.
type Density = ((u32, u32), (u32, u32), bool);

fn jfif_density(h: &[u8]) -> Option<Density> {
    let mut at = 2;
    for _ in 0..MAX_STEPS {
        let (&0xFF, &marker) = (h.get(at)?, h.get(at + 1)?) else {
            return None;
        };
        // The scan starts.
        if marker == 0xDA {
            break;
        }
        let len = usize::from(be16(h, at + 2)?);
        let data = h.get(at + 4..at + 2 + len)?;
        if marker == 0xE0 && data.starts_with(b"JFIF\0") {
            let unit = *data.get(7)?;
            // Unit 0 gives only the shape of a pixel.
            let dots = |at| Some((u32::from(be16(data, at)?), 1));
            return matches!(unit, 1 | 2)
                .then_some(())
                .and_then(|()| Some((dots(8)?, dots(10)?, unit == 1)));
        }
        at = at.checked_add(2 + len)?;
    }
    None
}

fn tiff_density(file: &mut File, h: &[u8]) -> Option<Density> {
    let (entries, order, big) = directory(file, h)?;
    let (mut x, mut y, mut unit) = (None, None, 2);
    for (tag, kind, _, value) in entries {
        // A RATIONAL, which only the entry of a BigTIFF holds itself.
        let mut fraction = || {
            let bytes = if big {
                value.clone()
            } else {
                read_at(file, order.u32(&value, 0)?.into(), 8)?
            };
            let (dots, of) = (order.u32(&bytes, 0)?, order.u32(&bytes, 4)?);
            (kind == 5 && of > 0).then_some((dots, of))
        };
        match tag {
            282 => x = fraction(),
            283 => y = fraction(),
            296 => unit = order.u16(&value, 0)?,
            _ => {}
        }
    }
    // Unit 1 is none.
    matches!(unit, 2 | 3)
        .then_some(())
        .and_then(|()| Some((x?, y?, unit == 2)))
}

fn read_of(path: &Path, format: ImageFormat) -> Option<Header> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let head = read_at(&mut file, 0, HEAD)?;
    let h = head.as_slice();
    let pair = |w: Option<u32>, h: Option<u32>| w.zip(h).filter(|&(w, h)| w > 0 && h > 0);
    let wide = |v: Option<u16>| v.map(u32::from);
    Some(match format {
        ImageFormat::Jpeg => return None,
        ImageFormat::Png => png(h)?,
        ImageFormat::Gif => Header::new(
            pair(wide(le16(h, 6)), wide(le16(h, 8))),
            gif_transparent(h),
            false,
        ),
        ImageFormat::Webp => webp(h)?,
        ImageFormat::Bmp => bmp(h)?,
        ImageFormat::Tiff => tiff(&mut file, h)?,
        ImageFormat::JpegXr => jpeg_xr(&mut file, h)?,
        ImageFormat::Heif | ImageFormat::Avif => {
            let found = heif::header(&mut file, len)?;
            Header::new(found.size, found.alpha, found.deep)
        }
        ImageFormat::Ico | ImageFormat::Cur => ico(h)?,
        ImageFormat::Tga => {
            let alpha = h.get(17)? & 0x0F != 0 || h.get(16) == Some(&32) || h.get(7) == Some(&32);
            Header::new(pair(wide(le16(h, 12)), wide(le16(h, 14))), alpha, false)
        }
        ImageFormat::Qoi => Header::new(pair(be32(h, 4), be32(h, 8)), h.get(12) == Some(&4), false),
        ImageFormat::Psd => Header::new(
            pair(be32(h, 18), be32(h, 14)),
            be16(h, 12)? > 3,
            be16(h, 22)? > 8,
        ),
        ImageFormat::Pnm => pnm(h)?,
        ImageFormat::Dds => Header::sized(pair(le32(h, 16), le32(h, 12))),
        ImageFormat::Jpeg2000 => jpeg_2000(h)?,
        ImageFormat::Pcx => {
            let side = |from: usize, to: usize| {
                Some(u32::from(le16(h, to)?.checked_sub(le16(h, from)?)?) + 1)
            };
            Header::new(pair(side(4, 8), side(6, 10)), false, false)
        }
        ImageFormat::Sgi => Header::new(
            pair(wide(be16(h, 6)), wide(be16(h, 8))),
            matches!(be16(h, 10)?, 2 | 4),
            *h.get(3)? == 2,
        ),
        ImageFormat::SunRaster => Header::new(pair(be32(h, 4), be32(h, 8)), false, false),
        ImageFormat::Xbm => Header::new(xbm(h), false, false),
        ImageFormat::JpegLs => {
            // The start of frame of JPEG-LS: precision, height, width.
            let at = h.windows(2).position(|w| w == [0xFF, 0xF7])?;
            Header::sized(pair(wide(be16(h, at + 7)), wide(be16(h, at + 5))))
        }
        ImageFormat::Xwd => {
            // The second word is the version, 7, which tells the byte order.
            let big = be32(h, 4)? == 7;
            let word = |at| if big { be32(h, at) } else { le32(h, at) };
            Header::sized(pair(word(16), word(20)))
        }
        ImageFormat::JpegXl => {
            let found = convert::jxl_header(path)?;
            Header::new(Some(found.size), found.alpha, found.deep)
        }
        ImageFormat::Svg => Header::sized(convert::svg_size(path)),
        // Developed or embedded, the picture is no larger than the sensor's, and has 8 bits.
        ImageFormat::Raw => Header::new(convert::raw_size(path), false, false),
        // Refused before this.
        ImageFormat::Exr | ImageFormat::Hdr | ImageFormat::Dpx => return None,
    })
}

fn png(h: &[u8]) -> Option<Header> {
    let size = be32(h, 16).zip(be32(h, 20));
    let (depth, color) = (*h.get(24)?, *h.get(25)?);
    let mut alpha = matches!(color, 4 | 6);
    let (mut texts, mut density) = (false, false);
    // A palette or a colour made transparent is said before the picture data.
    let mut at = 8;
    for _ in 0..MAX_STEPS {
        let Some(name) = h.get(at + 4..at + 8) else {
            break;
        };
        if name == b"IDAT" {
            break;
        }
        alpha |= name == b"tRNS";
        let data = h.get(at + 8..).unwrap_or_default();
        // The XMP packet is told apart from the texts.
        texts |= matches!(name, b"tEXt" | b"zTXt" | b"iTXt")
            && !data.starts_with(b"XML:com.adobe.xmp\0");
        density |= name == b"pHYs" && data.get(8) == Some(&1);
        at = at.checked_add(12 + be32(h, at)? as usize)?;
    }
    Some(Header {
        texts,
        density,
        ..Header::new(size, alpha, depth == 16)
    })
}

/// Whether a graphic control extension before the first frame names a transparent colour.
fn gif_transparent(h: &[u8]) -> bool {
    let Some(&flags) = h.get(10) else {
        return false;
    };
    let table = if flags & 0x80 != 0 {
        3usize << ((flags & 7) + 1)
    } else {
        0
    };
    let mut at = 13 + table;
    for _ in 0..MAX_STEPS {
        match (h.get(at), h.get(at + 1)) {
            (Some(0x21), Some(0xF9)) => return h.get(at + 3).is_some_and(|f| f & 1 != 0),
            (Some(0x21), Some(_)) => {
                at += 2;
                while let Some(&n) = h.get(at) {
                    at += 1 + usize::from(n);
                    if n == 0 {
                        break;
                    }
                }
            }
            _ => return false,
        }
    }
    false
}

fn webp(h: &[u8]) -> Option<Header> {
    let side = |at: usize| Some(le32(h, at)? & 0x00FF_FFFF);
    Some(match h.get(12..16)? {
        b"VP8X" => Header::new(
            Some((side(24)? + 1, (le32(h, 26)? >> 8) + 1)),
            h.get(20)? & 0x10 != 0,
            false,
        ),
        b"VP8L" => {
            let bits = le32(h, 21)?;
            let size = ((bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1);
            Header::new(Some(size), bits & (1 << 28) != 0, false)
        }
        b"VP8 " => {
            let size = (le16(h, 26)? & 0x3FFF, le16(h, 28)? & 0x3FFF);
            Header::new(Some((size.0.into(), size.1.into())), false, false)
        }
        _ => return None,
    })
}

fn bmp(h: &[u8]) -> Option<Header> {
    let info = le32(h, 14)?;
    let (width, height, depth) = if info == 12 {
        (le16(h, 18)?.into(), le16(h, 20)?.into(), le16(h, 24)?)
    } else {
        // A negative height says the rows go downwards.
        let height = (le32(h, 22)? as i32).unsigned_abs();
        (le32(h, 18)?, height, le16(h, 28)?)
    };
    // Only the longer headers have a mask for alpha; without it the fourth byte is unused.
    let alpha = depth == 32 && info >= 56 && le32(h, 66)? != 0;
    Some(Header::new(Some((width, height)), alpha, false))
}

/// An entry of a directory: tag, kind, count and value bytes.
type Entry = (u16, u16, u64, Vec<u8>);

/// The entries of the first directory of a TIFF-like file,
/// with the byte order and whether it is a BigTIFF.
fn directory(file: &mut File, h: &[u8]) -> Option<(Vec<Entry>, Endian, bool)> {
    let (order, big, at) = tiff_start(h)?;
    let (entries, _) = directory_at(file, order, big, at)?;
    Some((entries, order, big))
}

/// Directories of a TIFF looked at for further pages.
const MAX_PAGES: usize = 64;

/// Whether the TIFF at `path` has a page after the first: a further directory that is not a
/// smaller version of a picture, a thumbnail or a transparency mask.
pub(super) fn has_pages(path: &Path) -> bool {
    let more = || {
        let mut file = File::open(path).ok()?;
        let head = read_at(&mut file, 0, 16).or_else(|| read_at(&mut file, 0, 8))?;
        let (order, big, at) = tiff_start(&head)?;
        let (_, mut next) = directory_at(&mut file, order, big, at)?;
        for _ in 0..MAX_PAGES {
            if next == 0 {
                break;
            }
            let (entries, after) = directory_at(&mut file, order, big, next)?;
            let value = |wanted: u16| {
                let (_, kind, _, value) = entries.iter().find(|e| e.0 == wanted)?;
                if *kind == 3 {
                    order.u16(value, 0).map(u32::from)
                } else {
                    order.u32(value, 0)
                }
            };
            let reduced = value(254).is_some_and(|v| v & 0b101 != 0) || value(255) == Some(2);
            // Where the JPEG of a thumbnail starts.
            if !reduced && value(513).is_none() && value(256).is_some() {
                return Some(true);
            }
            next = after;
        }
        Some(false)
    };
    more().unwrap_or(false)
}

/// The byte order of a TIFF-like file, whether it is a BigTIFF and where its first directory is.
fn tiff_start(h: &[u8]) -> Option<(Endian, bool, u64)> {
    let order =
        Endian::of_tiff(h).or_else(|| h.starts_with(b"II\xBC").then_some(Endian::Little))?;
    let big = order.u16(h, 2)? == 43;
    let at = if big {
        long(order, h.get(8..16)?)?
    } else {
        order.u32(h, 4)?.into()
    };
    Some((order, big, at))
}

/// The eight bytes of a number of a BigTIFF.
fn long(order: Endian, bytes: &[u8]) -> Option<u64> {
    let (a, b) = (order.u32(bytes, 0)?, order.u32(bytes, 4)?);
    Some(match order {
        Endian::Little => u64::from(b) << 32 | u64::from(a),
        Endian::Big => u64::from(a) << 32 | u64::from(b),
    })
}

/// The entries of the directory at `at`, and where the next one is; 0 for none.
fn directory_at(file: &mut File, order: Endian, big: bool, at: u64) -> Option<(Vec<Entry>, u64)> {
    let (count_len, entry_len) = if big { (8, 20) } else { (2, 12) };
    let count_bytes = read_at(file, at, count_len)?;
    let count = if big {
        long(order, &count_bytes)?
    } else {
        order.u16(&count_bytes, 0)?.into()
    };
    let count = count.min(MAX_STEPS as u64);
    let entries = read_at(file, at.checked_add(count_len)?, count * entry_len)?;
    let mut out = Vec::new();
    for entry in entries.chunks_exact(entry_len as usize) {
        let (tag, kind) = (order.u16(entry, 0)?, order.u16(entry, 2)?);
        let (values, value) = if big {
            (long(order, &entry[4..12])?, &entry[12..])
        } else {
            (order.u32(entry, 4)?.into(), &entry[8..])
        };
        out.push((tag, kind, values, value.to_vec()));
    }
    let after = at.checked_add(count_len + count * entry_len)?;
    let next = read_at(file, after, if big { 8 } else { 4 }).and_then(|b| {
        if big {
            long(order, &b)
        } else {
            order.u32(&b, 0).map(u64::from)
        }
    });
    Some((out, next.unwrap_or(0)))
}

fn tiff(file: &mut File, h: &[u8]) -> Option<Header> {
    let (entries, order, big) = directory(file, h)?;
    let (mut width, mut height, mut alpha, mut sixteen) = (None, None, false, false);
    for (tag, kind, count, value) in entries {
        // A SHORT or a LONG.
        let number = || {
            if kind == 3 {
                order.u16(&value, 0).map(u32::from)
            } else {
                order.u32(&value, 0)
            }
        };
        match tag {
            256 => width = number(),
            257 => height = number(),
            258 => {
                // The bits of every channel, elsewhere when they do not fit the entry.
                let bits = if count * 2 <= value.len() as u64 {
                    order.u16(&value, 0)
                } else {
                    let at = if big { None } else { order.u32(&value, 0) };
                    at.and_then(|at| read_at(file, at.into(), 2))
                        .and_then(|b| order.u16(&b, 0))
                };
                sixteen = bits.is_some_and(|b| b > 8);
            }
            // Extra samples that are alpha, associated or not.
            338 => alpha = matches!(order.u16(&value, 0), Some(1 | 2)),
            _ => {}
        }
    }
    Some(Header::new(width.zip(height), alpha, sixteen))
}

fn jpeg_xr(file: &mut File, h: &[u8]) -> Option<Header> {
    let (entries, order, _) = directory(file, h)?;
    let of = |wanted: u16| {
        entries
            .iter()
            .find(|e| e.0 == wanted)
            .and_then(|e| match e.1 {
                1 => e.3.first().copied().map(u32::from),
                3 => order.u16(&e.3, 0).map(u32::from),
                _ => order.u32(&e.3, 0),
            })
    };
    Some(Header::sized(of(0xBC80).zip(of(0xBC81))))
}

/// The largest picture of an icon or cursor, whose sides of 0 mean 256.
fn ico(h: &[u8]) -> Option<Header> {
    let count = usize::from(le16(h, 4)?).min(MAX_STEPS);
    let side = |v: u8| if v == 0 { 256 } else { u32::from(v) };
    let size = (0..count)
        .map_while(|i| h.get(6 + i * 16..8 + i * 16))
        .map(|e| (side(e[0]), side(e[1])))
        .max_by_key(|&(w, h)| w * h);
    Some(Header::new(size, true, false))
}

fn pnm(h: &[u8]) -> Option<Header> {
    let text = String::from_utf8_lossy(&h[..h.len().min(4096)]);
    let mut words = text
        .lines()
        .map(|line| line.split('#').next().unwrap_or_default())
        .flat_map(str::split_ascii_whitespace);
    let magic = words.next()?;
    if magic == "P7" {
        let mut found = std::collections::HashMap::new();
        while let Some(key) = words.next() {
            if key == "ENDHDR" {
                break;
            }
            found.insert(key, words.next()?);
        }
        let number = |key| found.get(key).and_then(|v: &&str| v.parse::<u32>().ok());
        return Some(Header::new(
            number("WIDTH").zip(number("HEIGHT")),
            found.get("TUPLTYPE").is_some_and(|t| t.ends_with("_ALPHA")),
            number("MAXVAL").is_some_and(|v| v > 255),
        ));
    }
    let mut number = || words.next()?.parse::<u32>().ok();
    let (width, height) = (number()?, number()?);
    // Bitmaps have no largest value.
    let largest = match magic {
        "P1" | "P4" => 1,
        _ => number()?,
    };
    Some(Header::new(Some((width, height)), false, largest > 255))
}

fn jpeg_2000(h: &[u8]) -> Option<Header> {
    // A JP2 file holds the codestream in a box; the size is in the `ihdr` box before it.
    if let Some(at) = h.windows(4).position(|w| w == b"ihdr") {
        let size = be32(h, at + 8).zip(be32(h, at + 4));
        let depth = (h.get(at + 14)? & 0x7F) + 1;
        return Some(Header {
            size,
            transparent: None,
            sixteen: depth > 8,
            ..Header::default()
        });
    }
    // The start of the codestream: the size less the offset of the picture, and the first depth.
    let side = |size: usize, offset: usize| be32(h, size)?.checked_sub(be32(h, offset)?);
    let components = be16(h, 40)?;
    Some(Header::new(
        side(8, 16).zip(side(12, 20)),
        matches!(components, 2 | 4),
        (h.get(42)? & 0x7F) + 1 > 8,
    ))
}

fn xbm(h: &[u8]) -> Option<(u32, u32)> {
    let text = String::from_utf8_lossy(&h[..h.len().min(4096)]);
    let of = |suffix: &str| {
        text.lines().find_map(|line| {
            let mut words = line.strip_prefix("#define")?.split_ascii_whitespace();
            let name = words.next()?;
            name.ends_with(suffix).then(|| words.next()?.parse().ok())?
        })
    };
    of("_width").zip(of("_height"))
}
