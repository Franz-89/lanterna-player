//! Insta360 `.insv` / `.lrv` files: trailer metadata, lens calibration and lens layout.
//!
//! An `.insv` is an ordinary MP4 followed by a proprietary trailer. This module reads the little that
//! is needed to show the file as a 360-degree panorama: the camera model, the per-lens calibration
//! string and how the two lenses are stored (two files, two tracks, or both circles side by side).
//!
//! Trailer layout (the format is documented by the MIT/Apache-2.0 `telemetry-parser` project by
//! Adrian Eddy, `src/insta360/`, which was used as a reference; this is an independent
//! implementation):
//!
//! ```text
//! ... records ... | 32 bytes padding | u32 LE trailer length | u32 LE version | 32-byte ASCII magic
//! ```
//!
//! The trailer length covers the whole trailer including these 72 footer bytes. Each record is
//! followed (not preceded) by a 6-byte descriptor `format u8, id u8, size u32 LE`, so the records are
//! walked backwards from the footer. Record id 1 is the metadata, a protobuf message
//! (format 1) with string fields 1 = serial number, 2 = camera type ("Insta360 X3"),
//! 3 = firmware and 5 = the calibration string (see [`parse_calibration`]).
//!
//! Nothing here can fail loudly: every reader returns `None` on garbage, truncated or oversized
//! input, and the amount read is bounded (a trailer read takes at most 8 MiB: a 1 MiB metadata record plus two 3 MiB scan windows).

use std::fs::File;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use crate::projection::{box_header, children, read_at, BoxHdr, MAX_STEPS};

/// Magic closing every Insta360 trailer.
const MAGIC: &[u8; 32] = b"8db42d694ccc418790edff439fe026bf";
/// Padding (32) + length (4) + version (4) + magic (32).
const FOOTER_LEN: u64 = 72;
/// Largest trailer accepted.
const MAX_TRAILER: u64 = 256 * 1024 * 1024;
/// Largest metadata record read.
const MAX_METADATA: u64 = 1024 * 1024;
/// Records walked at most (one per record type).
const MAX_RECORDS: usize = 256;
/// Bytes read from each end of the trailer by the fallback scan.
const SCAN_WINDOW: u64 = 3 * 1024 * 1024;
/// Record id of the metadata protobuf.
const RECORD_METADATA: u8 = 1;

/// Per-lens calibration: the lens circle (radius and centre, pixels) and three angles (degrees).
///
/// In the string the radius comes FIRST, then the centre: `radius_cx_cy_a1_a2_a3`. This was established
/// on the real files: the centres of the more detailed lens model that the same trailers carry (the
/// `2_<xi>_<fx>_<fy>_<cx>_<cy>_...` variant) equal the second and third numbers, and lens 1's second
/// number is offset by the lens side (`eq_height`): the sensor space holds the two lens images side by
/// side, lens 1 on the right. See [`crate::projection::DualFisheye::from_calibration`] for the angles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LensCalibration {
    pub radius: f64,
    pub cx: f64,
    pub cy: f64,
    pub angles: [f64; 3],
}

