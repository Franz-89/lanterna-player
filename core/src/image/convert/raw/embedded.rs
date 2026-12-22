//! The JPEG pictures a camera file carries inside (previews and thumbnails), found by their bytes.

use std::io::{self, Write};
use std::ops::Range;

use crate::image::orientation::find_tiff_orientation;

/// Marker segments (and scan headers) one picture may have before it is taken for damaged.
const MAX_SEGMENTS: usize = 512;
/// Marker segments walked over a whole file: this many, and one more for each 32 bytes of it. A
/// file made to have long chains of segments from every start ends the search here instead of
/// costing more than a pass over its bytes.
const BASE_BUDGET: usize = 4096;

/// A complete baseline or progressive JPEG found in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Embedded {
    /// Where the picture sits in the file, from its SOI to the end of its EOI.
    pub(super) range: Range<usize>,
    pub(super) width: u32,
    pub(super) height: u32,
    /// The EXIF orientation (`1..=8`) the picture holds itself.
    pub(super) orientation: Option<u8>,
}

impl Embedded {
    pub(super) fn long_side(&self) -> u32 {
        self.width.max(self.height)
    }

    fn pixels(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

/// The picture with the most pixels among the JPEGs in `bytes`. One pass over the bytes: the next
/// search starts where a picture ends, and a try that fails ends at the first byte that does not
/// fit, so a file made of false starts costs a few steps for each and no rescans.
pub(super) fn largest(bytes: &[u8]) -> Option<Embedded> {
    let mut best: Option<Embedded> = None;
    let mut from = 0;
    let mut budget = BASE_BUDGET + bytes.len() / 32;
    while budget > 0
        && let Some(start) = find_start(bytes, from)
    {
        match picture_at(bytes, start, &mut budget) {
            Some(found) => {
                from = found.range.end;
                if best.as_ref().is_none_or(|b| found.pixels() > b.pixels()) {
                    best = Some(found);
                }
            }
            None => from = start + 1,
        }
    }
    best
}

/// The first `FF D8 FF` (a JPEG start) at or after `from`.
fn find_start(bytes: &[u8], from: usize) -> Option<usize> {
    let mut at = from.checked_add(1)?;
    while let Some(off) = bytes.get(at..)?.iter().position(|&b| b == 0xD8) {
        let soi = at + off;
        if bytes.get(soi - 1) == Some(&0xFF) && bytes.get(soi + 1) == Some(&0xFF) {
            return Some(soi - 1);
        }
        at = soi + 1;
    }
    None
}

/// Walks the JPEG that starts at `start`: its marker segments up to a frame header of a kind
/// decoders show (8 bit, one or three components, never lossless data), then each scan and the
/// entropy data in it, to the EOI. `None` for anything else, a picture cut short included.
fn picture_at(bytes: &[u8], start: usize, budget: &mut usize) -> Option<Embedded> {
    let mut at = start + 2;
    let mut size = None;
    let mut orientation = None;
    for _ in 0..MAX_SEGMENTS {
        *budget = budget.checked_sub(1)?;
        if *bytes.get(at)? != 0xFF {
            return None;
        }
        while *bytes.get(at)? == 0xFF {
            at += 1;
        }
        let code = *bytes.get(at)?;
        at += 1;
        match code {
            0xD9 => {
                let (width, height) = size?;
                return Some(Embedded {
                    range: start..at,
                    width,
                    height,
                    orientation,
                });
            }
            0x00 | 0x01 | 0xD0..=0xD8 => return None,
            _ => {}
        }
        let length = usize::from(u16::from_be_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]));
        let payload = bytes.get(at + 2..at.checked_add(length)?)?;
        match code {
            0xC0..=0xC2 => {
                if size.is_some() {
                    return None;
                }
                size = Some(frame_size(payload)?);
            }
            // The other frame types: lossless (the sensor data of many files), arithmetic, hierarchical.
            0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => return None,
            0xE1 if orientation.is_none() => {
                orientation = payload
                    .strip_prefix(b"Exif\0\0")
                    .and_then(find_tiff_orientation);
            }
            _ => {}
        }
        at += length;
        if code == 0xDA {
            size?;
            at = end_of_scan(bytes, at)?;
        }
    }
    None
}

