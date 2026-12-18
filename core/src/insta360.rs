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
//!
//! [`read_up`] also reads the start of the motion sensor record (id 3) to find which way is up when
//! the recording started; it is separate from [`inspect`] because it reads more (about 1 MiB at
//! most) and only the projection detection, off the UI thread, needs it. [`read_motion`] reads the
//! whole record, gyroscope included, for the continuous levelling ([`crate::horizon`]).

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
    /// square: [`Calibration::in_own_image`] scaled by `video_side / eq_height`. Angles are not
    /// scaled. A `lens` above 1 is treated as 1.
    pub fn scaled(&self, lens: usize, video_side: u32) -> LensCalibration {
        let l = self.in_own_image(lens);
        let s = f64::from(video_side) / f64::from(self.eq_height);
        LensCalibration { radius: l.radius * s, cx: l.cx * s, cy: l.cy * s, angles: l.angles }
    }

    /// The calibration of `lens` (0 or 1; above 1 is treated as 1) in the coordinates of the lens's
    /// own `eq_height` square video image. In the sensor space the lens images sit side by side,
    /// each `eq_width / 2` wide: usually square, but 8000 x 6000 on the X4, whose video keeps the
    /// centred square. So lens 1's `cx` loses one lens width and, when the images are wider than
    /// high, both lose half the surplus width. The one place that knows about those offsets.
    pub fn in_own_image(&self, lens: usize) -> LensCalibration {
        let lens = lens.min(1);
        let l = self.lenses[lens];
        let (width, side) = (f64::from(self.eq_width) / 2.0, f64::from(self.eq_height));
        let shift = if width > side { lens as f64 * width + (width - side) / 2.0 } else { lens as f64 * side };
        LensCalibration { cx: l.cx - shift, ..l }
    }
}

/// Whether the extension is `insv`, `lrv` or `osv` (case-insensitive). `osv` is the DJI Osmo 360
/// dual-fisheye file: it has no Insta360 trailer but is played the same way as a two-track `.insv`.
pub fn is_insta360_name(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("insv") || e.eq_ignore_ascii_case("lrv") || e.eq_ignore_ascii_case("osv"))
}

fn is_osv_name(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("osv"))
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
// Motion sensor: which way is up

/// Record id of the motion sensor samples (accelerometer and gyroscope).
const RECORD_IMU: u8 = 3;
/// Record id of the record index that some cameras (X4, X5) write last.
const RECORD_INDEX: u8 = 0;
/// One index entry: id u8, format u8, size u32 LE, offset u32 LE from the start of the trailer.
const INDEX_ENTRY: usize = 10;
/// Largest record index read (one entry per record type).
const MAX_INDEX: u64 = 256 * INDEX_ENTRY as u64;
/// Most motion samples averaged: at most 16384 * 56 bytes, under 1 MiB.
const MAX_IMU_SAMPLES: u64 = 16_384;
/// Samples read on each side of the estimated first-frame index.
const IMU_SEARCH_MARGIN: u64 = 1024;
/// Seconds of samples averaged, from the first video frame.
const LEVEL_WINDOW_SECS: f64 = 10.0;
/// Seconds of samples per block: block means smooth out vibration before the 1 g test.
const LEVEL_BLOCK_SECS: f64 = 0.1;
/// A block whose mean acceleration is further than this from 1 g (in g) is the camera accelerating.
const ONE_G_TOLERANCE: f64 = 0.1;

/// What the metadata says about the motion samples.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct ImuFormat {
    /// 16-bit samples (`is_raw_gyro`, field 62) rather than doubles.
    raw: bool,
    /// Full scale of the 16-bit accelerometer in g (`gyro_cfg_info.acc_range`, field 65.1).
    acc_range: Option<f64>,
    /// Full scale of the 16-bit gyroscope in degrees per second (`gyro_cfg_info.gyro_range`,
    /// field 65.2).
    gyro_range: Option<f64>,
    /// Time of the first video frame on the sample clock (`first_frame_timestamp`, field 24).
    first_frame: Option<u64>,
}

/// The camera's up direction in the frame of its motion sensor: the mean accelerometer reading over
/// the first [`LEVEL_WINDOW_SECS`] seconds of the video, normalised (at rest an accelerometer reads
/// +1 g pointing up). `None` without usable motion data.
///
/// Record 3 holds one sample per entry, in time order: a u64 LE timestamp, then either three
/// accelerometer and three gyroscope u16 LE values offset by 32768 (`is_raw_gyro`, 20 bytes, scale
/// `acc_range / 32768` g) or six f64 LE values (56 bytes, already in g). The timestamps share the
/// clock of `first_frame_timestamp` (microseconds on the X3, X5 and ONE RS, milliseconds on the
/// ONE X2). The camera's record index (X4, X5) is used to find the record when the descriptors stop.
/// At most about 3 MiB is read, in a handful of reads: the metadata (up to 1 MiB), a window of
/// [`MAX_IMU_SAMPLES`] samples plus a margin of [`IMU_SEARCH_MARGIN`] on each side of the estimated
/// first frame (about 1 MiB with 56-byte samples) and, only when that estimate misses, a binary
/// search of 8-byte reads and one more window of [`MAX_IMU_SAMPLES`] samples.
/// `None` also when the first frame lies after the last sample (the clocks do not match).
pub fn read_up(path: &Path) -> Option<[f64; 3]> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    read_up_reader(&mut f, len)
}