/// The calibration string of a clip.
#[derive(Debug, Clone, PartialEq)]
pub struct Calibration {
    /// Raw sensor-space values as written in the file.
    pub lenses: [LensCalibration; 2],
    pub eq_width: u32,
    pub eq_height: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrailerInfo {
    pub model: Option<String>,
    pub calibration: Option<Calibration>,
    pub version: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Layout {
    /// Two files, one lens each. `twin` is the other file of the pair (exists on disk), or `None` if missing.
    ///
    /// `primary` is always the `_00_` file when it exists. When the user opened the `_10_` file and its
    /// `_00_` partner is missing, `primary` is the opened file and `twin` is `None`.
    PairOfFiles { primary: PathBuf, twin: Option<PathBuf> },
    /// One file with two video tracks (one lens each).
    TwoTracks,
    /// One video track holding both circles side by side (LRV preview).
    SideBySide,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VideoTrack {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InsvInfo {
    pub layout: Layout,
    /// Read from the primary (`_00_`) file.
    pub trailer: Option<TrailerInfo>,
    /// Of the opened file, in file order, excluding cover/thumbnail tracks (mjpeg/png sample entries).
    pub video_tracks: Vec<VideoTrack>,
    /// The opened file (or the primary, for a pair) has an audio (`soun`) track.
    pub has_audio: bool,
}

impl Calibration {
    /// The calibration of `lens` (0 or 1) for an encoded video whose lens image is `video_side` pixels
    /// square. In the sensor space each lens image is `eq_height` square and lens 1 sits `eq_height`
    /// to the right of lens 0, so lens 1's `cx` has `eq_height` subtracted before everything is scaled
    /// by `video_side / eq_height`. Angles are not scaled. A `lens` above 1 is treated as 1.
    pub fn scaled(&self, lens: usize, video_side: u32) -> LensCalibration {
        let l = self.in_own_image(lens);
        let s = f64::from(video_side) / f64::from(self.eq_height);
        LensCalibration { radius: l.radius * s, cx: l.cx * s, cy: l.cy * s, angles: l.angles }
    }

    /// The calibration of `lens` (0 or 1; above 1 is treated as 1) in the sensor space, with lens 1's
    /// offset of one lens side (`eq_height`) removed so the centre lies inside the lens's own image.
    /// The one place that knows about that offset.
    pub fn in_own_image(&self, lens: usize) -> LensCalibration {
        let lens = lens.min(1);
        let l = self.lenses[lens];
        let cx = if lens == 1 { l.cx - f64::from(self.eq_height) } else { l.cx };
        LensCalibration { cx, ..l }
    }
}

/// Whether the extension is `insv` or `lrv` (case-insensitive).
pub fn is_insta360_name(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("insv") || e.eq_ignore_ascii_case("lrv"))
}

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
    let lens = |n: &[f64]| LensCalibration { radius: n[0], cx: n[1], cy: n[2], angles: [n[3], n[4], n[5]] };
    Some(Calibration { lenses: [lens(&nums[0..6]), lens(&nums[6..12])], eq_width, eq_height })
}

/// The name-based partner of a `..._00_NNN.insv` / `..._10_NNN.insv` file (`_00_` <-> `_10_`). The
/// returned path is not checked against the disk. `None` for LRV and any other name.
pub fn twin_of(path: &Path) -> Option<PathBuf> {
    let (_, flipped) = pair_parts(path)?;
    Some(path.with_file_name(flipped))
}

/// The file that stands for a pair in playlists, resume and the recent list: the `_00_` file when
/// `path` is the `_10_` file of a pair and its `_00_` partner exists on disk, else `path` itself.
pub fn primary_of(path: &Path) -> PathBuf {
    match pair_parts(path) {
        Some((false, other)) => {
            let primary = path.with_file_name(other);
            if primary.is_file() { primary } else { path.to_path_buf() }
        }
        _ => path.to_path_buf(),
    }
}

/// Whether `path` is the `_10_` file of a pair, the one holding lens 2.
pub fn is_second_lens_file(path: &Path) -> bool {
    matches!(pair_parts(path), Some((false, _)))
}

/// The full-quality recording an LRV preview belongs to: `LRV_<date>_<time>_11_NNN.insv` (or `.lrv`)
/// maps to `VID_<date>_<time>_00_NNN.insv` in the same folder. The returned path is not checked against
/// the disk. `None` for any other name.
pub fn lrv_original_of(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    let (stem, ext) = name.rsplit_once('.')?;
    if !(ext.eq_ignore_ascii_case("insv") || ext.eq_ignore_ascii_case("lrv")) {
        return None;
    }
    let (head, digits) = stem.rsplit_once('_')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (head, lens) = head.rsplit_once('_')?;
    if lens != "11" || !head.get(..4)?.eq_ignore_ascii_case("LRV_") || head.len() == 4 {
        return None;
    }
    Some(path.with_file_name(format!("VID_{}_00_{digits}.insv", &head[4..])))
}

/// The LRV preview that sits next to the full-quality recording `original` (`VID_<date>_<time>_00_NNN.insv`):
/// the file `LRV_<date>_<time>_11_NNN.insv` or `.lrv` of the same folder, matched with
/// [`lrv_original_of`] and ignoring letter case. `None` when there is no such file.
pub fn lrv_of(original: &Path) -> Option<PathBuf> {
    let wanted = original.file_name()?.to_str()?;
    let dir = original.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    // A folder of recordings has a few hundred files; the cap only guards against absurd ones.
    std::fs::read_dir(dir).ok()?.take(100_000).filter_map(Result::ok).map(|e| e.path()).find(|candidate| {
        lrv_original_of(candidate)
            .and_then(|o| o.file_name().and_then(|n| n.to_str()).map(|n| n.eq_ignore_ascii_case(wanted)))
            .unwrap_or(false)
            && candidate.is_file()
    })
}

/// `(is_primary, partner file name)` for a pair file name.
fn pair_parts(path: &Path) -> Option<(bool, String)> {
    let name = path.file_name()?.to_str()?;
    let (stem, ext) = name.rsplit_once('.')?;
    if !ext.eq_ignore_ascii_case("insv") {
        return None;
    }
    let (head, digits) = stem.rsplit_once('_')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (head, lens) = head.rsplit_once('_')?;
    let (primary, other) = match lens {
        "00" => (true, "10"),
        "10" => (false, "00"),
        _ => return None,
    };
    if head.is_empty() {
        return None;
    }
    Some((primary, format!("{head}_{other}_{digits}.{ext}")))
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
    let mut info = TrailerInfo { model: None, calibration: None, version };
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
        let Some((tag, n)) = varint(data, pos) else { break };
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
                let Some((l, n)) = varint(data, pos) else { break };
                pos += n;
                let Some(end) = usize::try_from(l).ok().and_then(|l| pos.checked_add(l)) else { break };
                let Some(bytes) = data.get(pos..end) else { break };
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

fn varint(b: &[u8], mut pos: usize) -> Option<(u64, usize)> {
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
fn scan_trailer<R: Read + Seek>(r: &mut R, len: u64, size: u64) -> (Option<String>, Option<Calibration>) {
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
        let Some(buf) = read_at(r, pos, n, len) else { continue };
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
            if let Some(s) = buf.get(i + 2..i + 2 + n).and_then(|b| std::str::from_utf8(b).ok())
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
    buf.windows(KEY.len()).enumerate().filter(|(_, w)| *w == KEY).find_map(|(at, _)| {
        let tail = &buf[at + KEY.len()..];
        let n = tail.iter().take_while(|b| (0x20..0x7f).contains(*b)).count();
        let name = std::str::from_utf8(&tail[..n]).ok()?.trim_end();
        (2..=32).contains(&name.len()).then(|| format!("Insta360 {name}"))
    })
}

// ---------------------------------------------------------------------------------------------
// MP4 tracks

#[derive(Default)]
struct Mp4Tracks {
    video: Vec<VideoTrack>,
    audio: bool,
}

/// Reads the track list of an MP4 without touching `mdat`: top-level boxes are skipped by size until `moov`.
fn read_tracks<R: Read + Seek>(r: &mut R, len: u64) -> Option<Mp4Tracks> {
    let mut steps = 0usize;
    let mut pos = 0u64;
    while steps < MAX_STEPS {
        steps += 1;
        let h = box_header(r, pos, len, len)?;
        if &h.kind == b"moov" {
            if h.end() > len {
                return None;
            }
            let mut out = Mp4Tracks::default();
            for k in children(r, h.content(), h.end(), len, &mut steps, 64) {
                if &k.kind == b"trak" {
                    read_trak(r, &k, len, &mut steps, &mut out);
                }
            }
            return Some(out);
        }
        pos = h.end();
    }
    None
}

fn read_trak<R: Read + Seek>(r: &mut R, trak: &BoxHdr, len: u64, steps: &mut usize, out: &mut Mp4Tracks) {
    let kids = children(r, trak.content(), trak.end(), len, steps, 32);
    let Some(mdia) = kids.iter().find(|k| &k.kind == b"mdia") else { return };
    let kids = children(r, mdia.content(), mdia.end(), len, steps, 16);
    let Some(hdlr) = kids.iter().find(|k| &k.kind == b"hdlr") else { return };
    // full box (4) + pre_defined (4) + handler_type (4)
    let Some(h) = read_at(r, hdlr.content(), 12, len) else { return };
    match &h[8..12] {
        b"soun" => out.audio = true,
        b"vide" => {
            if let Some(t) = read_video_entry(r, &kids, len, steps) {
                out.video.push(t);
            }
        }
        _ => {}
    }
}

fn read_video_entry<R: Read + Seek>(r: &mut R, mdia_kids: &[BoxHdr], len: u64, steps: &mut usize) -> Option<VideoTrack> {
    let minf = mdia_kids.iter().find(|k| &k.kind == b"minf")?;
    let kids = children(r, minf.content(), minf.end(), len, steps, 16);
    let stbl = kids.iter().find(|k| &k.kind == b"stbl")?;
    let kids = children(r, stbl.content(), stbl.end(), len, steps, 32);
    let stsd = kids.iter().find(|k| &k.kind == b"stsd")?;
    // full box (4) + entry count (4), then the first sample entry.
    let entry = box_header(r, stsd.content() + 8, stsd.end(), len)?;
    // Cover images are tracks too; skip them.
    if matches!(&entry.kind, b"jpeg" | b"mjpg" | b"png ") {
        return None;
    }
    // 6 reserved + 2 data reference index + 16 predefined/reserved, then width and height (u16 BE).
    let b = read_at(r, entry.content() + 24, 4, len)?;
    let width = u32::from(u16::from_be_bytes([b[0], b[1]]));
    let height = u32::from(u16::from_be_bytes([b[2], b[3]]));
    (width > 0 && height > 0).then_some(VideoTrack { width, height })
}

/// Everything the player needs to know about an Insta360 file; `None` when `path` is not one (wrong
/// extension, unreadable, not an MP4, or neither a pair file nor carrying an Insta360 trailer).
///
/// Layout choice: a `..._00_NNN.insv` / `..._10_NNN.insv` name with fewer than two video tracks is a
/// [`Layout::PairOfFiles`]. Any other file is [`Layout::TwoTracks`] with two or more video tracks, otherwise [`Layout::SideBySide`]
/// (the LRV preview, and the best guess for a single odd-shaped track: an `.insv` is always a
/// 360-degree picture, so the caller decides what to do with `video_tracks`).
pub fn inspect(path: &Path) -> Option<InsvInfo> {
    if !is_insta360_name(path) {
        return None;
    }
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let tracks = read_tracks(&mut f, len)?;
    // A `_00_` name with two video tracks is a one-file camera (X4/X5 name their files the same way).
    let pair = pair_parts(path).filter(|_| tracks.video.len() < 2);

    let (layout, trailer, has_audio) = match pair {
        Some((is_primary, _)) => {
            let other = twin_of(path)?;
            let other_exists = other.is_file();
            let (primary, twin) = if is_primary {
                (path.to_path_buf(), other_exists.then_some(other))
            } else if other_exists {
                (other, Some(path.to_path_buf()))
            } else {
                (path.to_path_buf(), None)
            };
            let trailer = if primary == path { read_trailer_reader(&mut f, len) } else { read_trailer(&primary) };
            let audio = tracks.audio || (primary != path && has_audio_track(&primary));
            (Layout::PairOfFiles { primary, twin }, trailer, audio)
        }
        None => {
            let trailer = read_trailer_reader(&mut f, len);
            trailer.as_ref()?;
            let layout = if tracks.video.len() >= 2 { Layout::TwoTracks } else { Layout::SideBySide };
            (layout, trailer, tracks.audio)
        }
    };
    Some(InsvInfo { layout, trailer, video_tracks: tracks.video, has_audio })
}

fn has_audio_track(path: &Path) -> bool {
    let Ok(mut f) = File::open(path) else { return false };
    let Some(len) = f.metadata().ok().map(|m| m.len()) else { return false };
    read_tracks(&mut f, len).is_some_and(|t| t.audio)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn the_second_file_of_a_pair_maps_to_the_first_only_when_the_first_exists() {
        let dir = tempfile::tempdir().unwrap();
        let p = |n: &str| dir.path().join(n);
        for n in ["VID_1_00_001.insv", "VID_1_10_001.insv", "VID_2_10_002.insv"] {
            std::fs::write(p(n), b"x").unwrap();
        }
        assert_eq!(primary_of(&p("VID_1_10_001.insv")), p("VID_1_00_001.insv"));
        assert_eq!(primary_of(&p("VID_1_00_001.insv")), p("VID_1_00_001.insv"));
        assert_eq!(primary_of(&p("VID_2_10_002.insv")), p("VID_2_10_002.insv"));
        assert_eq!(primary_of(&p("LRV_1_11_001.insv")), p("LRV_1_11_001.insv"));
        assert_eq!(primary_of(&p("clip.mp4")), p("clip.mp4"));
    }

    const X2: &str = "2_1482.470_1513.140_1518.280_0.492_-1.413_-178.142_1482.010_4550.000_1515.690_-0.543_-1.860_-0.179_6080_3040_3113";
    const X5: &str = "2_2646.039_2688.390_2703.290_0.372_-0.441_90.142_2651.758_8078.340_2692.770_-0.361_-0.363_89.439_10752_5376_113";
    const ONE_RS: &str = "2_1632.300_1605.970_1629.610_-0.045_-0.138_179.385_1629.170_4870.500_1627.020_0.150_-0.366_0.672_6528_3264_3134";
    const X3: &str = "2_2886.200_2971.070_3001.140_0.050_-0.146_90.082_2896.550_8929.650_2980.540_-0.056_-0.187_90.277_11904_5952_2887";

    fn put_varint(out: &mut Vec<u8>, mut v: usize) {
        while v >= 0x80 {
            out.push((v & 0x7f) as u8 | 0x80);
            v >>= 7;
        }
        out.push(v as u8);
    }

    fn field(out: &mut Vec<u8>, number: u8, s: &str) {
        out.push(number << 3 | 2);
        put_varint(out, s.len());
        out.extend_from_slice(s.as_bytes());
    }

    /// Metadata protobuf: serial (1), model (2), firmware (3), calibration (5).
    fn metadata(model: &str, calib: &str) -> Vec<u8> {
        let mut m = Vec::new();
        field(&mut m, 1, "IAQEB2309WADYA");
        field(&mut m, 2, model);
        field(&mut m, 3, "v1.0.83_build11");
        field(&mut m, 5, calib);
        m
    }

    /// One record: data then its descriptor (`format`, `id`, `size` u32 LE).
    fn record(id: u8, format: u8, data: &[u8]) -> Vec<u8> {
        let mut v = data.to_vec();
        v.extend_from_slice(&[format, id]);
        v.extend_from_slice(&(data.len() as u32).to_le_bytes());
        v
    }

    fn footer(body_len: usize, version: u32) -> Vec<u8> {
        let mut f = vec![0u8; 32];
        f.extend_from_slice(&((body_len + 72) as u32).to_le_bytes());
        f.extend_from_slice(&version.to_le_bytes());
        f.extend_from_slice(MAGIC);
        f
    }

    /// `prefix` bytes standing for the MP4, then the records, then the footer.
    fn with_trailer(prefix: &[u8], records: &[Vec<u8>], version: u32) -> Vec<u8> {
        let body: Vec<u8> = records.concat();
        [prefix.to_vec(), body.clone(), footer(body.len(), version)].concat()
    }

    fn read(b: &[u8]) -> Option<TrailerInfo> {
        read_trailer_reader(&mut Cursor::new(b), b.len() as u64)
    }

    #[test]
    fn trailer_yields_model_calibration_and_version() {
        let recs = [
            record(2, 0, &[7u8; 100]),
            record(1, 1, &metadata("Insta360 X3", X3)),
            record(3, 0, &[1u8; 50]),
            record(10, 0, &[0u8; 35]),
        ];
        let t = read(&with_trailer(&[9u8; 1000], &recs, 3)).expect("trailer");
        assert_eq!(t.version, 3);
        assert_eq!(t.model.as_deref(), Some("Insta360 X3"));
        let c = t.calibration.expect("calibration");
        assert_eq!((c.eq_width, c.eq_height), (11904, 5952));
        assert_eq!(c.lenses[1].cx, 8929.650);
    }

    #[test]
    fn trailer_with_unreadable_descriptors_falls_back_to_scanning() {
        // Garbage descriptor: the walk finds nothing, the scan finds both strings.
        let mut meta = metadata("Insta360 X5", X5);
        meta.extend_from_slice(&[0xff; 20]);
        let body = [meta, vec![0xee; 40]].concat();
        let t = read(&[vec![1u8; 500], body.clone(), footer(body.len(), 3)].concat()).expect("trailer");
        assert_eq!(t.model.as_deref(), Some("Insta360 X5"));
        assert_eq!(t.calibration.expect("calibration").eq_height, 5376);
    }

    #[test]
    fn trailer_without_metadata_still_reports_the_version() {
        let t = read(&with_trailer(&[0u8; 64], &[record(2, 0, &[0u8; 10])], 3)).expect("trailer");
        assert_eq!((t.model, t.calibration, t.version), (None, None, 3));
    }

    #[test]
    fn garbage_truncated_wrong_magic_and_absurd_length_give_none() {
        assert!(read(&[]).is_none());
        assert!(read(&[0u8; 71]).is_none());
        assert!(read(&[0xabu8; 5000]).is_none());
        let good = with_trailer(&[0u8; 100], &[record(1, 1, &metadata("Insta360 X3", X3))], 3);
        // Wrong magic.
        let mut bad = good.clone();
        let n = bad.len();
        bad[n - 1] ^= 1;
        assert!(read(&bad).is_none());
        // Length larger than the file.
        let mut bad = good.clone();
        let n = bad.len();
        bad[n - 40..n - 36].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(read(&bad).is_none());
        // Length smaller than the footer.
        let mut bad = good.clone();
        bad[n - 40..n - 36].copy_from_slice(&10u32.to_le_bytes());
        assert!(read(&bad).is_none());
        // Record size running past the trailer: the walk gives up, the version is still reported.
        let mut bad = good.clone();
        bad[n - 78 + 2..n - 78 + 6].copy_from_slice(&u32::MAX.to_le_bytes());
        let t = read(&bad).expect("trailer");
        assert!(t.calibration.is_some(), "the scan still finds the calibration");
        // Truncated at every length: never a panic.
        for cut in 0..good.len() {
            let _ = read(&good[..cut]);
        }
    }

    #[test]
    fn calibration_of_the_four_real_cameras_parses() {
        let c = parse_calibration(X2).expect("x2");
        assert_eq!((c.eq_width, c.eq_height), (6080, 3040));
        assert_eq!(c.lenses[0], LensCalibration { radius: 1482.470, cx: 1513.140, cy: 1518.280, angles: [0.492, -1.413, -178.142] });
        assert_eq!(c.lenses[1].cx, 4550.0);
        let c = parse_calibration(X5).expect("x5");
        assert_eq!((c.eq_width, c.eq_height), (10752, 5376));
        let c = parse_calibration(ONE_RS).expect("one rs");
        assert_eq!((c.eq_width, c.eq_height), (6528, 3264));
        assert_eq!(c.lenses[1].angles, [0.150, -0.366, 0.672]);
        let c = parse_calibration(X3).expect("x3");
        assert_eq!((c.eq_width, c.eq_height), (11904, 5952));
        // The trailing integer is optional.
        let short = X2.rsplit_once('_').unwrap().0;
        assert_eq!(parse_calibration(short), parse_calibration(X2));
    }

    #[test]
    fn calibration_rejects_anything_else() {
        assert!(parse_calibration("").is_none());
        assert!(parse_calibration("1_1_2_3_4_5_6_7_8_9_10_11_12_13_14").is_none());
        assert!(parse_calibration("3_1482.470_1513.140").is_none());
        assert!(parse_calibration(&X2.replace("6080", "x")).is_none());
        assert!(parse_calibration(&X2.replace("_3040_", "_0_")).is_none());
        assert!(parse_calibration(&format!("{X2}_9")).is_none());
        assert!(parse_calibration(&X2.replace("1513.140", "NaN")).is_none());
    }

    #[test]
    fn scaled_calibration_maps_the_sensor_space_onto_the_video() {
        let c = parse_calibration(X5).unwrap();
        let s = c.scaled(1, 3840);
        let k = 3840.0 / 5376.0;
        assert!((s.cx - (8078.34 - 5376.0) * k).abs() < 1e-9);
        assert!((s.radius - 2651.758 * k).abs() < 1e-9);
        assert!((s.cy - 2692.770 * k).abs() < 1e-9);
        assert_eq!(s.angles, c.lenses[1].angles);
        let s0 = c.scaled(0, 3840);
        assert!((s0.cx - 2688.390 * k).abs() < 1e-9);
        // Out-of-range lens index does not panic.
        assert_eq!(c.scaled(7, 3840), s);
    }

    #[test]
    fn twin_of_swaps_the_lens_number_of_pair_files() {
        let p = Path::new(r"C:\clips\VID_20250901_103740_00_015.insv");
        assert_eq!(twin_of(p), Some(PathBuf::from(r"C:\clips\VID_20250901_103740_10_015.insv")));
        let q = Path::new("VID_20250901_103740_10_015.INSV");
        assert_eq!(twin_of(q), Some(PathBuf::from("VID_20250901_103740_00_015.INSV")));
        assert_eq!(twin_of(Path::new("LRV_20220625_140410_11_008.insv")), None);
        assert_eq!(twin_of(Path::new("LRV_20220625_140410_11_008.lrv")), None);
        assert_eq!(twin_of(Path::new("holiday.insv")), None);
        assert_eq!(twin_of(Path::new("VID_00_015.mp4")), None);
        assert_eq!(twin_of(Path::new("_00_015.insv")), None);
        assert_eq!(twin_of(Path::new("VID_x_00_.insv")), None);
        assert_eq!(twin_of(Path::new("")), None);
    }

    #[test]
    fn an_lrv_preview_maps_to_its_full_quality_recording() {
        let original = PathBuf::from(r"C:\clips\VID_20220625_140410_00_008.insv");
        assert_eq!(lrv_original_of(Path::new(r"C:\clips\LRV_20220625_140410_11_008.insv")), Some(original.clone()));
        assert_eq!(lrv_original_of(Path::new(r"C:\clips\LRV_20220625_140410_11_008.lrv")), Some(original));
        assert_eq!(lrv_original_of(Path::new("lrv_1_2_11_3.LRV")), Some(PathBuf::from("VID_1_2_00_3.insv")));
        assert_eq!(lrv_original_of(Path::new("VID_20220625_140410_00_008.insv")), None);
        assert_eq!(lrv_original_of(Path::new("LRV_20220625_140410_10_008.insv")), None);
        assert_eq!(lrv_original_of(Path::new("LRV__11_008.insv")), None);
        assert_eq!(lrv_original_of(Path::new("LRV_11_008.insv")), None);
        assert_eq!(lrv_original_of(Path::new("LRV_x_11_.insv")), None);
        assert_eq!(lrv_original_of(Path::new("LRV_x_11_8.mp4")), None);
        assert_eq!(lrv_original_of(Path::new("")), None);
    }

    #[test]
    fn the_lrv_next_to_a_recording_is_found_by_date_time_and_number() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("VID_20220625_140410_00_008.insv");
        for name in [
            "VID_20220625_140410_00_008.insv",
            "VID_20220625_140410_10_008.insv",
            "LRV_20220625_140410_11_009.insv",
            "LRV_20220625_150000_11_008.insv",
        ] {
            std::fs::write(dir.path().join(name), b"x").unwrap();
        }
        assert_eq!(lrv_of(&original), None);
        std::fs::write(dir.path().join("LRV_20220625_140410_11_008.insv"), b"x").unwrap();
        assert_eq!(lrv_of(&original), Some(dir.path().join("LRV_20220625_140410_11_008.insv")));
        assert_eq!(lrv_of(&dir.path().join("missing_dir").join("VID_1_2_00_3.insv")), None);
    }

    #[test]
    fn name_check_accepts_insv_and_lrv_in_any_case() {
        assert!(is_insta360_name(Path::new("a.insv")));
        assert!(is_insta360_name(Path::new("a.LRV")));
        assert!(!is_insta360_name(Path::new("a.mp4")));
        assert!(!is_insta360_name(Path::new("insv")));
    }

    // --- synthetic MP4 -------------------------------------------------------------------

    fn bx(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut v = ((8 + payload.len()) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(kind);
        v.extend_from_slice(payload);
        v
    }

    fn full(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        bx(kind, &[&[0u8; 4][..], payload].concat())
    }

    fn trak(handler: &[u8; 4], entry_kind: &[u8; 4], w: u16, h: u16) -> Vec<u8> {
        let mut body = vec![0u8; 24];
        body.extend_from_slice(&w.to_be_bytes());
        body.extend_from_slice(&h.to_be_bytes());
        body.extend_from_slice(&[0u8; 50]);
        let entry = bx(entry_kind, &body);
        let stsd = full(b"stsd", &[&1u32.to_be_bytes()[..], &entry].concat());
        let stbl = bx(b"stbl", &stsd);
        let minf = bx(b"minf", &stbl);
        let hdlr = full(b"hdlr", &[&[0u8; 4][..], handler, &[0u8; 12]].concat());
        let mdia = bx(b"mdia", &[full(b"mdhd", &[0u8; 20]), hdlr, minf].concat());
        bx(b"trak", &[full(b"tkhd", &[0u8; 80]), mdia].concat())
    }

    fn mp4(traks: &[Vec<u8>]) -> Vec<u8> {
        let moov = bx(b"moov", &[full(b"mvhd", &[0u8; 96]), traks.concat()].concat());
        [bx(b"ftyp", b"isom\0\0\0\0isom"), bx(b"mdat", &vec![0u8; 20_000]), moov].concat()
    }

    fn tracks_of(b: &[u8]) -> Option<Mp4Tracks> {
        read_tracks(&mut Cursor::new(b), b.len() as u64)
    }

    #[test]
    fn mp4_with_two_video_tracks_audio_and_a_cover_lists_only_the_videos() {
        let b = mp4(&[
            trak(b"vide", b"hvc1", 3840, 3840),
            trak(b"soun", b"mp4a", 0, 0),
            trak(b"vide", b"mjpg", 1920, 960),
            trak(b"vide", b"hvc1", 3840, 3840),
        ]);
        let t = tracks_of(&b).expect("tracks");
        assert_eq!(t.video, vec![VideoTrack { width: 3840, height: 3840 }; 2]);
        assert!(t.audio);
    }

    #[test]
    fn mp4_without_audio_and_truncated_mp4_do_not_panic() {
        let b = mp4(&[trak(b"vide", b"avc1", 736, 368)]);
        let t = tracks_of(&b).expect("tracks");
        assert_eq!(t.video, vec![VideoTrack { width: 736, height: 368 }]);
        assert!(!t.audio);
        for cut in 0..b.len() {
            let _ = tracks_of(&b[..cut]);
        }
        assert!(tracks_of(&[0xffu8; 300]).is_none());
    }

    #[test]
    fn inspect_classifies_files_on_disk() {
        let dir = std::env::temp_dir().join(format!("lanterna-insta360-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let meta = record(1, 1, &metadata("Insta360 ONE X2", X2));
        let video = |n: usize| mp4(&vec![trak(b"vide", b"avc1", 2880, 2880); n]);
        let with_audio = mp4(&[trak(b"vide", b"avc1", 2880, 2880), trak(b"soun", b"mp4a", 0, 0)]);
        let write = |name: &str, data: Vec<u8>| {
            let p = dir.join(name);
            std::fs::write(&p, data).unwrap();
            p
        };

        // Pair: primary has the trailer.
        let p00 = write("VID_20231218_150323_00_022.insv", with_trailer(&with_audio, std::slice::from_ref(&meta), 3));
        let i = inspect(&p00).expect("pair");
        assert_eq!(i.layout, Layout::PairOfFiles { primary: p00.clone(), twin: None });
        assert!(i.has_audio && i.trailer.is_some());
        let p10 = write("VID_20231218_150323_10_022.insv", with_audio.clone());
        let i = inspect(&p00).unwrap();
        assert_eq!(i.layout, Layout::PairOfFiles { primary: p00.clone(), twin: Some(p10.clone()) });
        // Opening the other lens reports the same primary and its trailer.
        let i = inspect(&p10).unwrap();
        assert_eq!(i.layout, Layout::PairOfFiles { primary: p00.clone(), twin: Some(p10.clone()) });
        assert_eq!(i.trailer.unwrap().model.as_deref(), Some("Insta360 ONE X2"));
        assert_eq!(i.video_tracks.len(), 1);
        std::fs::remove_file(&p00).unwrap();
        let i = inspect(&p10).unwrap();
        assert_eq!(i.layout, Layout::PairOfFiles { primary: p10.clone(), twin: None });
        assert!(i.trailer.is_none());

        // Two tracks in one file.
        // An X5-style name (`_00_`) holding two tracks is one file, not a pair.
        let x5 = write("VID_20250416_143628_00_005.insv", with_trailer(&video(2), std::slice::from_ref(&meta), 3));
        assert_eq!(inspect(&x5).unwrap().layout, Layout::TwoTracks);
        let two = write("VID_20250416_143628_00_005b.insv", with_trailer(&video(2), std::slice::from_ref(&meta), 3));
        assert_eq!(inspect(&two).unwrap().layout, Layout::TwoTracks);
        // Side-by-side preview.
        let lrv = mp4(&[trak(b"vide", b"avc1", 736, 368)]);
        let lrv = write("LRV_20220625_140410_11_008.insv", with_trailer(&lrv, std::slice::from_ref(&meta), 3));
        assert_eq!(inspect(&lrv).unwrap().layout, Layout::SideBySide);
        // Not Insta360: no trailer, wrong extension, missing file.
        let plain = write("plain.insv", video(1));
        assert!(inspect(&plain).is_none());
        let mp4_file = write("clip.mp4", with_trailer(&video(2), &[meta], 3));
        assert!(inspect(&mp4_file).is_none());
        assert!(inspect(&dir.join("absent.insv")).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // --- real files (skipped when the sample folder is missing) --------------------------------

    fn samples() -> Option<PathBuf> {
        let dir = std::env::var_os("LANTERNA_CAMPIONI").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\WebDev\campioni-360"));
        if dir.is_dir() {
            Some(dir)
        } else {
            println!("SKIPPED: sample folder {} not found", dir.display());
            None
        }
    }

    fn timed(p: &Path) -> InsvInfo {
        let t = std::time::Instant::now();
        let i = inspect(p);
        println!("inspect {} took {:?}", p.display(), t.elapsed());
        i.unwrap_or_else(|| panic!("inspect {} failed", p.display()))
    }

    #[test]
    fn real_insta360_files_are_recognised() {
        let Some(dir) = samples() else { return };
        let x3 = dir.join("zenodo").join("VID_20231218_150323_00_022.insv");
        if x3.is_file() {
            let i = timed(&x3);
            assert!(matches!(&i.layout, Layout::PairOfFiles { twin: Some(_), .. }), "{:?}", i.layout);
            let t = i.trailer.expect("trailer");
            assert!(t.calibration.is_some());
            assert_eq!(t.model.as_deref(), Some("Insta360 X3"));
            assert_eq!(i.video_tracks.len(), 1);
            assert!(i.has_audio);
        }
        let x5 = dir.join("insta360-x5").join("VID_20250416_143628_00_005.insv");
        if x5.is_file() {
            let i = timed(&x5);
            assert_eq!(i.layout, Layout::TwoTracks);
            assert_eq!(i.video_tracks, vec![VideoTrack { width: 3840, height: 3840 }; 2]);
            assert_eq!(i.trailer.expect("trailer").model.as_deref(), Some("Insta360 X5"));
        }
        let lrv = dir.join("insta360-oners-1inch").join("LRV_20220625_140410_11_008.insv");
        if lrv.is_file() {
            let i = timed(&lrv);
            assert_eq!(i.layout, Layout::SideBySide);
            assert_eq!(i.video_tracks.len(), 1);
            assert!(i.trailer.expect("trailer").calibration.is_some());
        }
    }
}
