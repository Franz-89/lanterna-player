//! The trailer of an Insta360 file: metadata record, calibration and camera model.

use super::*;

/// Parses a calibration string such as
/// `2_1482.470_1513.140_1518.280_0.492_-1.413_-178.142_1482.010_4550.000_1515.690_-0.543_-1.860_-0.179_6080_3040_3113`:
/// the lens count (must be 2), six numbers per lens (radius, cx, cy, three angles), the equirectangular
/// width and height, and optionally one more integer (ignored).
pub fn parse_calibration(s: &str) -> Option<Calibration> {
    let parts: Vec<&str> = s.trim().split('_').collect();
    if !(15..=16).contains(&parts.len()) || parts[0] != "2" {
        return None;
    }
    let mut nums = [0.0f64; 12];
    for (slot, p) in nums.iter_mut().zip(&parts[1..13]) {
        let v: f64 = p.parse().ok()?;
        if !v.is_finite() {
            return None;
        }
        *slot = v;
    }
    let dim = |p: &str| -> Option<u32> {
        let v: u32 = p.parse().ok()?;
        (v > 0 && v <= 1 << 20).then_some(v)
    };
    let eq_width = dim(parts[13])?;
    let eq_height = dim(parts[14])?;
    if let Some(extra) = parts.get(15) {
        extra.parse::<i64>().ok()?;
    }
    let lens = |n: &[f64]| LensCalibration {
        radius: n[0],
        cx: n[1],
        cy: n[2],
        angles: [n[3], n[4], n[5]],
    };
    Some(Calibration {
        lenses: [lens(&nums[0..6]), lens(&nums[6..12])],
        eq_width,
        eq_height,
    })
}

/// Reads the trailer of the file at `path`; `None` when it has none or it cannot be read.
pub fn read_trailer(path: &Path) -> Option<TrailerInfo> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    read_trailer_reader(&mut f, len)
}

/// [`read_trailer`] on any seekable source of `len` bytes.
pub fn read_trailer_reader<R: Read + Seek>(r: &mut R, len: u64) -> Option<TrailerInfo> {
    let footer = read_at(r, len.checked_sub(FOOTER_LEN)?, FOOTER_LEN, len)?;
    if &footer[40..72] != MAGIC {
        return None;
    }
    let size = u64::from(u32::from_le_bytes(footer[32..36].try_into().ok()?));
    let version = u32::from_le_bytes(footer[36..40].try_into().ok()?);
    if size < FOOTER_LEN || size > len || size > MAX_TRAILER {
        return None;
    }
    let mut info = TrailerInfo {
        model: None,
        calibration: None,
        version,
    };
    // Preferred: walk the record descriptors backwards and parse the metadata protobuf.
    if let Some(data) = find_metadata(r, len, size) {
        let (model, calibration) = parse_metadata(&data);
        info.model = model;
        info.calibration = calibration;
    }
    // Fallback: scan the ends of the trailer for the strings themselves.
    if info.model.is_none() || info.calibration.is_none() {
        let (model, calibration) = scan_trailer(r, len, size);
        if info.model.is_none() {
            info.model = model;
        }
        if info.calibration.is_none() {
            info.calibration = calibration;
        }
    }
    Some(info)
}

/// Walks the descriptors back from the footer and returns the metadata record's data.
fn find_metadata<R: Read + Seek>(r: &mut R, len: u64, size: u64) -> Option<Vec<u8>> {
    let mut offset = FOOTER_LEN + 6;
    for _ in 0..MAX_RECORDS {
        if offset > size {
            return None;
        }
        let d = read_at(r, len - offset, 6, len)?;
        let id = d[1];
        let rec = u64::from(u32::from_le_bytes(d[2..6].try_into().ok()?));
        if offset + rec > size {
            return None;
        }
        if id == RECORD_METADATA {
            if rec == 0 || rec > MAX_METADATA {
                return None;
            }
            return read_at(r, len - offset - rec, rec, len);
        }
        offset += rec + 6;
    }
    None
}