/// `(width, height)` of a frame header payload, for 8 bit pictures of one or three components.
fn frame_size(payload: &[u8]) -> Option<(u32, u32)> {
    let [precision, h0, h1, w0, w1, components, ..] = *payload else {
        return None;
    };
    let height = u32::from(u16::from_be_bytes([h0, h1]));
    let width = u32::from(u16::from_be_bytes([w0, w1]));
    (precision == 8 && matches!(components, 1 | 3) && width > 0 && height > 0)
        .then_some((width, height))
}

/// Where the entropy data that starts at `at` ends: the next marker that is not a stuffed byte,
/// a restart or a fill byte.
fn end_of_scan(bytes: &[u8], mut at: usize) -> Option<usize> {
    loop {
        at += bytes.get(at..)?.iter().position(|&b| b == 0xFF)?;
        match *bytes.get(at + 1)? {
            0x00 | 0xD0..=0xD7 => at += 2,
            0xFF => at += 1,
            _ => return Some(at),
        }
    }
}

/// The TIFF payload of an EXIF block that holds only `orientation`.
pub(super) fn exif_tiff(orientation: u8) -> [u8; 26] {
    let mut tiff = [0u8; 26];
    tiff[..8].copy_from_slice(b"MM\0\x2A\0\0\0\x08");
    // One entry: tag 0x0112, type SHORT, count 1, the value in the first two bytes.
    tiff[8..22].copy_from_slice(&[0, 1, 0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, orientation, 0, 0]);
    tiff
}