/// [`read_up`] on any seekable source of `len` bytes.
pub fn read_up_reader<R: Read + Seek>(r: &mut R, len: u64) -> Option<[f64; 3]> {
    let footer = read_at(r, len.checked_sub(FOOTER_LEN)?, FOOTER_LEN, len)?;
    if &footer[40..72] != MAGIC {
        return None;
    }
    let size = u64::from(u32::from_le_bytes(footer[32..36].try_into().ok()?));
    if size < FOOTER_LEN || size > len || size > MAX_TRAILER {
        return None;
    }
    let (meta_pos, meta_len) = find_record(r, len, size, RECORD_METADATA)?;
    if meta_len == 0 || meta_len > MAX_METADATA {
        return None;
    }
    let format = parse_imu_format(&read_at(r, meta_pos, meta_len, len)?);
    let (pos, rec_len) = find_record(r, len, size, RECORD_IMU)?;
    let item: u64 = if format.raw { 20 } else { 56 };
    let count = rec_len / item;
    if count < 2 {
        return None;
    }
    let time_at = |r: &mut R, i: u64| -> Option<u64> {
        let b = read_at(r, pos + i * item, 8, len)?;
        Some(u64::from_le_bytes(b.try_into().ok()?))
    };
    let scale = format.acc_range.map(|range| range / 32768.0);
    let read_samples = |r: &mut R, from: u64, n: u64| -> Option<Vec<(u64, [f64; 3])>> {
        Some(parse_imu_samples(&read_at(r, pos + from * item, n * item, len)?, format.raw, scale))
    };
    let (t_first, t_last) = (time_at(r, 0)?, time_at(r, count - 1)?);
    let samples = match format.first_frame {
        // The video starts after the samples end: a clock or unit mismatch, no trustworthy level.
        Some(first) if first > t_last => return None,
        // The samples usually start before the video: begin at the first frame. They come at a
        // steady rate, so one read around the estimated index normally covers it; a binary search
        // (a few dozen 8-byte reads) is the fallback when the estimate misses.
        Some(first) if first > t_first => {
            let guess = ((first - t_first) as f64 / (t_last - t_first) as f64 * (count - 1) as f64) as u64;
            let lo = guess.saturating_sub(IMU_SEARCH_MARGIN).min(count - 1);
            let window = read_samples(r, lo, (count - lo).min(MAX_IMU_SAMPLES + 2 * IMU_SEARCH_MARGIN))?;
            let at = window.partition_point(|(t, _)| *t < first);
            if (at > 0 || lo == 0) && at < window.len() {
                window.into_iter().skip(at).take(MAX_IMU_SAMPLES as usize).collect()
            } else {
                let (mut lo, mut hi) = (0, count - 1);
                for _ in 0..64 {
                    if lo >= hi {
                        break;
                    }
                    let mid = lo + (hi - lo) / 2;
                    if time_at(r, mid)? < first {
                        lo = mid + 1;
                    } else {
                        hi = mid;
                    }
                }
                read_samples(r, lo, (count - lo).min(MAX_IMU_SAMPLES))?
            }
        }
        _ => read_samples(r, 0, count.min(MAX_IMU_SAMPLES))?,
    };
    // Doubles are in g; 16-bit values are in g when the range is known, else in raw units.
    up_from_samples(&samples, !format.raw || scale.is_some())
}

/// The mean direction of the motion samples between `from` and `to` seconds of video, for tests
/// that check a camera's axes at a tilted moment later in a real recording (microsecond clocks only).
#[cfg(test)]
pub(crate) fn up_between(path: &Path, from: f64, to: f64) -> Option<[f64; 3]> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let footer = read_at(&mut f, len.checked_sub(FOOTER_LEN)?, FOOTER_LEN, len)?;
    let size = u64::from(u32::from_le_bytes(footer[32..36].try_into().ok()?));
    let (meta_pos, meta_len) = find_record(&mut f, len, size, RECORD_METADATA)?;
    let format = parse_imu_format(&read_at(&mut f, meta_pos, meta_len, len)?);
    let (pos, rec_len) = find_record(&mut f, len, size, RECORD_IMU)?;
    let item = if format.raw { 20 } else { 56 };
    let all = parse_imu_samples(&read_at(&mut f, pos, rec_len / item * item, len)?, format.raw, format.acc_range.map(|r| r / 32768.0));
    let first = format.first_frame? as f64;
    let mut sum = [0.0; 3];
    for (_, a) in all.iter().filter(|(t, _)| (from..to).contains(&((*t as f64 - first) / 1e6))) {
        (0..3).for_each(|i| sum[i] += a[i]);
    }
    let n = norm(sum);
    (n > 0.0).then(|| sum.map(|x| x / n))
}

/// Accelerometer samples `(timestamp, reading)` out of whole motion record entries (see
/// [`read_up`]); readings that are not finite are skipped.
fn parse_imu_samples(data: &[u8], raw: bool, scale: Option<f64>) -> Vec<(u64, [f64; 3])> {
    let item = if raw { 20 } else { 56 };
    data.chunks_exact(item)
        .filter_map(|s| {
            let t = u64::from_le_bytes(s[0..8].try_into().ok()?);
            let a = if raw {
                let v = |i: usize| f64::from(u16::from_le_bytes([s[i], s[i + 1]])) - 32768.0;
                let k = scale.unwrap_or(1.0);
                [v(8) * k, v(10) * k, v(12) * k]
            } else {
                let v = |i: usize| s[i..i + 8].try_into().ok().map(f64::from_le_bytes);
                [v(8)?, v(16)?, v(24)?]
            };
            a.iter().all(|x| x.is_finite()).then_some((t, a))
        })
        .collect()
}

/// The up direction out of accelerometer samples `(timestamp, reading)` in time order. Samples
/// are averaged in blocks of [`LEVEL_BLOCK_SECS`] over the first [`LEVEL_WINDOW_SECS`]; blocks
/// whose mean is not within [`ONE_G_TOLERANCE`] of 1 g (the camera accelerating) are dropped. With
/// `in_g` false the readings are in unknown units and 1 g is taken as the median block magnitude.
/// `None` when too few blocks are left or they disagree (a camera turning all the time).
///
/// The timestamp unit is read from the spacing ([`ticks_per_second`]).
pub(crate) fn up_from_samples(samples: &[(u64, [f64; 3])], in_g: bool) -> Option<[f64; 3]> {
    let step = median_step(samples.iter().map(|s| s.0))? as f64;
    let per_sec = ticks_per_second(step);
    let t0 = samples[0].0 as f64;
    let window: Vec<[f64; 3]> =
        samples.iter().take_while(|(t, _)| (*t as f64) - t0 < LEVEL_WINDOW_SECS * per_sec).map(|(_, a)| *a).collect();
    let block = ((LEVEL_BLOCK_SECS * per_sec / step).round() as usize).max(1);
    let means: Vec<[f64; 3]> = window
        .chunks_exact(block)
        .map(|c| {
            let n = c.len() as f64;
            [0, 1, 2].map(|k| c.iter().map(|a| a[k]).sum::<f64>() / n)
        })
        .collect();
    if means.is_empty() {
        return None;
    }
    let one_g = if in_g {
        1.0
    } else {
        let mut mags: Vec<f64> = means.iter().map(|m| norm(*m)).collect();
        mags.sort_by(f64::total_cmp);
        mags[mags.len() / 2]
    };
    if !(one_g.is_finite() && one_g > 0.0) {
        return None;
    }
    let good: Vec<[f64; 3]> = means.iter().copied().filter(|m| (norm(*m) / one_g - 1.0).abs() <= ONE_G_TOLERANCE).collect();
    if good.len() < 5 || good.len() * 5 < means.len() {
        return None;
    }
    // Blocks pointing every which way (resultant of the unit vectors under 0.9) give no level.
    let units: Vec<[f64; 3]> = good.iter().map(|m| m.map(|x| x / norm(*m))).collect();
    let resultant = norm([0, 1, 2].map(|k| units.iter().map(|u| u[k]).sum::<f64>())) / units.len() as f64;
    if resultant < 0.9 {
        return None;
    }
    let sum = [0, 1, 2].map(|k| good.iter().map(|m| m[k]).sum::<f64>());
    let n = norm(sum);
    (n.is_finite() && n > 0.0).then(|| sum.map(|x| x / n))
}