/// Model and calibration out of the metadata protobuf (fields 2 and 5).
fn parse_metadata(data: &[u8]) -> (Option<String>, Option<Calibration>) {
    let mut model = None;
    let mut calibration = None;
    let mut pos = 0usize;
    while pos < data.len() {
        let Some((tag, n)) = varint(data, pos) else {
            break;
        };
        pos += n;
        let field = tag >> 3;
        match tag & 7 {
            0 => match varint(data, pos) {
                Some((_, n)) => pos += n,
                None => break,
            },
            1 => pos += 8,
            5 => pos += 4,
            2 => {
                let Some((l, n)) = varint(data, pos) else {
                    break;
                };
                pos += n;
                let Some(end) = usize::try_from(l).ok().and_then(|l| pos.checked_add(l)) else {
                    break;
                };
                let Some(bytes) = data.get(pos..end) else {
                    break;
                };
                pos = end;
                if let Ok(s) = std::str::from_utf8(bytes) {
                    match field {
                        2 if model.is_none() && !s.is_empty() => model = Some(s.to_owned()),
                        5 if calibration.is_none() => calibration = parse_calibration(s),
                        _ => {}
                    }
                }
            }
            _ => break,
        }
    }
    (model, calibration)
}

pub(super) fn varint(b: &[u8], mut pos: usize) -> Option<(u64, usize)> {
    let start = pos;
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *b.get(pos)?;
        pos += 1;
        v |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some((v, pos - start));
        }
    }
    None
}

/// Last resort: looks for the calibration string (`*` + length + `2_...`) and for `Insta360 ...` in
/// the first and last [`SCAN_WINDOW`] bytes of the trailer.
fn scan_trailer<R: Read + Seek>(
    r: &mut R,
    len: u64,
    size: u64,
) -> (Option<String>, Option<Calibration>) {
    let start = len - size;
    let body = size - FOOTER_LEN;
    let mut windows = Vec::new();
    if body <= 2 * SCAN_WINDOW {
        windows.push((start, body));
    } else {
        windows.push((start, SCAN_WINDOW));
        windows.push((start + body - SCAN_WINDOW, SCAN_WINDOW));
    }
    let mut model = None;
    let mut calibration = None;
    for (pos, n) in windows {
        let Some(buf) = read_at(r, pos, n, len) else {
            continue;
        };
        if model.is_none() {
            model = scan_model(&buf);
        }
        if calibration.is_none() {
            calibration = scan_calibration(&buf);
        }
    }
    (model, calibration)
}

fn scan_calibration(buf: &[u8]) -> Option<Calibration> {
    let mut i = 0;
    while i + 4 <= buf.len() {
        if buf[i] == b'*' && buf[i + 2] == b'2' && buf[i + 3] == b'_' {
            let n = usize::from(buf[i + 1]);
            if let Some(s) = buf
                .get(i + 2..i + 2 + n)
                .and_then(|b| std::str::from_utf8(b).ok())
                && let Some(c) = parse_calibration(s)
            {
                return Some(c);
            }
        }
        i += 1;
    }
    None
}

fn scan_model(buf: &[u8]) -> Option<String> {
    const KEY: &[u8] = b"Insta360 ";
    // "Insta360 " followed by 2..=32 printable ASCII characters, then a non-printable byte (the next
    // protobuf tag) or the end of the buffer.
    buf.windows(KEY.len())
        .enumerate()
        .filter(|(_, w)| *w == KEY)
        .find_map(|(at, _)| {
            let tail = &buf[at + KEY.len()..];
            let n = tail
                .iter()
                .take_while(|b| (0x20..0x7f).contains(*b))
                .count();
            let name = std::str::from_utf8(&tail[..n]).ok()?.trim_end();
            (2..=32)
                .contains(&name.len())
                .then(|| format!("Insta360 {name}"))
        })
}