/// Writes the picture `found` in `bytes`. With `orientation`, an EXIF block that holds it goes
/// right after the SOI, so the usual orientation code finds it.
pub(super) fn write(
    bytes: &[u8],
    found: &Embedded,
    orientation: Option<u8>,
    out: &mut impl Write,
) -> io::Result<()> {
    let jpeg = &bytes[found.range.clone()];
    let Some(orientation) = orientation else {
        return out.write_all(jpeg);
    };
    let mut segment = Vec::with_capacity(36);
    segment.extend_from_slice(&[0xFF, 0xE1, 0, 34]);
    segment.extend_from_slice(b"Exif\0\0");
    segment.extend_from_slice(&exif_tiff(orientation));
    out.write_all(&jpeg[..2])?;
    out.write_all(&segment)?;
    out.write_all(&jpeg[2..])
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::image::orientation::jpeg_orientation;

    fn segment(code: u8, payload: &[u8]) -> Vec<u8> {
        let mut out = vec![0xFF, code];
        out.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
        out.extend_from_slice(payload);
        out
    }

    fn frame(code: u8, precision: u8, width: u16, height: u16, components: u8) -> Vec<u8> {
        let mut payload = vec![precision];
        payload.extend_from_slice(&height.to_be_bytes());
        payload.extend_from_slice(&width.to_be_bytes());
        payload.push(components);
        payload.extend(std::iter::repeat_n(0u8, usize::from(components) * 3));
        segment(code, &payload)
    }

    fn exif_block(orientation: Option<u8>) -> Vec<u8> {
        let mut payload = b"Exif\0\0".to_vec();
        match orientation {
            Some(o) => payload.extend_from_slice(&exif_tiff(o)),
            // An empty IFD.
            None => payload.extend_from_slice(b"MM\0\x2A\0\0\0\x08\0\0\0\0\0\0"),
        }
        segment(0xE1, &payload)
    }

    /// A JPEG with the given segments between its SOI and its scan, `data` as entropy data.
    fn jpeg_with(before: &[Vec<u8>], sof: Vec<u8>, data: &[u8]) -> Vec<u8> {
        let mut out = vec![0xFF, 0xD8];
        for part in before {
            out.extend_from_slice(part);
        }
        out.extend_from_slice(&segment(0xDB, &[0; 65]));
        out.extend_from_slice(&sof);
        out.extend_from_slice(&segment(0xC4, &[0; 17]));
        out.extend_from_slice(&segment(0xDA, &[1, 1, 0, 0, 63, 0]));
        out.extend_from_slice(data);
        out.extend_from_slice(&[0xFF, 0xD9]);
        out
    }

    fn jpeg(width: u16, height: u16) -> Vec<u8> {
        jpeg_with(&[], frame(0xC0, 8, width, height, 3), &[0x12, 0x34])
    }

    #[test]
    fn finds_a_picture_among_other_bytes_with_its_size() {
        let picture = jpeg(640, 480);
        let mut file = vec![0xAB; 1000];
        let start = file.len();
        file.extend_from_slice(&picture);
        file.extend_from_slice(&[0xCD; 77]);
        let found = largest(&file).unwrap();
        assert_eq!(found.range, start..start + picture.len());
        assert_eq!((found.width, found.height), (640, 480));
        assert_eq!(found.orientation, None);
    }

    #[test]
    fn takes_the_picture_with_the_most_pixels_and_skips_nested_thumbnails() {
        let thumbnail = jpeg(160, 120);
        let preview = jpeg_with(
            &[segment(0xE2, &thumbnail)],
            frame(0xC2, 8, 1920, 1280, 3),
            &[1, 2, 3],
        );
        let tiny = jpeg(320, 240);
        let mut file = tiny.clone();
        file.extend_from_slice(&[0; 50]);
        let preview_at = file.len();
        file.extend_from_slice(&preview);
        file.extend_from_slice(&thumbnail);
        let found = largest(&file).unwrap();
        assert_eq!(found.range, preview_at..preview_at + preview.len());
        assert_eq!((found.width, found.height), (1920, 1280));
    }

    #[test]
    fn a_picture_inside_another_is_found_when_the_outer_one_is_cut_short() {
        let inner = jpeg(800, 600);
        let mut outer = jpeg_with(&[segment(0xE2, &inner)], frame(0xC0, 8, 4000, 3000, 3), &[]);
        outer.truncate(outer.len() - 2);
        let found = largest(&outer).unwrap();
        assert_eq!((found.width, found.height), (800, 600));
    }

    #[test]
    fn a_truncated_picture_is_not_one() {
        let mut cut = jpeg(640, 480);
        cut.truncate(cut.len() - 2);
        assert_eq!(largest(&cut), None);
        let mut half = jpeg(640, 480);
        half.truncate(half.len() / 2);
        assert_eq!(largest(&half), None);
        assert_eq!(largest(&[0xFF, 0xD8, 0xFF]), None);
        assert_eq!(largest(&[]), None);
    }

    #[test]
    fn frames_decoders_do_not_show_are_ignored() {
        // Lossless (the sensor data of many camera files), 12 bit, four components, arithmetic.
        for (code, precision, components) in
            [(0xC3, 8, 1), (0xC0, 12, 3), (0xC0, 8, 4), (0xC9, 8, 3)]
        {
            let data = jpeg_with(&[], frame(code, precision, 9000, 6000, components), &[7]);
            assert_eq!(largest(&data), None, "{code:#x} {precision} {components}");
        }
        // A small good picture still wins over a big lossless one.
        let mut file = jpeg_with(&[], frame(0xC3, 8, 9000, 6000, 1), &[7]);
        file.extend_from_slice(&jpeg(100, 50));
        assert_eq!(largest(&file).map(|f| f.width), Some(100));
        // One component is a picture too.
        let grey = jpeg_with(&[], frame(0xC1, 8, 30, 20, 1), &[7]);
        assert_eq!(largest(&grey).map(|f| (f.width, f.height)), Some((30, 20)));
    }

    #[test]
    fn walks_stuffed_bytes_restarts_and_progressive_scans_to_the_end() {
        let data = [0x11, 0xFF, 0x00, 0x22, 0xFF, 0xD0, 0x33, 0x44, 0xFF];
        let mut picture = jpeg_with(&[], frame(0xC2, 8, 64, 48, 3), &data);
        // A second scan after another table, as a progressive picture has.
        picture.truncate(picture.len() - 2);
        picture.extend_from_slice(&segment(0xC4, &[0; 17]));
        picture.extend_from_slice(&segment(0xDA, &[1, 1, 0, 1, 5, 0]));
        picture.extend_from_slice(&[0x55, 0xFF, 0x00, 0x66, 0xFF, 0xD9]);
        let mut file = picture.clone();
        file.extend_from_slice(&[0xEE; 9]);
        let found = largest(&file).unwrap();
        assert_eq!(found.range, 0..picture.len());
    }

    #[test]
    fn reads_the_orientation_the_picture_holds() {
        let own = |o| {
            largest(&jpeg_with(
                &[exif_block(o)],
                frame(0xC0, 8, 20, 10, 3),
                &[1],
            ))
            .unwrap()
            .orientation
        };
        assert_eq!(own(Some(6)), Some(6));
        assert_eq!(own(Some(1)), Some(1));
        assert_eq!(own(None), None);
        assert_eq!(largest(&jpeg(20, 10)).unwrap().orientation, None);
    }

    #[test]
    fn writes_the_picture_as_it_is_or_with_an_orientation_block_after_the_soi() {
        let picture = jpeg(320, 200);
        let mut file = vec![1, 2, 3];
        file.extend_from_slice(&picture);
        file.push(9);
        let found = largest(&file).unwrap();

        let mut plain = Vec::new();
        write(&file, &found, None, &mut plain).unwrap();
        assert_eq!(plain, picture);

        for orientation in 2..=8u8 {
            let mut turned = Vec::new();
            write(&file, &found, Some(orientation), &mut turned).unwrap();
            assert_eq!(turned.len(), picture.len() + 36);
            assert_eq!(&turned[..2], &[0xFF, 0xD8]);
            assert_eq!(&turned[38..], &picture[2..]);
            let again = largest(&turned).unwrap();
            assert_eq!((again.width, again.height), (320, 200));
            assert_eq!(again.orientation, Some(orientation));
            assert_eq!(
                jpeg_orientation(&mut std::io::Cursor::new(&turned)),
                orientation
            );
        }
    }

    #[test]
    fn a_hostile_file_of_false_starts_is_walked_once() {
        let began = Instant::now();
        let mut hostile = Vec::new();
        while hostile.len() < 8 * 1024 * 1024 {
            hostile.extend_from_slice(&[0xFF, 0xD8, 0xFF]);
        }
        assert_eq!(largest(&hostile), None);
        // Starts that parse to a scan and then never end: each stops at the next start.
        let mut scans = Vec::new();
        while scans.len() < 4 * 1024 * 1024 {
            scans.extend_from_slice(&[0xFF, 0xD8]);
            scans.extend_from_slice(&frame(0xC0, 8, 10, 10, 3));
            scans.extend_from_slice(&segment(0xDA, &[1, 1, 0, 0, 63, 0]));
            scans.extend_from_slice(&[0x11; 40]);
        }
        assert_eq!(largest(&scans), None);
        // One scan with no end, and starts after it hidden in what it holds.
        let mut deep = jpeg_with(&[], frame(0xC0, 8, 10, 10, 3), &[]);
        deep.truncate(deep.len() - 2);
        for _ in 0..100_000 {
            deep.extend_from_slice(&[0xFF, 0xD8, 0xFF, 0xE0, 0xFF, 0x00]);
        }
        assert_eq!(largest(&deep), None);
        assert!(
            began.elapsed() < Duration::from_secs(5),
            "took {:?}",
            began.elapsed()
        );
    }
}
