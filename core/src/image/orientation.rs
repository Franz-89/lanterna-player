//! EXIF orientation parsing (JPEG APP1, PNG `eXIf`, WebP `EXIF`) and clockwise rotation mapping.

use std::io::{BufRead, Seek, SeekFrom};

/// Upper bound on TIFF IFD0 entries inspected while searching for the Orientation tag.
const MAX_IFD_ENTRIES: usize = 256;
/// Upper bound on JPEG marker segments walked before giving up.
const MAX_JPEG_MARKERS: usize = 256;
/// Maximum EXIF payload read into memory (JPEG APP1 segments are at most 65 533 bytes).
pub(crate) const MAX_EXIF_BYTES: usize = 65_536;

const TAG_ORIENTATION: u16 = 0x0112;
const TIFF_SHORT: u16 = 3;

/// Clockwise rotation in degrees for an EXIF orientation `1..=8`.
///
/// Uses the exact rotation table mpv reports for orientations 1..=8 (including mirrored ones:
/// 1→0, 2→180, 3→180, 4→0, 5→90, 6→90, 7→270, 8→270). Callers only need whether width and
/// height swap (90 or 270), because mpv applies the EXIF transform itself.
pub fn rotation(orientation: u8) -> u32 {
    match orientation {
        1 | 4 => 0,
        2 | 3 => 180,
        5 | 6 => 90,
        7 | 8 => 270,
        _ => 0,
    }
}

/// The TIFF payload of an EXIF block that holds only `orientation`: what a PNG's `eXIf` chunk or a
/// JPEG's APP1 carries for a picture whose pixels are not turned upright.
pub(crate) fn exif_tiff(orientation: u8) -> [u8; 26] {
    let mut tiff = [0u8; 26];
    tiff[..8].copy_from_slice(b"MM\0\x2A\0\0\0\x08");
    // One entry: tag 0x0112, type SHORT, count 1, the value in the first two bytes.
    tiff[8..22].copy_from_slice(&[0, 1, 0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, orientation, 0, 0]);
    tiff
}

/// Parses the EXIF Orientation tag (`0x0112`) from a raw TIFF payload (with an optional leading
/// `Exif\0\0` header). Returns `1` when absent or malformed.
pub(crate) fn parse_tiff_orientation(raw: &[u8]) -> u8 {
    find_tiff_orientation(raw).unwrap_or(1)
}

/// The EXIF Orientation (`1..=8`) a raw TIFF payload (with an optional leading `Exif\0\0` header)
/// holds: `None` when it has none or a malformed one.
pub(crate) fn find_tiff_orientation(raw: &[u8]) -> Option<u8> {
    let data = raw.strip_prefix(b"Exif\0\0").unwrap_or(raw);
    if data.len() < 8 {
        return None;
    }
    let big_endian = match &data[0..2] {
        b"II" => false,
        b"MM" => true,
        _ => return None,
    };
    let read_u16 = |off: usize| -> Option<u16> {
        let bytes: [u8; 2] = data.get(off..off.checked_add(2)?)?.try_into().ok()?;
        Some(if big_endian {
            u16::from_be_bytes(bytes)
        } else {
            u16::from_le_bytes(bytes)
        })
    };
    let read_u32 = |off: usize| -> Option<u32> {
        let bytes: [u8; 4] = data.get(off..off.checked_add(4)?)?.try_into().ok()?;
        Some(if big_endian {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        })
    };
    if read_u16(2) != Some(42) {
        return None;
    }
    let ifd0 = read_u32(4).and_then(|o| usize::try_from(o).ok())?;
    let entry_count = read_u16(ifd0)?;
    let count = usize::from(entry_count).min(MAX_IFD_ENTRIES);
    for i in 0..count {
        let Some(entry) = ifd0
            .checked_add(2)
            .and_then(|base| base.checked_add(i.checked_mul(12)?))
        else {
            break;
        };
        let Some(tag) = read_u16(entry) else {
            break;
        };
        if tag == TAG_ORIENTATION {
            let field_type = read_u16(entry + 2);
            let value_count = read_u32(entry + 4);
            if field_type == Some(TIFF_SHORT)
                && value_count == Some(1)
                && let Some(val) = read_u16(entry + 8)
                && (1..=8).contains(&val)
            {
                return Some(val as u8);
            }
            return None;
        }
    }
    None
}