/// Largest motion record [`read_motion`] reads: 64 MiB is about 3.4 million 16-bit samples of 20
/// bytes, 56 minutes at 1 kHz (the rate of every sample camera: X3, X4, X5, ONE RS 1-inch). The
/// continuous level holds about 120 bytes per sample at its peak (56 for the sample in the view
/// frame, 40 for its smoothed accelerometer direction and 24 for the running sums of
/// [`crate::horizon`]), so the largest record peaks near 400 MB, well under 1 GB; a longer
/// recording keeps the fixed level.
const MAX_MOTION_RECORD: u64 = 64 * 1024 * 1024;
/// Bytes of the motion record read at a time; cancellation is checked between reads.
const MOTION_CHUNK: u64 = 4 * 1024 * 1024;
/// The first motion sample may come at most this long (seconds) after the first video frame: the
/// cameras start the sensors before the video (0.2 to 2 s on the samples), so a later start means
/// the two clocks do not match.
const MAX_MOTION_LATE: f64 = 3.0;

/// One motion sample as the file stores it, in the axes of the camera's sensor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RawMotion {
    /// Seconds from the first video frame (negative before it; from the first sample when the file
    /// does not say when the video starts).
    pub t: f64,
    /// Accelerometer, g.
    pub acc: [f64; 3],
    /// Gyroscope in the file's own units: counts from -32768 to 32767 for 16-bit samples (full
    /// scale [`MotionFormat::gyro_range`]), the stored doubles otherwise (radians per second, measured on the ONE X2: see `GYRO_FIT` in
    /// `projection`).
    pub gyro: [f64; 3],
}

/// How a file's motion record stores its samples ([`read_motion`]), known before they are read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MotionFormat {
    /// The samples are 16-bit (`is_raw_gyro`), not doubles.
    pub sixteen_bit: bool,
    /// Full scale of the 16-bit gyroscope in degrees per second, from the metadata.
    pub gyro_range: Option<f64>,
}

/// Every motion sample of the recording (record 3, see [`read_up`] for its layout): time,
/// accelerometer and gyroscope, for the continuous levelling ([`crate::horizon`]). Unlike
/// [`read_up`] it reads the whole record, at most [`MAX_MOTION_RECORD`] bytes in reads of
/// [`MOTION_CHUNK`], so it belongs on a background thread.
///
/// `convert` sees the record's format first and returns the conversion applied to each sample as
/// it is read (`None` stops before any sample is read), so only the converted samples are held.
/// `cancelled` is asked before every read: once it says yes the reading stops with `None`.
///
/// `None` without usable motion data: no record, fewer than two samples, 16-bit samples without
/// the accelerometer range (unknown units), a record larger than the cap, a first sample more than
/// [`MAX_MOTION_LATE`] seconds after the first frame or a first frame after the last sample (the
/// clocks do not match). Readings that are not finite are skipped.
pub fn read_motion<T, F: FnMut(RawMotion) -> T>(path: &Path, cancelled: &dyn Fn() -> bool, convert: impl FnOnce(MotionFormat) -> Option<F>) -> Option<Vec<T>> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    read_motion_reader(&mut f, len, cancelled, convert)
}

/// [`read_motion`] on any seekable source of `len` bytes.
pub fn read_motion_reader<R: Read + Seek, T, F: FnMut(RawMotion) -> T>(
    r: &mut R,
    len: u64,
    cancelled: &dyn Fn() -> bool,
    convert: impl FnOnce(MotionFormat) -> Option<F>,
) -> Option<Vec<T>> {
    let footer = read_at(r, len.checked_sub(FOOTER_LEN)?, FOOTER_LEN, len)?;
    if &footer[40..72] != MAGIC {
        return None;
    }
    let size = u64::from(u32::from_le_bytes(footer[32..36].try_into().ok()?));
    if size < FOOTER_LEN || size > len || size > MAX_TRAILER {
        return None;
    }
    let (meta_pos, meta_len) = find_record(r, len, size, RECORD_METADATA)?;
    if meta_len == 0 || meta_len > MAX_METADATA {
        return None;
    }
    let format = parse_imu_format(&read_at(r, meta_pos, meta_len, len)?);
    let (pos, rec_len) = find_record(r, len, size, RECORD_IMU)?;
    if rec_len > MAX_MOTION_RECORD {
        return None;
    }
    let item: u64 = if format.raw { 20 } else { 56 };
    let acc_scale = if format.raw { format.acc_range? / 32768.0 } else { 1.0 };
    let count = rec_len / item;
    if count < 2 {
        return None;
    }
    let mut convert = convert(MotionFormat { sixteen_bit: format.raw, gyro_range: format.gyro_range })?;
    let per_chunk = (MOTION_CHUNK / item).max(1);
    // The count comes from the file: the output grows with what was actually read (at most
    // doubling), never by the count up front.
    let mut out: Vec<T> = Vec::new();
    // (origin tick, ticks per second), from the first samples read.
    let mut clock: Option<(f64, f64)> = None;
    let mut last_tick = None;
    let mut at = 0u64;
    while at < count {
        if cancelled() {
            return None;
        }
        let n = per_chunk.min(count - at);
        let data = read_at(r, pos + at * item, n * item, len)?;
        let parsed = || data.chunks_exact(item as usize).filter_map(|s| parse_motion_sample(s, format.raw, acc_scale));
        if clock.is_none()
            && let Some((t_first, ..)) = parsed().next()
        {
            let per_sec = ticks_per_second(median_step(parsed().map(|s| s.0))? as f64);
            let origin = format.first_frame.unwrap_or(t_first);
            if (t_first as f64 - origin as f64) / per_sec > MAX_MOTION_LATE {
                return None;
            }
            clock = Some((origin as f64, per_sec));
        }
        if let Some((origin, per_sec)) = clock {
            let wanted = usize::try_from(n).ok()?;
            if out.capacity() - out.len() < wanted {
                out.reserve_exact(out.len().max(wanted).min(usize::try_from(count - at).ok()?));
            }
            for (t, acc, gyro) in parsed() {
                out.push(convert(RawMotion { t: (t as f64 - origin) / per_sec, acc, gyro }));
                last_tick = Some(t);
            }
        }
        at += n;
    }
    if out.len() < 2 || format.first_frame.is_some_and(|first| last_tick.is_none_or(|last| first > last)) || cancelled() {
        return None;
    }
    out.shrink_to_fit();
    Some(out)
}

