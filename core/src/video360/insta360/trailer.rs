//! The trailer of an Insta360 file: metadata record, calibration and camera model.

use super::*;

/// Record id of the record index that some cameras (X4, X5) write last.
const RECORD_INDEX: u8 = 0;
/// One index entry: id u8, format u8, size u32 LE, offset u32 LE from the start of the trailer.
const INDEX_ENTRY: usize = 10;
/// Largest record index read (one entry per record type).
const MAX_INDEX: u64 = 256 * INDEX_ENTRY as u64;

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

/// Parses an `offset_v3` calibration string (metadata field 54): lens count `2`, 19 fields per
/// lens (`xi_fx_fy_cx_cy_a1_a2_a3_tx_ty_tz_k1_k2_k3_p1_p2_eqW_eqH_id`), and an optional trailing
/// integer.
pub fn parse_offset_v3(s: &str) -> Option<OffsetV3Calibration> {
    let parts: Vec<&str> = s.trim().split('_').collect();
    if !(39..=40).contains(&parts.len()) || parts[0] != "2" {
        return None;
    }
    let dim = |p: &str| -> Option<u32> {
        let v: u32 = p.parse().ok()?;
        (v > 0 && v <= 1 << 20).then_some(v)
    };
    let num = |p: &str| -> Option<f64> {
        let v: f64 = p.parse().ok()?;
        v.is_finite().then_some(v)
    };
    let mut dims = [(0u32, 0u32); 2];
    let mut lenses = Vec::with_capacity(2);
    for (i, d) in dims.iter_mut().enumerate() {
        let b = &parts[1 + i * 19..1 + (i + 1) * 19];
        let mut f = [0.0f64; 16];
        for (slot, p) in f.iter_mut().zip(&b[..16]) {
            *slot = num(p)?;
        }
        if f[0] < 0.0 || f[1] <= 0.0 || f[2] <= 0.0 {
            return None;
        }
        *d = (dim(b[16])?, dim(b[17])?);
        b[18].parse::<i64>().ok()?;
        lenses.push(OffsetV3Lens {
            xi: f[0],
            fx: f[1],
            fy: f[2],
            cx: f[3],
            cy: f[4],
            angles: [f[5], f[6], f[7]],
            translation: [f[8], f[9], f[10]],
            k: [f[11], f[12], f[13]],
            p: [f[14], f[15]],
        });
    }
    if dims[0] != dims[1] {
        return None;
    }
    if let Some(extra) = parts.get(39) {
        extra.parse::<i64>().ok()?;
    }
    Some(OffsetV3Calibration {
        lenses: [lenses[0], lenses[1]],
        eq_width: dims[0].0,
        eq_height: dims[0].1,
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
        offset_v3: None,
        file_group: None,
        window_crop: None,
        fov_type: None,
        focus_sensor: None,
        expect_output_type: None,
        version,
    };
    // Preferred: walk the record descriptors backwards (or the record index) and parse the metadata protobuf.
    if let Some((pos, rec)) = find_record(r, len, size, RECORD_METADATA)
        && rec > 0
        && rec <= MAX_METADATA
        && let Some(data) = read_at(r, pos, rec, len)
    {
        parse_metadata(&data, &mut info);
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

/// Position and size of record `id`: found by walking the descriptors back from the footer, or in
/// the record index when the walk meets one (cameras that write an index may not close every record
/// with a descriptor).
pub(super) fn find_record<R: Read + Seek>(
    r: &mut R,
    len: u64,
    size: u64,
    id: u8,
) -> Option<(u64, u64)> {
    let start = len - size;
    let mut offset = FOOTER_LEN + 6;
    for _ in 0..MAX_RECORDS {
        if offset > size {
            return None;
        }
        let d = read_at(r, len - offset, 6, len)?;
        let rec = u64::from(u32::from_le_bytes(d[2..6].try_into().ok()?));
        if offset + rec > size {
            return None;
        }
        let pos = len - offset - rec;
        if d[1] == id {
            return Some((pos, rec));
        }
        if d[1] == RECORD_INDEX && rec <= MAX_INDEX {
            let index = read_at(r, pos, rec, len)?;
            for e in index.as_chunks::<INDEX_ENTRY>().0 {
                let rec = u64::from(u32::from_le_bytes([e[2], e[3], e[4], e[5]]));
                let at = u64::from(u32::from_le_bytes([e[6], e[7], e[8], e[9]]));
                if e[0] == id && at + rec <= size - FOOTER_LEN {
                    return Some((start + at, rec));
                }
            }
        }
        offset += rec + 6;
    }
    None
}

/// Parses fields out of the metadata protobuf (model, calibration, `offset_v3`, `file_group_info`,
/// `window_crop_info`, `fov_type`, `focusSensor`, `expectOutputType`).
fn parse_metadata(data: &[u8], out: &mut TrailerInfo) {
    let mut pos = 0usize;
    while pos < data.len() {
        let Some((tag, n)) = varint(data, pos) else {
            break;
        };
        pos += n;
        let field = tag >> 3;
        match tag & 7 {
            0 => {
                let Some((v, n)) = varint(data, pos) else {
                    break;
                };
                pos += n;
                match field {
                    47 if out.fov_type.is_none() => out.fov_type = u32::try_from(v).ok(),
                    57 if out.focus_sensor.is_none() => out.focus_sensor = u32::try_from(v).ok(),
                    58 if out.expect_output_type.is_none() => {
                        out.expect_output_type = u32::try_from(v).ok();
                    }
                    _ => {}
                }
            }
            1 => pos = pos.saturating_add(8),
            5 => pos = pos.saturating_add(4),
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
                match field {
                    2 if out.model.is_none() => {
                        if let Ok(s) = std::str::from_utf8(bytes)
                            && !s.is_empty()
                        {
                            out.model = Some(s.to_owned());
                        }
                    }
                    5 if out.calibration.is_none() => {
                        out.calibration =
                            std::str::from_utf8(bytes).ok().and_then(parse_calibration);
                    }
                    26 if out.file_group.is_none() => out.file_group = parse_file_group(bytes),
                    27 if out.window_crop.is_none() => out.window_crop = parse_window_crop(bytes),
                    54 if out.offset_v3.is_none() => {
                        out.offset_v3 = std::str::from_utf8(bytes).ok().and_then(parse_offset_v3);
                    }
                    _ => {}
                }
            }
            _ => break,
        }
    }
}

/// Parses `FileGroupInfo` (metadata field 26: 1 = type, 2 = index, 3 = identify).
fn parse_file_group(data: &[u8]) -> Option<FileGroupInfo> {
    if data.is_empty() {
        return None;
    }
    let mut kind = 0u32;
    let mut index = 0u32;
    let mut identify = None;
    let mut seen = false;
    let mut pos = 0usize;
    while pos < data.len() {
        let (tag, n) = varint(data, pos)?;
        pos += n;
        let field = tag >> 3;
        match tag & 7 {
            0 => {
                let (v, n) = varint(data, pos)?;
                pos += n;
                match field {
                    1 => {
                        kind = u32::try_from(v).ok()?;
                        seen = true;
                    }
                    2 => {
                        index = u32::try_from(v).ok()?;
                        seen = true;
                    }
                    _ => {}
                }
            }
            1 => pos = pos.checked_add(8)?,
            5 => pos = pos.checked_add(4)?,
            2 => {
                let (l, n) = varint(data, pos)?;
                pos += n;
                let end = usize::try_from(l).ok().and_then(|l| pos.checked_add(l))?;
                let bytes = data.get(pos..end)?;
                pos = end;
                if field == 3 {
                    let s = std::str::from_utf8(bytes).ok()?;
                    if !s.is_empty() && identify.is_none() {
                        identify = Some(s.to_owned());
                    }
                    seen = true;
                }
            }
            _ => return None,
        }
        if pos > data.len() {
            return None;
        }
    }
    seen.then_some(FileGroupInfo {
        kind,
        index,
        identify,
    })
}

/// Parses the source width, source height, cropped width and cropped height (fields 1 to 4).
fn parse_window_crop(data: &[u8]) -> Option<WindowCrop> {
    let mut dimensions = [None; 4];
    let mut pos = 0;
    while pos < data.len() {
        let (tag, n) = varint(data, pos)?;
        pos += n;
        match tag & 7 {
            0 => {
                let (v, n) = varint(data, pos)?;
                pos += n;
                let field = tag >> 3;
                if (1..=4).contains(&field) {
                    dimensions[field as usize - 1] = Some(u32::try_from(v).ok()?);
                }
            }
            1 => pos = pos.checked_add(8)?,
            2 => {
                let (len, n) = varint(data, pos)?;
                pos = (pos + n).checked_add(usize::try_from(len).ok()?)?;
            }
            5 => pos = pos.checked_add(4)?,
            _ => return None,
        }
        if pos > data.len() {
            return None;
        }
    }
    let [source_width, source_height, cropped_width, cropped_height] = dimensions;
    Some(WindowCrop {
        source_width: source_width?,
        source_height: source_height?,
        cropped_width: cropped_width?,
        cropped_height: cropped_height?,
    })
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
