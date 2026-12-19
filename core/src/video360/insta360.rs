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
mod tests;
