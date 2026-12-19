//! The motion sensor: which way is up, and the raw motion records.

use super::*;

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
        Some(parse_imu_samples(
            &read_at(r, pos + from * item, n * item, len)?,
            format.raw,
            scale,
        ))
    };
    let (t_first, t_last) = (time_at(r, 0)?, time_at(r, count - 1)?);
    let samples = match format.first_frame {
        // The video starts after the samples end: a clock or unit mismatch, no trustworthy level.
        Some(first) if first > t_last => return None,
        // The samples usually start before the video: begin at the first frame. They come at a
        // steady rate, so one read around the estimated index normally covers it; a binary search
        // (a few dozen 8-byte reads) is the fallback when the estimate misses.
        Some(first) if first > t_first => {
            let guess =
                ((first - t_first) as f64 / (t_last - t_first) as f64 * (count - 1) as f64) as u64;
            let lo = guess.saturating_sub(IMU_SEARCH_MARGIN).min(count - 1);
            let window = read_samples(
                r,
                lo,
                (count - lo).min(MAX_IMU_SAMPLES + 2 * IMU_SEARCH_MARGIN),
            )?;
            let at = window.partition_point(|(t, _)| *t < first);
            if (at > 0 || lo == 0) && at < window.len() {
                window
                    .into_iter()
                    .skip(at)
                    .take(MAX_IMU_SAMPLES as usize)
                    .collect()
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
    let all = parse_imu_samples(
        &read_at(&mut f, pos, rec_len / item * item, len)?,
        format.raw,
        format.acc_range.map(|r| r / 32768.0),
    );
    let first = format.first_frame? as f64;
    let mut sum = [0.0; 3];
    for (_, a) in all
        .iter()
        .filter(|(t, _)| (from..to).contains(&((*t as f64 - first) / 1e6)))
    {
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
    let window: Vec<[f64; 3]> = samples
        .iter()
        .take_while(|(t, _)| (*t as f64) - t0 < LEVEL_WINDOW_SECS * per_sec)
        .map(|(_, a)| *a)
        .collect();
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
    let good: Vec<[f64; 3]> = means
        .iter()
        .copied()
        .filter(|m| (norm(*m) / one_g - 1.0).abs() <= ONE_G_TOLERANCE)
        .collect();
    if good.len() < 5 || good.len() * 5 < means.len() {
        return None;
    }
    // Blocks pointing every which way (resultant of the unit vectors under 0.9) give no level.
    let units: Vec<[f64; 3]> = good.iter().map(|m| m.map(|x| x / norm(*m))).collect();
    let resultant =
        norm([0, 1, 2].map(|k| units.iter().map(|u| u[k]).sum::<f64>())) / units.len() as f64;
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
/// [`crate::video360::horizon`]), so the largest record peaks near 400 MB, well under 1 GB; a longer
/// recording keeps the fixed level.
const MAX_MOTION_RECORD: u64 = 64 * 1024 * 1024;

/// Bytes of the motion record read at a time; cancellation is checked between reads.
pub(super) const MOTION_CHUNK: u64 = 4 * 1024 * 1024;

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
/// accelerometer and gyroscope, for the continuous levelling ([`crate::video360::horizon`]). Unlike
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
pub fn read_motion<T, F: FnMut(RawMotion) -> T>(
    path: &Path,
    cancelled: &dyn Fn() -> bool,
    convert: impl FnOnce(MotionFormat) -> Option<F>,
) -> Option<Vec<T>> {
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
    let acc_scale = if format.raw {
        format.acc_range? / 32768.0
    } else {
        1.0
    };
    let count = rec_len / item;
    if count < 2 {
        return None;
    }
    let mut convert = convert(MotionFormat {
        sixteen_bit: format.raw,
        gyro_range: format.gyro_range,
    })?;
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
        let parsed = || {
            data.chunks_exact(item as usize)
                .filter_map(|s| parse_motion_sample(s, format.raw, acc_scale))
        };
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
                out.push(convert(RawMotion {
                    t: (t as f64 - origin) / per_sec,
                    acc,
                    gyro,
                }));
                last_tick = Some(t);
            }
        }
        at += n;
    }
    if out.len() < 2
        || format
            .first_frame
            .is_some_and(|first| last_tick.is_none_or(|last| first > last))
        || cancelled()
    {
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
        let v = |i: usize| -> Option<f64> {
            Some(f64::from(u16::from_le_bytes([*s.get(i)?, *s.get(i + 1)?])) - 32768.0)
        };
        [v(8)?, v(10)?, v(12)?, v(14)?, v(16)?, v(18)?]
    } else {
        let v = |i: usize| -> Option<f64> {
            Some(f64::from_le_bytes(s.get(i..i + 8)?.try_into().ok()?))
        };
        [v(8)?, v(16)?, v(24)?, v(32)?, v(40)?, v(48)?]
    };
    v.iter().all(|x| x.is_finite()).then(|| {
        (
            t,
            [v[0] * acc_scale, v[1] * acc_scale, v[2] * acc_scale],
            [v[3], v[4], v[5]],
        )
    })
}

/// The median of the first 64 positive steps between motion timestamps; `None` when they are all
/// zero or go back.
fn median_step(times: impl Iterator<Item = u64>) -> Option<u64> {
    let times: Vec<u64> = times.take(65).collect();
    let mut steps: Vec<u64> = times
        .windows(2)
        .filter_map(|w| w[1].checked_sub(w[0]))
        .filter(|d| *d > 0)
        .collect();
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

pub(super) fn norm(v: [f64; 3]) -> f64 {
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
                    24 => out.first_frame = Some(v),
                    62 => out.raw = v != 0,
                    _ => {}
                }
            }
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
        let Some((tag, n)) = varint(data, pos) else {
            break;
        };
        pos += n;
        if tag & 7 != 0 {
            break;
        }
        let Some((v, n)) = varint(data, pos) else {
            break;
        };
        pos += n;
        match tag >> 3 {
            1 if acc.is_none() => acc = (1..=256).contains(&v).then_some(v as f64),
            2 if gyro.is_none() => gyro = (1..=10_000).contains(&v).then_some(v as f64),
            _ => {}
        }
    }
    (acc, gyro)
}