/// `(timestamp, accelerometer in g, gyroscope in file units)` of one record entry; `None` when a
/// value is not finite.
fn parse_motion_sample(s: &[u8], raw: bool, acc_scale: f64) -> Option<(u64, [f64; 3], [f64; 3])> {
    let t = u64::from_le_bytes(s.get(0..8)?.try_into().ok()?);
    let v: [f64; 6] = if raw {
        let v = |i: usize| -> Option<f64> { Some(f64::from(u16::from_le_bytes([*s.get(i)?, *s.get(i + 1)?])) - 32768.0) };
        [v(8)?, v(10)?, v(12)?, v(14)?, v(16)?, v(18)?]
    } else {
        let v = |i: usize| -> Option<f64> { Some(f64::from_le_bytes(s.get(i..i + 8)?.try_into().ok()?)) };
        [v(8)?, v(16)?, v(24)?, v(32)?, v(40)?, v(48)?]
    };
    v.iter().all(|x| x.is_finite()).then(|| (t, [v[0] * acc_scale, v[1] * acc_scale, v[2] * acc_scale], [v[3], v[4], v[5]]))
}

/// The median of the first 64 positive steps between motion timestamps; `None` when they are all
/// zero or go back.
fn median_step(times: impl Iterator<Item = u64>) -> Option<u64> {
    let times: Vec<u64> = times.take(65).collect();
    let mut steps: Vec<u64> = times.windows(2).filter_map(|w| w[1].checked_sub(w[0])).filter(|d| *d > 0).collect();
    if steps.is_empty() {
        return None;
    }
    steps.sort_unstable();
    Some(steps[steps.len() / 2])
}

/// Clock ticks per second of the motion timestamps, from their median step: 50 or more is
/// microseconds (the sensors run at 200 Hz to 2 kHz), else milliseconds.
fn ticks_per_second(median_step: f64) -> f64 {
    if median_step >= 50.0 { 1e6 } else { 1e3 }
}