/// Reads the EXIF orientation from a JPEG stream positioned at the start of the file.
/// Walks marker segments with seeks over payloads and stops at SOS or EOI.
pub(crate) fn jpeg_orientation<R: BufRead + Seek>(reader: &mut R) -> u8 {
    if reader.seek(SeekFrom::Start(2)).is_err() {
        return 1;
    }
    for _ in 0..MAX_JPEG_MARKERS {
        let mut b = [0u8; 1];
        // Find the 0xFF marker prefix, skipping any padding bytes.
        loop {
            if reader.read_exact(&mut b).is_err() {
                return 1;
            }
            if b[0] == 0xFF {
                break;
            }
        }
        let marker = loop {
            if reader.read_exact(&mut b).is_err() {
                return 1;
            }
            if b[0] != 0xFF {
                break b[0];
            }
        };
        // End of headers / stream or stuffed byte.
        if marker == 0x00 || marker == 0xD9 || marker == 0xDA {
            return 1;
        }
        // Standalone markers with no length field (TEM, RST0..RST7, SOI).
        if marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            continue;
        }
        let mut len_bytes = [0u8; 2];
        if reader.read_exact(&mut len_bytes).is_err() {
            return 1;
        }
        let seg_len = u16::from_be_bytes(len_bytes);
        if seg_len < 2 {
            return 1;
        }
        let payload_len = usize::from(seg_len - 2);
        if marker == 0xE1 && payload_len >= 14 {
            let to_read = payload_len.min(MAX_EXIF_BYTES);
            let mut buf = vec![0u8; to_read];
            if reader.read_exact(&mut buf).is_err() {
                return 1;
            }
            if buf.starts_with(b"Exif\0\0") {
                return parse_tiff_orientation(&buf[6..]);
            }
            let remaining = payload_len - to_read;
            if remaining > 0 && reader.seek(SeekFrom::Current(remaining as i64)).is_err() {
                return 1;
            }
        } else if reader.seek(SeekFrom::Current(payload_len as i64)).is_err() {
            return 1;
        }
    }
    1
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn tiff_with_orientation(big_endian: bool, orientation: u16) -> Vec<u8> {
        let u16_b = |v: u16| {
            if big_endian {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            }
        };
        let u32_b = |v: u32| {
            if big_endian {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            }
        };
        let mut out = Vec::new();
        out.extend_from_slice(if big_endian { b"MM" } else { b"II" });
        out.extend_from_slice(&u16_b(42));
        out.extend_from_slice(&u32_b(8)); // IFD0 offset
        out.extend_from_slice(&u16_b(1)); // 1 entry
        out.extend_from_slice(&u16_b(TAG_ORIENTATION));
        out.extend_from_slice(&u16_b(TIFF_SHORT));
        out.extend_from_slice(&u32_b(1));
        out.extend_from_slice(&u16_b(orientation));
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(&u32_b(0)); // next IFD
        out
    }

    #[test]
    fn rotation_matches_measured_mpv_table() {
        let expected = [0, 180, 180, 0, 90, 90, 270, 270];
        for (i, &deg) in expected.iter().enumerate() {
            assert_eq!(rotation((i + 1) as u8), deg, "orientation {}", i + 1);
        }
        assert_eq!(rotation(0), 0);
        assert_eq!(rotation(9), 0);
    }

    #[test]
    fn parses_tiff_orientation_in_both_byte_orders() {
        for big_endian in [false, true] {
            for orient in 1..=8u16 {
                let tiff = tiff_with_orientation(big_endian, orient);
                assert_eq!(parse_tiff_orientation(&tiff), orient as u8);
            }
            // Out-of-range orientation falls back to 1.
            assert_eq!(
                parse_tiff_orientation(&tiff_with_orientation(big_endian, 9)),
                1
            );
            assert_eq!(
                parse_tiff_orientation(&tiff_with_orientation(big_endian, 0)),
                1
            );
        }
    }

    #[test]
    fn tells_an_absent_orientation_from_a_first_one() {
        assert_eq!(
            find_tiff_orientation(&tiff_with_orientation(true, 1)),
            Some(1)
        );
        assert_eq!(
            find_tiff_orientation(&tiff_with_orientation(false, 9)),
            None
        );
        assert_eq!(find_tiff_orientation(b"II*\0\x08\0\0\0\0\0\0\0\0\0"), None);
        assert_eq!(find_tiff_orientation(b""), None);
    }

    #[test]
    fn parses_exif_prefix_and_handles_damaged_tiff() {
        let mut with_prefix = b"Exif\0\0".to_vec();
        with_prefix.extend_from_slice(&tiff_with_orientation(false, 6));
        assert_eq!(parse_tiff_orientation(&with_prefix), 6);
        assert_eq!(parse_tiff_orientation(b""), 1);
        assert_eq!(parse_tiff_orientation(b"II\x2a\x00\xff\xff\xff\xff"), 1);
        assert_eq!(parse_tiff_orientation(b"ZZ\x00\x2a\x00\x00\x00\x08"), 1);
    }

    #[test]
    fn reads_jpeg_app1_skipping_earlier_segments() {
        let mut jpg = vec![0xFF, 0xD8];
        // APP0 JFIF (length 6 -> 4 payload bytes).
        jpg.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x06, b'J', b'F', b'I', b'F']);
        // Non-EXIF APP1 (e.g. XMP).
        jpg.extend_from_slice(&[0xFF, 0xE1, 0x00, 0x10]);
        jpg.extend_from_slice(b"http://ns.adob");
        // EXIF APP1.
        let tiff = tiff_with_orientation(true, 8);
        let len = (2 + 6 + tiff.len()) as u16;
        jpg.extend_from_slice(&[0xFF, 0xE1]);
        jpg.extend_from_slice(&len.to_be_bytes());
        jpg.extend_from_slice(b"Exif\0\0");
        jpg.extend_from_slice(&tiff);
        jpg.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x02, 0xFF, 0xD9]);
        let mut cursor = Cursor::new(jpg);
        assert_eq!(jpeg_orientation(&mut cursor), 8);
    }
}