fn norm(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

/// Position and size of record `id`: found by walking the descriptors back from the footer, or in
/// the record index when the walk meets one (cameras that write an index may not close every record
/// with a descriptor).
fn find_record<R: Read + Seek>(r: &mut R, len: u64, size: u64, id: u8) -> Option<(u64, u64)> {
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

/// The sample format out of the metadata protobuf (fields 24, 62 and 65).
fn parse_imu_format(data: &[u8]) -> ImuFormat {
    let mut out = ImuFormat::default();
    let mut pos = 0usize;
    while pos < data.len() {
        let Some((tag, n)) = varint(data, pos) else { break };
        pos += n;
        let field = tag >> 3;
        match tag & 7 {
            0 => {
                let Some((v, n)) = varint(data, pos) else { break };
                pos += n;
                match field {
                    24 => out.first_frame = Some(v),
                    62 => out.raw = v != 0,
                    _ => {}
                }
            }
            1 => pos += 8,
            5 => pos += 4,
            2 => {
                let Some((l, n)) = varint(data, pos) else { break };
                pos += n;
                let Some(end) = usize::try_from(l).ok().and_then(|l| pos.checked_add(l)) else { break };
                let Some(bytes) = data.get(pos..end) else { break };
                pos = end;
                if field == 65 {
                    (out.acc_range, out.gyro_range) = gyro_cfg(bytes);
                }
            }
            _ => break,
        }
    }
    out
}

/// Fields 1 (the accelerometer range in g) and 2 (the gyroscope range in degrees per second) of
/// the gyroscope configuration message; the walk stops at the first field that is not a number.
fn gyro_cfg(data: &[u8]) -> (Option<f64>, Option<f64>) {
    let (mut acc, mut gyro) = (None, None);
    let mut pos = 0usize;
    while pos < data.len() {
        let Some((tag, n)) = varint(data, pos) else { break };
        pos += n;
        if tag & 7 != 0 {
            break;
        }
        let Some((v, n)) = varint(data, pos) else { break };
        pos += n;
        match tag >> 3 {
            1 if acc.is_none() => acc = (1..=256).contains(&v).then_some(v as f64),
            2 if gyro.is_none() => gyro = (1..=10_000).contains(&v).then_some(v as f64),
            _ => {}
        }
    }
    (acc, gyro)
}

// ---------------------------------------------------------------------------------------------
// MP4 tracks

#[derive(Default)]
struct Mp4Tracks {
    /// The video tracks whose picture size could be read.
    video: Vec<VideoTrack>,
    /// Every video track but cover images, readable or not: a file that declares two lenses is a
    /// one-file camera even when one of them cannot be read.
    declared_video: usize,
    audio: bool,
}

/// The `moov` box of an MP4, found without touching `mdat`: top-level boxes are skipped by size.
/// `None` when there is none or it does not fit in the file.
pub(crate) fn find_moov<R: Read + Seek>(r: &mut R, len: u64, steps: &mut usize) -> Option<BoxHdr> {
    let mut pos = 0u64;
    while *steps < MAX_STEPS {
        *steps += 1;
        let h = box_header(r, pos, len, len)?;
        if &h.kind == b"moov" {
            return (h.end() <= len).then_some(h);
        }
        pos = h.end();
    }
    None
}

/// Reads the track list of an MP4 without touching `mdat`.
fn read_tracks<R: Read + Seek>(r: &mut R, len: u64) -> Option<Mp4Tracks> {
    let mut steps = 0usize;
    let h = find_moov(r, len, &mut steps)?;
    let mut out = Mp4Tracks::default();
    for k in children(r, h.content(), h.end(), len, &mut steps, 64) {
        if &k.kind == b"trak" {
            read_trak(r, &k, len, &mut steps, &mut out);
        }
    }
    Some(out)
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
        b"vide" => match read_video_entry(r, &kids, len, steps) {
            VideoEntry::Cover => {}
            VideoEntry::Picture(t) => {
                out.declared_video += 1;
                out.video.push(t);
            }
            VideoEntry::Unreadable => out.declared_video += 1,
        },
        _ => {}
    }
}

/// What the sample entry of a video track says.
enum VideoEntry {
    /// A cover image, not a lens.
    Cover,
    Picture(VideoTrack),
    /// A video track whose picture size cannot be read.
    Unreadable,
}

fn read_video_entry<R: Read + Seek>(r: &mut R, mdia_kids: &[BoxHdr], len: u64, steps: &mut usize) -> VideoEntry {
    let entry = (|| {
        let minf = mdia_kids.iter().find(|k| &k.kind == b"minf")?;
        let kids = children(r, minf.content(), minf.end(), len, steps, 16);
        let stbl = kids.iter().find(|k| &k.kind == b"stbl")?;
        let kids = children(r, stbl.content(), stbl.end(), len, steps, 32);
        let stsd = kids.iter().find(|k| &k.kind == b"stsd")?;
        // full box (4) + entry count (4), then the first sample entry.
        box_header(r, stsd.content() + 8, stsd.end(), len)
    })();
    let Some(entry) = entry else { return VideoEntry::Unreadable };
    // Cover images are tracks too; skip them.
    if matches!(&entry.kind, b"jpeg" | b"mjpg" | b"png ") {
        return VideoEntry::Cover;
    }
    // 6 reserved + 2 data reference index + 16 predefined/reserved, then width and height (u16 BE).
    let Some(b) = read_at(r, entry.content() + 24, 4, len) else { return VideoEntry::Unreadable };
    let width = u32::from(u16::from_be_bytes([b[0], b[1]]));
    let height = u32::from(u16::from_be_bytes([b[2], b[3]]));
    if width > 0 && height > 0 { VideoEntry::Picture(VideoTrack { width, height }) } else { VideoEntry::Unreadable }
}

/// Everything the player needs to know about an Insta360 file; `None` when `path` is not one (wrong
/// extension, unreadable, not an MP4, or neither a pair file nor carrying an Insta360 trailer).
///
/// Layout choice: a `..._00_NNN.insv` / `..._10_NNN.insv` name with fewer than two video tracks is a
/// [`Layout::PairOfFiles`]. Any other file is [`Layout::TwoTracks`] with two or more video tracks
/// (counted even when their picture size cannot be read: `video_tracks` lists only the readable ones),
/// otherwise [`Layout::SideBySide`]
/// (the LRV preview, and the best guess for a single odd-shaped track: an `.insv` is always a
/// 360-degree picture, so the caller decides what to do with `video_tracks`).
pub fn inspect(path: &Path) -> Option<InsvInfo> {
    if !is_insta360_name(path) {
        return None;
    }
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let tracks = read_tracks(&mut f, len)?;
    if is_osv_name(path) {
        // DJI Osmo 360: one MP4 with a fisheye video track per lens and no Insta360 trailer.
        let same_size = tracks.video.len() >= 2 && tracks.video.iter().all(|t| *t == tracks.video[0]);
        return same_size.then_some(InsvInfo {
            layout: Layout::TwoTracks,
            trailer: None,
            video_tracks: tracks.video,
            has_audio: tracks.audio,
        });
    }
    // A `_00_` name with two video tracks is a one-file camera (X4/X5 name their files the same way),
    // also when one of the two cannot be read (that lens is then reported unusable).
    let pair = pair_parts(path).filter(|_| tracks.declared_video < 2);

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
            let layout = if tracks.declared_video >= 2 { Layout::TwoTracks } else { Layout::SideBySide };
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
    const X4: &str = "2_2899.550_4000.090_2998.810_-0.589_0.120_89.441_2893.330_12000.570_3004.390_0.499_0.036_90.032_16000_6000_1095";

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
        let c = parse_calibration(X4).expect("x4");
        assert_eq!((c.eq_width, c.eq_height), (16000, 6000));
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
        // X4: each lens is 8000 x 6000 in the sensor space and the video keeps the centred square.
        let c = parse_calibration(X4).unwrap();
        assert!((c.in_own_image(0).cx - (4000.090 - 1000.0)).abs() < 1e-9);
        assert!((c.in_own_image(1).cx - (12000.570 - 9000.0)).abs() < 1e-9);
        assert!((c.scaled(1, 3840).cx - 3000.570 * 0.64).abs() < 1e-9);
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
        // Forward slashes: a separator on every platform, so the test runs on Linux too.
        let original = PathBuf::from("clips/VID_20220625_140410_00_008.insv");
        assert_eq!(lrv_original_of(Path::new("clips/LRV_20220625_140410_11_008.insv")), Some(original.clone()));
        assert_eq!(lrv_original_of(Path::new("clips/LRV_20220625_140410_11_008.lrv")), Some(original));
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
        // The second lens cannot be read: still one file with two tracks (one usable), not a pair
        // whose twin is missing.
        let broken = mp4(&[trak(b"vide", b"avc1", 2880, 2880), trak(b"vide", b"avc1", 0, 0)]);
        let broken = write("VID_20250416_143628_00_006.insv", with_trailer(&broken, std::slice::from_ref(&meta), 3));
        let i = inspect(&broken).unwrap();
        assert_eq!(i.layout, Layout::TwoTracks);
        assert_eq!(i.video_tracks, vec![VideoTrack { width: 2880, height: 2880 }]);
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

    #[test]
    fn name_check_accepts_osv_in_any_case_and_osv_is_never_a_pair_or_preview() {
        assert!(is_insta360_name(Path::new("CAM_20250715191201_0003_D.OSV")));
        assert!(is_insta360_name(Path::new("a.osv")));
        for n in ["CAM_1_00_001.osv", "CAM_1_10_001.OSV", "LRV_1_11_001.osv"] {
            assert_eq!(twin_of(Path::new(n)), None);
            assert_eq!(lrv_original_of(Path::new(n)), None);
        }
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("CAM_1_10_001.osv");
        std::fs::write(&p, b"x").unwrap();
        std::fs::write(dir.path().join("CAM_1_00_001.osv"), b"x").unwrap();
        assert_eq!(primary_of(&p), p);
        assert!(!is_second_lens_file(&p));
        assert_eq!(lrv_of(&p), None);
    }

    #[test]
    fn osv_with_two_equal_tracks_is_two_tracks_without_a_trailer() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, data: Vec<u8>| {
            let p = dir.path().join(name);
            std::fs::write(&p, data).unwrap();
            p
        };
        let two = mp4(&[trak(b"vide", b"hvc1", 3840, 3840), trak(b"vide", b"hvc1", 3840, 3840), trak(b"soun", b"mp4a", 0, 0)]);
        let i = inspect(&write("CAM_20250715191201_0003_D.OSV", two)).expect("osv");
        assert_eq!(i.layout, Layout::TwoTracks);
        assert!(i.trailer.is_none() && i.has_audio);
        assert_eq!(i.video_tracks, vec![VideoTrack { width: 3840, height: 3840 }; 2]);
        // One track, or lenses of different sizes: not a dual fisheye.
        assert!(inspect(&write("one.osv", mp4(&[trak(b"vide", b"hvc1", 3840, 3840)]))).is_none());
        let odd = mp4(&[trak(b"vide", b"hvc1", 3840, 3840), trak(b"vide", b"hvc1", 1920, 1920)]);
        assert!(inspect(&write("odd.osv", odd)).is_none());
    }

    // --- motion data -------------------------------------------------------------------------

    fn put_varint64(out: &mut Vec<u8>, mut v: u64) {
        while v >= 0x80 {
            out.push((v & 0x7f) as u8 | 0x80);
            v >>= 7;
        }
        out.push(v as u8);
    }

    /// Metadata protobuf with the motion fields: first frame (24), 16-bit samples (62) and the
    /// accelerometer range (65.1), each only when given.
    fn imu_metadata(model: &str, first_frame: Option<u64>, raw: bool, acc_range: Option<u64>) -> Vec<u8> {
        let mut m = metadata(model, X5);
        if let Some(t) = first_frame {
            put_varint64(&mut m, 24 << 3);
            put_varint64(&mut m, t);
        }
        put_varint64(&mut m, 62 << 3);
        put_varint64(&mut m, u64::from(raw));
        if let Some(range) = acc_range {
            let mut inner = Vec::new();
            put_varint64(&mut inner, 1 << 3);
            put_varint64(&mut inner, range);
            put_varint64(&mut inner, 2 << 3);
            put_varint64(&mut inner, 2000);
            put_varint64(&mut m, 65 << 3 | 2);
            put_varint64(&mut m, inner.len() as u64);
            m.extend_from_slice(&inner);
        }
        m
    }

    /// 16-bit samples (timestamp, accelerometer in g at a 32 g range, a still gyroscope).
    fn raw_samples(samples: &[(u64, [f64; 3])]) -> Vec<u8> {
        let mut out = Vec::new();
        for (t, a) in samples {
            out.extend_from_slice(&t.to_le_bytes());
            for v in a {
                out.extend_from_slice(&((v * 1024.0).round() as i32 + 32768).clamp(0, 65535).to_le_bytes()[..2]);
            }
            out.extend_from_slice(&[0x00, 0x80, 0x00, 0x80, 0x00, 0x80]);
        }
        out
    }

    /// Double samples (timestamp, accelerometer in g, a still gyroscope).
    fn double_samples(samples: &[(u64, [f64; 3])]) -> Vec<u8> {
        let mut out = Vec::new();
        for (t, a) in samples {
            out.extend_from_slice(&t.to_le_bytes());
            for v in a.iter().chain(&[0.0; 3]) {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        out
    }

    /// `n` samples `step` apart from `t0`, all reading `a`.
    fn steady(t0: u64, step: u64, n: u64, a: [f64; 3]) -> Vec<(u64, [f64; 3])> {
        (0..n).map(|i| (t0 + i * step, a)).collect()
    }

    fn up_of(b: &[u8]) -> Option<[f64; 3]> {
        read_up_reader(&mut Cursor::new(b), b.len() as u64)
    }

    fn assert_close(got: [f64; 3], want: [f64; 3]) {
        let n = norm(want);
        assert!(got.iter().zip(want).all(|(g, w)| (g - w / n).abs() < 2e-3), "{got:?} != {want:?}");
    }

    #[test]
    fn sixteen_bit_samples_give_the_up_direction_from_the_first_frame_on() {
        // 1 kHz in microseconds; the video starts 2 s in, after the camera was turned upright.
        let tilted = [-0.8, 0.0, 0.6];
        let mut s = steady(5_000_000, 1000, 2000, [0.0, 1.0, 0.0]);
        s.extend(steady(7_000_000, 1000, 12_000, tilted));
        let recs = [
            record(1, 1, &imu_metadata("Insta360 X3", Some(7_000_000), true, Some(32))),
            record(3, 0, &raw_samples(&s)),
            record(10, 0, &[0u8; 35]),
        ];
        assert_close(up_of(&with_trailer(&[0u8; 100], &recs, 3)).expect("up"), tilted);
        // Without the first frame the window starts with the samples and mixes both directions,
        // which disagree too much to give a level.
        let recs = [record(1, 1, &imu_metadata("Insta360 X3", None, true, Some(32))), record(3, 0, &raw_samples(&s))];
        assert!(up_of(&with_trailer(&[0u8; 100], &recs, 3)).is_none());
        // A first frame after the last sample means the clocks do not match: no level, rather than
        // one from the pre-roll.
        let recs = [record(1, 1, &imu_metadata("Insta360 X3", Some(20_000_000), true, Some(32))), record(3, 0, &raw_samples(&s))];
        assert!(up_of(&with_trailer(&[0u8; 100], &recs, 3)).is_none());
    }

    #[test]
    fn the_first_frame_is_found_even_when_the_sample_rate_is_uneven() {
        // A long pause in the samples puts the first frame far from where a steady rate would.
        let tilted = [-0.8, 0.0, 0.6];
        let mut s = steady(0, 1000, 5000, [0.0, 1.0, 0.0]);
        s.extend(steady(1_000_000_000, 1000, 12_000, tilted));
        let recs = [record(1, 1, &imu_metadata("Insta360 X5", Some(1_000_000_000), true, Some(32))), record(3, 0, &raw_samples(&s))];
        assert_close(up_of(&with_trailer(&[], &recs, 3)).expect("up"), tilted);
    }

    #[test]
    fn sixteen_bit_samples_without_a_range_are_measured_against_their_own_one_g() {
        let up = [0.2, -0.9, 0.1];
        let recs = [record(1, 1, &imu_metadata("Insta360 X5", None, true, None)), record(3, 0, &raw_samples(&steady(0, 1000, 3000, up)))];
        assert_close(up_of(&with_trailer(&[], &recs, 3)).expect("up"), up);
    }

    #[test]
    fn double_samples_in_milliseconds_give_the_up_direction() {
        // ONE X2: 500 Hz, timestamps in milliseconds, readings in g.
        let up = [0.7, -0.7, 0.1];
        let recs = [record(1, 1, &imu_metadata("Insta360 ONE X2", Some(4414), false, None)), record(3, 0, &double_samples(&steady(2808, 2, 9000, up)))];
        assert_close(up_of(&with_trailer(&[1u8; 10], &recs, 3)).expect("up"), up);
    }

    #[test]
    fn records_listed_only_in_the_record_index_are_found() {
        // X5 layout: the index closes the trailer and the records before it have no descriptors.
        let meta = imu_metadata("Insta360 X5", None, true, Some(32));
        let imu = raw_samples(&steady(0, 1000, 3000, [-1.0, 0.0, 0.0]));
        let mut index = Vec::new();
        for (id, at, len) in [(1u8, 0usize, meta.len()), (3, meta.len(), imu.len())] {
            index.extend_from_slice(&[id, 0]);
            index.extend_from_slice(&(len as u32).to_le_bytes());
            index.extend_from_slice(&(at as u32).to_le_bytes());
        }
        index.extend_from_slice(&[0u8; 10]);
        let body = [meta, imu, record(0, 0, &index)].concat();
        let file = [vec![7u8; 64], body.clone(), footer(body.len(), 3)].concat();
        assert_close(up_of(&file).expect("up"), [-1.0, 0.0, 0.0]);
        // An index entry that runs past the trailer is ignored.
        let mut bad = index.clone();
        bad[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        let body = [vec![0u8; 10], record(0, 0, &bad)].concat();
        assert!(up_of(&[body.clone(), footer(body.len(), 3)].concat()).is_none());
    }

    #[test]
    fn missing_truncated_or_garbage_motion_data_gives_no_up_and_never_panics() {
        let meta = record(1, 1, &imu_metadata("Insta360 X3", None, true, Some(32)));
        // No motion record, one sample only, no metadata.
        assert!(up_of(&with_trailer(&[], std::slice::from_ref(&meta), 3)).is_none());
        let one = record(3, 0, &raw_samples(&steady(0, 1000, 1, [0.0, 1.0, 0.0])));
        assert!(up_of(&with_trailer(&[], &[meta.clone(), one], 3)).is_none());
        let full = record(3, 0, &raw_samples(&steady(0, 1000, 3000, [0.0, 1.0, 0.0])));
        assert!(up_of(&with_trailer(&[], std::slice::from_ref(&full), 3)).is_none());
        // Every truncation of a good file, and garbage samples.
        let good = with_trailer(&[0u8; 32], &[meta.clone(), full], 3);
        assert!(up_of(&good).is_some());
        for cut in (0..good.len()).step_by(997) {
            let _ = up_of(&good[..cut]);
            let _ = up_of(&good[cut..]);
        }
        let mut x = 0x1234_5678u32;
        let noise: Vec<u8> = (0..60_000)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as u8
            })
            .collect();
        let _ = up_of(&with_trailer(&[], &[meta.clone(), record(3, 0, &noise)], 3));
        let doubles = record(1, 1, &imu_metadata("Insta360 ONE X2", Some(u64::MAX), false, None));
        let _ = up_of(&with_trailer(&[], &[doubles, record(3, 0, &noise)], 3));
        // NaN readings are skipped, not averaged.
        let mut s = steady(0, 2, 6000, [1.0, 0.0, 0.0]);
        s[10].1 = [f64::NAN; 3];
        let nan = record(1, 1, &imu_metadata("Insta360 ONE X2", None, false, None));
        assert_close(up_of(&with_trailer(&[], &[nan, record(3, 0, &double_samples(&s))], 3)).expect("up"), [1.0, 0.0, 0.0]);
    }

    #[test]
    fn vibration_averages_out_and_accelerating_blocks_are_dropped() {
        // 1 kHz, gravity along -x with a strong 250 Hz vibration on every axis (a motorbike).
        let up = [-0.93, 0.17, 0.32];
        let shake = |i: u64| if i % 4 < 2 { 1.5 } else { -1.5 };
        let mut s: Vec<(u64, [f64; 3])> = (0..10_000).map(|i| (i * 1000, up.map(|v| v + shake(i)))).collect();
        // 2 s of hard braking (an extra 0.5 g forward) are left out of the average.
        for (_, a) in &mut s[3000..5000] {
            a[1] += 0.5;
        }
        assert_close(up_from_samples(&s, true).expect("up"), up);
    }

    #[test]
    fn a_camera_turning_all_the_time_or_in_free_fall_gives_no_up() {
        // Up turns a full circle in 10 s: the blocks disagree.
        let s: Vec<(u64, [f64; 3])> = (0..10_000)
            .map(|i| {
                let a = i as f64 / 10_000.0 * std::f64::consts::TAU;
                (i * 1000, [a.cos(), a.sin(), 0.0])
            })
            .collect();
        assert!(up_from_samples(&s, true).is_none());
        assert!(up_from_samples(&steady(0, 1000, 5000, [0.0, 0.0, 0.0]), true).is_none());
        assert!(up_from_samples(&steady(0, 1000, 5000, [0.0, 0.0, 0.0]), false).is_none());
        assert!(up_from_samples(&[], true).is_none());
        assert!(up_from_samples(&steady(7, 0, 100, [0.0, 1.0, 0.0]), true).is_none());
    }

    /// 16-bit samples `(timestamp, accelerometer counts, gyroscope counts)`, both offset by 32768.
    fn raw_motion(samples: &[(u64, [i32; 3], [i32; 3])]) -> Vec<u8> {
        let mut out = Vec::new();
        for (t, a, g) in samples {
            out.extend_from_slice(&t.to_le_bytes());
            for v in a.iter().chain(g) {
                out.extend_from_slice(&((v + 32768) as u16).to_le_bytes());
            }
        }
        out
    }

    /// The record's format and its samples as stored.
    struct Motion {
        format: MotionFormat,
        samples: Vec<RawMotion>,
    }

    fn motion_of(b: &[u8]) -> Option<Motion> {
        let mut format = None;
        let samples = read_motion_reader(&mut Cursor::new(b), b.len() as u64, &|| false, |f| {
            format = Some(f);
            Some(|s| s)
        })?;
        Some(Motion { format: format?, samples })
    }

    #[test]
    fn the_whole_motion_record_gives_times_accelerations_and_rotations() {
        // 16-bit at 1 kHz in microseconds, 32 g and 2000 degrees per second full scale; the video
        // starts 1 ms after the second sample.
        let s: Vec<(u64, [i32; 3], [i32; 3])> = (0..5).map(|i| (7_000_000 + i * 1000, [-1024, 512, 0], [i as i32 * 100, -32768, 32767])).collect();
        let recs = [record(1, 1, &imu_metadata("Insta360 X3", Some(7_002_000), true, Some(32))), record(3, 0, &raw_motion(&s))];
        let m = motion_of(&with_trailer(&[0u8; 100], &recs, 3)).expect("motion");
        assert!(m.format.sixteen_bit);
        assert_eq!(m.format.gyro_range, Some(2000.0));
        assert_eq!(m.samples.len(), 5);
        let times: Vec<f64> = m.samples.iter().map(|x| x.t).collect();
        assert!(times.iter().zip([-0.002, -0.001, 0.0, 0.001, 0.002]).all(|(a, b)| (a - b).abs() < 1e-9), "{times:?}");
        assert_eq!(m.samples[3].acc, [-1.0, 0.5, 0.0]);
        assert_eq!(m.samples[3].gyro, [300.0, -32768.0, 32767.0]);
        // Doubles in milliseconds (ONE X2): as stored; without a first frame the clock starts at
        // the first sample.
        let mut d = Vec::new();
        for i in 0..4u64 {
            d.extend_from_slice(&(2808 + 2 * i).to_le_bytes());
            for v in [0.1, -0.9, 0.2, 0.5 * i as f64, -1.25, 3.0] {
                d.extend_from_slice(&f64::to_le_bytes(v));
            }
        }
        let recs = [record(1, 1, &imu_metadata("Insta360 ONE X2", None, false, None)), record(3, 0, &d)];
        let m = motion_of(&with_trailer(&[1u8; 10], &recs, 3)).expect("motion");
        assert!(!m.format.sixteen_bit);
        assert_eq!(m.format.gyro_range, None);
        assert_eq!(m.samples.iter().map(|x| x.t).collect::<Vec<_>>(), vec![0.0, 0.002, 0.004, 0.006]);
        assert_eq!(m.samples[2].acc, [0.1, -0.9, 0.2]);
        assert_eq!(m.samples[2].gyro, [1.0, -1.25, 3.0]);
    }

    #[test]
    fn missing_truncated_or_garbage_motion_records_give_none_and_never_panic() {
        let s: Vec<(u64, [i32; 3], [i32; 3])> = (0..3000).map(|i| (i * 1000, [0, -1024, 0], [5, -5, 0])).collect();
        let meta = record(1, 1, &imu_metadata("Insta360 X5", None, true, Some(32)));
        let good = with_trailer(&[0u8; 32], &[meta.clone(), record(3, 0, &raw_motion(&s))], 3);
        assert_eq!(motion_of(&good).expect("motion").samples.len(), 3000);
        // No motion record, one sample, no accelerometer range for 16-bit samples, a first frame
        // after the last sample, a first sample more than MAX_MOTION_LATE after the first frame.
        assert!(motion_of(&with_trailer(&[], std::slice::from_ref(&meta), 3)).is_none());
        assert!(motion_of(&with_trailer(&[], &[meta.clone(), record(3, 0, &raw_motion(&s[..1]))], 3)).is_none());
        let no_range = record(1, 1, &imu_metadata("Insta360 X5", None, true, None));
        assert!(motion_of(&with_trailer(&[], &[no_range, record(3, 0, &raw_motion(&s))], 3)).is_none());
        let late = record(1, 1, &imu_metadata("Insta360 X5", Some(10_000_000), true, Some(32)));
        assert!(motion_of(&with_trailer(&[], &[late.clone(), record(3, 0, &raw_motion(&s))], 3)).is_none());
        let shifted: Vec<(u64, [i32; 3], [i32; 3])> = s.iter().map(|(t, a, g)| (t + 13_500_000, *a, *g)).collect();
        assert!(motion_of(&with_trailer(&[], &[late.clone(), record(3, 0, &raw_motion(&shifted))], 3)).is_none(), "3.5 s late: mismatched clocks");
        let in_time: Vec<(u64, [i32; 3], [i32; 3])> = s.iter().map(|(t, a, g)| (t + 12_500_000, *a, *g)).collect();
        assert_eq!(motion_of(&with_trailer(&[], &[late, record(3, 0, &raw_motion(&in_time))], 3)).expect("2.5 s late").samples[0].t, 2.5);
        // Every truncation, and noise.
        for cut in (0..good.len()).step_by(499) {
            let _ = motion_of(&good[..cut]);
            let _ = motion_of(&good[cut..]);
        }
        let mut x = 0x9e37_79b9u32;
        let noise: Vec<u8> = (0..40_000)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as u8
            })
            .collect();
        let _ = motion_of(&with_trailer(&[], &[meta.clone(), record(3, 0, &noise)], 3));
        let doubles = record(1, 1, &imu_metadata("Insta360 ONE X2", Some(u64::MAX), false, None));
        assert!(motion_of(&with_trailer(&[], &[doubles.clone(), record(3, 0, &noise)], 3)).is_none_or(|m| m.samples.iter().all(|s| s.t.is_finite() && s.acc.iter().chain(&s.gyro).all(|v| v.is_finite()))));
        assert!(motion_of(&noise).is_none());
    }

    #[test]
    fn a_cancelled_motion_read_stops_between_chunks_and_a_refused_format_reads_nothing() {
        // More than one MOTION_CHUNK of 16-bit samples.
        let s: Vec<(u64, [i32; 3], [i32; 3])> = (0..220_000).map(|i| (i * 1000, [0, -1024, 0], [5, -5, 0])).collect();
        assert!(s.len() as u64 * 20 > MOTION_CHUNK);
        let file = with_trailer(&[0u8; 32], &[record(1, 1, &imu_metadata("Insta360 X3", None, true, Some(32))), record(3, 0, &raw_motion(&s))], 3);
        let read = |cancel_after: Option<usize>| {
            let seen = std::cell::Cell::new(0usize);
            let out = read_motion_reader(&mut Cursor::new(&file[..]), file.len() as u64, &|| cancel_after.is_some_and(|n| seen.get() >= n), |_| {
                Some(|m: RawMotion| {
                    seen.set(seen.get() + 1);
                    m.t
                })
            });
            (out.map(|v| v.len()), seen.get())
        };
        assert_eq!(read(None), (Some(220_000), 220_000));
        // Cancelled after the first sample: the first chunk is converted, the second never read.
        let per_chunk = (MOTION_CHUNK / 20) as usize;
        assert_eq!(read(Some(1)), (None, per_chunk));
        // Cancelled before anything was read.
        assert_eq!(read(Some(0)), (None, 0));
        // A caller that does not want this format stops the read before any sample.
        let refused = read_motion_reader(&mut Cursor::new(&file[..]), file.len() as u64, &|| false, |f| f.gyro_range.is_none().then_some(|m: RawMotion| m.t));
        assert_eq!(refused, None);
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

    #[test]
    fn real_insta360_files_give_the_up_direction_of_their_motion_data() {
        let Some(dir) = samples() else { return };
        // Measured with an independent script over the first 10 s from the first frame.
        for (file, want) in [
            ("insta360-x5/VID_20250416_143628_00_005.insv", [-0.933, 0.173, 0.316]),
            ("zenodo/VID_20231218_150323_00_022.insv", [-0.999, 0.018, 0.039]),
            ("insta360-oners-1inch/VID_20220625_140410_00_008.insv", [-0.999, 0.016, 0.031]),
            ("insta360-oners-1inch/LRV_20220625_140410_11_008.insv", [-0.999, 0.016, 0.031]),
        ] {
            let p = dir.join(file);
            if !p.is_file() {
                continue;
            }
            let t = std::time::Instant::now();
            let up = read_up(&p).unwrap_or_else(|| panic!("no up direction in {file}"));
            println!("read_up {file} took {:?}: {up:?}", t.elapsed());
            assert!(up.iter().zip(want).all(|(g, w)| (g - w).abs() < 0.01), "{file}: {up:?}");
        }
    }
}
