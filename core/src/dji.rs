//! DJI Osmo 360 `.osv` files: lens calibration and the camera's motion data.
//!
//! An `.osv` is an MP4 with one HEVC fisheye video track per lens, an audio track and, per lens,
//! a `djmd` data track (handler `meta`, name "CAM meta") whose samples are protobuf messages, one per
//! video frame (schema `dvtm_oq101.proto`; the format is documented by the MIT/Apache-2.0
//! `telemetry-parser` project by Adrian Eddy, `src/dji/`, which was used as a reference; this is an
//! independent implementation). Each sample is a `ProductMeta` with `ClipMeta` (1), `StreamMeta` (2)
//! and `FrameMeta` (3). Only the first sample carries the first two (about 6.7 KB, the later ones are
//! about 1 KB), so [`read_calibration`] reads one sample and [`read_motion`] one per frame.
//!
//! Nothing here can fail loudly: every reader returns `None` on garbage, truncated or oversized input,
//! and the amount read is bounded.
//!
//! # Lens calibration
//!
//! `StreamMeta` field 6 (`PanoDewarpParams`, laid out like this on the Osmo 360 only: other DJI 360
//! cameras put it elsewhere, so anything but product "Osmo 360" / proto `*oq101*` is not read) holds 24
//! `DewarpParams` slots. Field `2n - 1` is the "slave" lens and `2n` the "master" lens of pair `n`:
//! (1,2) native refine, (3,4) native refine far, (5,6) lens guards, (7,8) and (9,10) the waterproof
//! housing above and under water, (11,12) native, then a ladder of refine-far pairs up to (23,24).
//! [`LensModel`] is one slot. The master lens is the front one (yaw about 0) and was recorded to
//! video track 1, the slave (yaw about 180) to track 0.
//!
//! The model is `theta_d = theta * (1 + k1 theta^2 + ... + k5 theta^10)`, pixel = centre + `fx` *
//! `theta_d` * direction. `fy` (0.02% from `fx` on the sample) and the tangential terms (at most 2 px)
//! are not used. Checked on a real clip by matching the seam between the lenses: the gradient
//! mismatch in the overlap fell from 22.0 (nominal 200 degree lenses) to 14.1 with this calibration.
//!
//! # Motion data
//!
//! See [`read_motion`] for what the file stores and what it does not.

use std::fs::File;
use std::io::{Read, Seek};
use std::path::Path;

use crate::insta360::find_moov;
use crate::projection::{be32, box_header, children, read_at, BoxHdr};

/// Largest sample read (the first one is about 6.7 KB).
const MAX_SAMPLE: u64 = 1024 * 1024;
/// Samples (frames) read at most by [`read_motion`]: 11 hours at 25 fps.
const MAX_PACKETS: usize = 1 << 20;
/// `stsc` entries read at most.
const MAX_STSC: u64 = 65_536;
/// Slots in `PanoDewarpParams`.
const SLOTS: usize = 24;

// ---------------------------------------------------------------------------------------------
// Protobuf wire format

/// One field value. Groups (wire types 3 and 4) are not supported and end the message.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Value<'a> {
    Varint(u64),
    Fixed64(u64),
    Bytes(&'a [u8]),
    Fixed32(u32),
}

impl Value<'_> {
    /// A number: a float (`fixed32`) or an integer (`varint`).
    fn number(&self) -> Option<f64> {
        match *self {
            Value::Fixed32(b) => Some(f64::from(f32::from_bits(b))),
            Value::Varint(v) => Some(v as f64),
            _ => None,
        }
    }
}

/// The fields of a message in order. A damaged or truncated message ends the iteration at the
/// damaged field: what came before it is still delivered, and nothing can panic.
struct Fields<'a> {
    buf: &'a [u8],
    pos: usize,
}

fn fields(buf: &[u8]) -> Fields<'_> {
    Fields { buf, pos: 0 }
}

impl<'a> Fields<'a> {
    fn varint(&mut self) -> Option<u64> {
        let mut v = 0u64;
        for i in 0..10 {
            let b = *self.buf.get(self.pos)?;
            self.pos += 1;
            v |= u64::from(b & 0x7f) << (7 * i);
            if b & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let buf: &'a [u8] = self.buf;
        let end = self.pos.checked_add(n).filter(|&e| e <= buf.len())?;
        let s = &buf[self.pos..end];
        self.pos = end;
        Some(s)
    }

    fn next_field(&mut self) -> Option<(u32, Value<'a>)> {
        let tag = self.varint()?;
        let number = u32::try_from(tag >> 3).ok().filter(|&n| n > 0)?;
        let value = match tag & 7 {
            0 => Value::Varint(self.varint()?),
            1 => Value::Fixed64(u64::from_le_bytes(self.take(8)?.try_into().ok()?)),
            2 => {
                let n = usize::try_from(self.varint()?).ok()?;
                Value::Bytes(self.take(n)?)
            }
            5 => Value::Fixed32(u32::from_le_bytes(self.take(4)?.try_into().ok()?)),
            _ => return None,
        };
        Some((number, value))
    }
}

impl<'a> Iterator for Fields<'a> {
    type Item = (u32, Value<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        let field = self.next_field();
        if field.is_none() {
            self.pos = self.buf.len();
        }
        field
    }
}

/// The first field `number` of `buf`.
fn first(buf: &[u8], number: u32) -> Option<Value<'_>> {
    fields(buf).find(|&(n, _)| n == number).map(|(_, v)| v)
}

/// The first length-delimited field `number` of `buf`.
fn message(buf: &[u8], number: u32) -> Option<&[u8]> {
    fields(buf).find_map(|(n, v)| match v {
        Value::Bytes(b) if n == number => Some(b),
        _ => None,
    })
}

// ---------------------------------------------------------------------------------------------
// Lens calibration

/// One lens of the DJI calibration (`DewarpParams`), as stored: pixels of the `width` x `height`
/// image the calibration was made for, angles in degrees.
#[derive(Debug, Clone, PartialEq)]
pub struct LensModel {
    pub fx: f64,
    pub fy: f64,
    pub cx: f64,
    pub cy: f64,
    /// Radial polynomial `k1 ..= k5` (see the module documentation).
    pub k: [f64; 5],
    pub width: f64,
    pub height: f64,
    /// Orientation of the lens as DJI stores it (`extri` angles), turned into the view's own angles
    /// by [`view_angles`].
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
}

/// The calibration of an Osmo 360 clip: the lens that was recorded to video track 0 (the "slave",
/// looking backward) and the one of track 1 (the "master", looking forward).
#[derive(Debug, Clone, PartialEq)]
pub struct Calibration {
    pub lenses: [LensModel; 2],
}

impl LensModel {
    /// Both halves of a pair must be usable: a focal length and an image size.
    fn filled(&self) -> bool {
        self.fx.is_finite() && self.fx > 0.0 && self.width > 0.0 && self.height > 0.0
    }

    /// Half the field of view the image covers, degrees: the angle where `fx * theta_d` first reaches
    /// the NEAREST edge of the image (beyond it the picture is cut off by the frame, not by the
    /// lens). Found by stepping theta by 0.01 degree from 0; where the polynomial folds back (theta_d
    /// decreasing) the search stops at the step before. `None` when no angle up to 180 degrees
    /// reaches the edge (the calibration is unusable). 99.146 and 98.556 degrees on the real clip.
    pub fn usable_half_fov(&self) -> Option<f64> {
        let edge = self.cx.min(self.width - self.cx).min(self.cy).min(self.height - self.cy);
        let target = edge / self.fx;
        if !(target.is_finite() && target > 0.0) {
            return None;
        }
        let mut previous = 0.0f64;
        for step in 1..=18_000u32 {
            let degrees = f64::from(step) * 0.01;
            let t = degrees.to_radians();
            let t2 = t * t;
            let td = t * (1.0 + t2 * (self.k[0] + t2 * (self.k[1] + t2 * (self.k[2] + t2 * (self.k[3] + t2 * self.k[4])))));
            if !td.is_finite() || td < previous {
                return (step > 1).then(|| f64::from(step - 1) * 0.01);
            }
            if td >= target {
                return Some(degrees);
            }
            previous = td;
        }
        None
    }
}

fn rotation_x(a: f64) -> [[f64; 3]; 3] {
    let (s, c) = a.sin_cos();
    [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]]
}

fn rotation_y(a: f64) -> [[f64; 3]; 3] {
    let (s, c) = a.sin_cos();
    [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]]
}

fn rotation_z(a: f64) -> [[f64; 3]; 3] {
    let (s, c) = a.sin_cos();
    [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]]
}

fn multiply(a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0; 3]; 3];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}

/// The angles `(yaw, pitch, roll)` in degrees of the 360 view's lens parameters (the shader turns a
/// world direction by `Rz(roll) Rx(pitch) Ry(-yaw)` to get the lens's own frame) for a lens whose DJI
/// angles are `yaw`, `pitch` and `roll`: `E = Rz(-roll) Ry(-yaw) Rx(pitch - 90)` is the lens's pose,
/// and the view frame (y up, where DJI's is y down) mirrors it: `M = F E^T F`, `F = diag(1, -1, 1)`.
/// Verified on the real clip against the seam between the lenses: turning either lens of the result
/// by 0.75 degrees in yaw or roll made the overlap clearly worse.
pub fn view_angles(yaw: f64, pitch: f64, roll: f64) -> (f64, f64, f64) {
    let e = multiply(&multiply(&rotation_z(-roll.to_radians()), &rotation_y(-yaw.to_radians())), &rotation_x((pitch - 90.0).to_radians()));
    let f = [1.0, -1.0, 1.0];
    let mut m = [[0.0; 3]; 3];
    for (i, row) in m.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = f[i] * e[j][i] * f[j];
        }
    }
    // M = Rz(r) Rx(p) Ry(b): row 2 of Rx(p) Ry(b) is (-cos p sin b, sin p, cos p cos b).
    let p = m[2][1].clamp(-1.0, 1.0).asin();
    let b = (-m[2][0]).atan2(m[2][2]);
    let rest = multiply(&rotation_x(p), &rotation_y(b));
    let mut rest_t = [[0.0; 3]; 3];
    for (i, row) in rest_t.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = rest[j][i];
        }
    }
    let r = multiply(&m, &rest_t);
    let roll = r[1][0].atan2(r[0][0]);
    (-b.to_degrees(), p.to_degrees(), roll.to_degrees())
}

/// One `DewarpParams` message (numbers that are missing or not finite stay 0).
fn parse_lens(buf: &[u8]) -> LensModel {
    let mut l = LensModel { fx: 0.0, fy: 0.0, cx: 0.0, cy: 0.0, k: [0.0; 5], width: 0.0, height: 0.0, yaw: 0.0, pitch: 0.0, roll: 0.0 };
    let mut tangential: Vec<f64> = Vec::new();
    for (n, v) in fields(buf) {
        let x = v.number().filter(|x| x.is_finite());
        match (n, x) {
            (1, Some(x)) => l.fx = x,
            (2, Some(x)) => l.fy = x,
            (3, Some(x)) => l.cx = x,
            (4, Some(x)) => l.cy = x,
            (5..=8, Some(x)) => l.k[n as usize - 5] = x,
            (15, Some(x)) => l.k[4] = x,
            (10, Some(x)) => l.width = x,
            (11, Some(x)) => l.height = x,
            (12, Some(x)) => l.yaw = x,
            (13, Some(x)) => l.pitch = x,
            (14, Some(x)) => l.roll = x,
            // Repeated float: packed (one length-delimited field) or one fixed32 field per value.
            (20, _) => match v {
                Value::Bytes(b) => tangential.extend(b.as_chunks::<4>().0.iter().map(|c| f64::from(f32::from_le_bytes(*c)))),
                other => tangential.extend(other.number()),
            },
            _ => {}
        }
    }
    // Older firmware has no tangential terms and stores them in the place of k3 and k4.
    if tangential.iter().all(|p| *p == 0.0) {
        l.k[2] = 0.0;
        l.k[3] = 0.0;
    }
    l
}

/// The slave and master lens of the pair to use, from the 24 slots and the housing mode
/// (`extri_lens_mode`: 1 lens guards, 2 under water, else the bare camera: the first pair whose halves
/// are both filled, in field order, skipping the housing pairs).
fn choose_pair(slots: &[Option<LensModel>; SLOTS], mode: u64) -> Option<[LensModel; 2]> {
    let pair = |n: usize| -> Option<[LensModel; 2]> {
        let (slave, master) = (slots[2 * n].as_ref()?, slots[2 * n + 1].as_ref()?);
        (slave.filled() && master.filled()).then(|| [slave.clone(), master.clone()])
    };
    let wanted = match mode {
        1 => Some(2),
        2 => Some(4),
        _ => None,
    };
    wanted.and_then(pair).or_else(|| [0usize, 1, 5, 6, 7, 8, 9, 10, 11].into_iter().find_map(pair))
}

/// Whether `ClipMeta` names an Osmo 360 whose schema this module knows.
fn is_osmo_360(clip: &[u8]) -> bool {
    let Some(header) = message(clip, 1) else { return false };
    let text = |n| match first(header, n) {
        Some(Value::Bytes(b)) => String::from_utf8_lossy(b).to_ascii_lowercase(),
        _ => String::new(),
    };
    let product: String = text(10).chars().filter(char::is_ascii_alphanumeric).collect();
    product == "osmo360" || product == "djiosmo360" || text(1).contains("oq101")
}

/// The calibration in the first sample of the `djmd` track (a `ProductMeta` message). `None` when it
/// is not an Osmo 360 sample or has no complete pair of lenses.
pub fn parse_calibration(sample: &[u8]) -> Option<Calibration> {
    if !is_osmo_360(message(sample, 1)?) {
        return None;
    }
    let stream = message(sample, 2)?;
    let mode = match first(stream, 7) {
        Some(Value::Varint(m)) => m,
        _ => 0,
    };
    let mut slots: [Option<LensModel>; SLOTS] = std::array::from_fn(|_| None);
    for (n, v) in fields(message(stream, 6)?) {
        if let Value::Bytes(b) = v
            && (1..=SLOTS as u32).contains(&n)
            && slots[n as usize - 1].is_none()
        {
            slots[n as usize - 1] = Some(parse_lens(b));
        }
    }
    let [slave, master] = choose_pair(&slots, mode)?;
    Some(Calibration { lenses: [slave, master] })
}

/// [`read_calibration`] on any seekable source of `len` bytes.
pub fn read_calibration_reader<R: Read + Seek>(r: &mut R, len: u64) -> Option<Calibration> {
    parse_calibration(&read_samples(r, len, 1)?.pop()?)
}

/// The lens calibration of an Osmo 360 file: one sample of the `djmd` track, a few KB. `None` for any
/// other file, or when the calibration is missing or unreadable.
pub fn read_calibration(path: &Path) -> Option<Calibration> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    read_calibration_reader(&mut f, len)
}

// ---------------------------------------------------------------------------------------------
// MP4 sample tables

/// The boxes of the sample table of a data track.
struct SampleTable {
    stsc: BoxHdr,
    stsz: BoxHdr,
    stco: BoxHdr,
    wide: bool,
}

/// The sample table of `trak` when its sample entry is `djmd`.
fn djmd_table<R: Read + Seek>(r: &mut R, trak: &BoxHdr, len: u64, steps: &mut usize) -> Option<SampleTable> {
    let kids = children(r, trak.content(), trak.end(), len, steps, 32);
    let mdia = kids.iter().find(|k| &k.kind == b"mdia")?;
    let kids = children(r, mdia.content(), mdia.end(), len, steps, 16);
    let minf = kids.iter().find(|k| &k.kind == b"minf")?;
    let kids = children(r, minf.content(), minf.end(), len, steps, 16);
    let stbl = kids.iter().find(|k| &k.kind == b"stbl")?;
    let kids = children(r, stbl.content(), stbl.end(), len, steps, 32);
    let stsd = kids.iter().find(|k| &k.kind == b"stsd")?;
    // full box (4) + entry count (4), then the first sample entry.
    let entry = box_header(r, stsd.content() + 8, stsd.end(), len)?;
    if &entry.kind != b"djmd" {
        return None;
    }
    let find = |kind: &[u8; 4]| kids.iter().find(|k| &k.kind == kind).copied();
    let (stco, wide) = match find(b"stco") {
        Some(b) => (b, false),
        None => (find(b"co64")?, true),
    };
    Some(SampleTable { stsc: find(b"stsc")?, stsz: find(b"stsz")?, stco, wide })
}

/// Where the first `max` samples of a track are: `(file offset, size)`.
fn sample_locations<R: Read + Seek>(r: &mut R, t: &SampleTable, len: u64, max: usize) -> Option<Vec<(u64, u32)>> {
    // stsz: version/flags, uniform sample size, count, then one u32 per sample when not uniform.
    let head = read_at(r, t.stsz.content(), 12, len)?;
    let (uniform, count) = (be32(&head, 4)?, be32(&head, 8)? as usize);
    let n = count.min(max);
    let content = t.stsz.size.saturating_sub(t.stsz.hdr);
    let sizes: Vec<u32> = if uniform != 0 {
        vec![uniform; n]
    } else {
        if 12 + 4 * n as u64 > content {
            return None;
        }
        let b = read_at(r, t.stsz.content() + 12, 4 * n as u64, len)?;
        b.as_chunks::<4>().0.iter().map(|c| u32::from_be_bytes(*c)).collect()
    };

    // stsc: version/flags, count, then (first chunk, samples per chunk, description) per entry.
    let head = read_at(r, t.stsc.content(), 8, len)?;
    let entries = u64::from(be32(&head, 4)?).min(MAX_STSC).min(t.stsc.size.saturating_sub(t.stsc.hdr + 8) / 12);
    let b = read_at(r, t.stsc.content() + 8, 12 * entries, len)?;
    let runs: Vec<(u32, u32)> = b.as_chunks::<12>().0.iter().filter_map(|c| Some((be32(c, 0)?, be32(c, 4)?))).collect();

    // stco / co64: version/flags, count, then one offset per chunk. A chunk holds at least one
    // sample, so `n` chunks are enough.
    let head = read_at(r, t.stco.content(), 8, len)?;
    let width = if t.wide { 8 } else { 4 };
    let chunks = (u64::from(be32(&head, 4)?)).min(n as u64).min(t.stco.size.saturating_sub(t.stco.hdr + 8) / width);
    let b = read_at(r, t.stco.content() + 8, chunks * width, len)?;
    let offsets: Vec<u64> = if t.wide {
        b.as_chunks::<8>().0.iter().map(|c| u64::from_be_bytes(*c)).collect()
    } else {
        b.as_chunks::<4>().0.iter().map(|c| u64::from(u32::from_be_bytes(*c))).collect()
    };

    let mut out = Vec::with_capacity(n);
    let mut run = 0usize;
    for (i, &base) in offsets.iter().enumerate() {
        let chunk = i as u32 + 1;
        while runs.get(run + 1).is_some_and(|next| next.0 <= chunk) {
            run += 1;
        }
        let per_chunk = runs.get(run).map_or(0, |r| r.1);
        let mut at = base;
        for _ in 0..per_chunk {
            let Some(&size) = sizes.get(out.len()) else { return Some(out) };
            out.push((at, size));
            at = at.checked_add(u64::from(size))?;
        }
    }
    Some(out)
}

/// The first `max` samples of the first `djmd` track.
fn read_samples<R: Read + Seek>(r: &mut R, len: u64, max: usize) -> Option<Vec<Vec<u8>>> {
    let mut steps = 0usize;
    let moov = find_moov(r, len, &mut steps)?;
    let traks = children(r, moov.content(), moov.end(), len, &mut steps, 64);
    let table = traks.iter().filter(|k| &k.kind == b"trak").find_map(|k| djmd_table(r, k, len, &mut steps))?;
    let places = sample_locations(r, &table, len, max)?;
    if places.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(places.len());
    for (at, size) in places {
        // An unreadable or absurd sample is an empty one: the frame numbers stay in step.
        let sample = if u64::from(size) <= MAX_SAMPLE { read_at(r, at, u64::from(size), len) } else { None };
        out.push(sample.unwrap_or_default());
    }
    Some(out)
}

// ---------------------------------------------------------------------------------------------
// Motion data

/// One reading of the camera's attitude.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MotionSample {
    /// Microseconds since the first reading of the first packet: the packet's device-clock timestamp
    /// (which wraps; differences are taken modulo 2^32) plus `j` readings at the clip's rate.
    pub t_us: i64,
    /// Video frame index (the packet index).
    pub frame: u32,
    /// The camera's own fused attitude `w, x, y, z`, as stored.
    pub attitude: [f64; 4],
    /// Angular rate of the camera about its own sensor axes, rad/s: `2 log(q_prev^-1 q) / dt` of
    /// consecutive attitudes (made sign-continuous first). Zero for the first reading.
    pub gyro: [f64; 3],
}

/// The motion data of a clip.
#[derive(Debug, Clone, PartialEq)]
pub struct Motion {
    /// Readings per second (`ClipMeta.IMU_sampling_rate`, 1000 on the sample).
    pub rate_hz: f64,
    pub samples: Vec<MotionSample>,
}

/// The attitude readings of one packet: the timestamp of the first one and the quaternions.
fn parse_attitude(sample: &[u8]) -> Option<(u32, Vec<[f64; 4]>)> {
    let frame = message(sample, 3)?;
    let imu = message(frame, 3)?;
    let fused = message(imu, 2)?;
    let current = message(fused, 1)?;
    let timestamp = match first(current, 1) {
        Some(Value::Varint(t)) => t as u32,
        _ => 0,
    };
    let quaternions = fields(current)
        .filter_map(|(n, v)| match v {
            Value::Bytes(b) if n == 3 => Some(b),
            _ => None,
        })
        .map(|q| {
            let mut out = [0.0f64; 4];
            for (n, v) in fields(q) {
                if let (1..=4, Some(x)) = (n, v.number()) {
                    out[n as usize - 1] = x;
                }
            }
            out
        })
        .collect();
    Some((timestamp, quaternions))
}

fn quaternion_product(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [
        a[0] * b[0] - a[1] * b[1] - a[2] * b[2] - a[3] * b[3],
        a[0] * b[1] + a[1] * b[0] + a[2] * b[3] - a[3] * b[2],
        a[0] * b[2] - a[1] * b[3] + a[2] * b[0] + a[3] * b[1],
        a[0] * b[3] + a[1] * b[2] - a[2] * b[1] + a[3] * b[0],
    ]
}

/// The rotation vector (`2 log`) of the turn from `from` to `to`, both unit quaternions of the same
/// sign (`dot >= 0`).
fn rotation_vector(from: [f64; 4], to: [f64; 4]) -> [f64; 3] {
    let conjugate = [from[0], -from[1], -from[2], -from[3]];
    let q = quaternion_product(conjugate, to);
    let v = [q[1], q[2], q[3]];
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if n < 1e-12 {
        // Tiny turn: 2 log q = 2 v / w.
        let w = if q[0].abs() > 1e-12 { q[0] } else { 1.0 };
        return v.map(|x| 2.0 * x / w);
    }
    let angle = 2.0 * n.atan2(q[0]);
    v.map(|x| x / n * angle)
}

/// [`read_motion`] on any seekable source of `len` bytes.
pub fn read_motion_reader<R: Read + Seek>(r: &mut R, len: u64) -> Option<Motion> {
    let packets = read_samples(r, len, MAX_PACKETS)?;
    let clip = message(packets.first()?, 1)?;
    let rate = first(message(clip, 10)?, 1)?.number()?;
    if !(rate.is_finite() && rate > 0.0) {
        return None;
    }
    let mut samples = Vec::new();
    let mut base = 0i64;
    let mut last_stamp: Option<u32> = None;
    let mut last: Option<(i64, [f64; 4])> = None;
    for (frame, packet) in packets.iter().enumerate() {
        let Some((stamp, quaternions)) = parse_attitude(packet) else { continue };
        if let Some(previous) = last_stamp {
            base += i64::from(stamp.wrapping_sub(previous));
        }
        last_stamp = Some(stamp);
        for (j, q) in quaternions.iter().enumerate() {
            let norm = q.iter().map(|x| x * x).sum::<f64>().sqrt();
            if !(norm.is_finite() && norm > 1e-9) {
                continue;
            }
            let t_us = base + (j as f64 * 1e6 / rate).round() as i64;
            // Same hemisphere as the previous reading, so the difference is the short way round.
            let continuous = match last {
                Some((_, p)) if p.iter().zip(q).map(|(a, b)| a * b).sum::<f64>() < 0.0 => q.map(|x| -x),
                _ => *q,
            };
            let gyro = match last {
                Some((t, p)) if t_us > t => {
                    let dt = (t_us - t) as f64 * 1e-6;
                    rotation_vector(p, continuous).map(|x| x / dt)
                }
                _ => [0.0; 3],
            };
            samples.push(MotionSample { t_us, frame: frame as u32, attitude: *q, gyro });
            last = Some((t_us, continuous));
        }
    }
    (!samples.is_empty()).then_some(Motion { rate_hz: rate, samples })
}

/// The camera's motion data over the whole clip: one `djmd` sample per frame, about 1 KB each, read
/// one by one. Meant for a later continuous horizon levelling; nothing uses it yet.
///
/// What the Osmo 360 stores, and what it does not:
/// - Only DJI's FUSED attitude (`IMU_attitude_after_fusion.current_frame`, about 40 quaternions per
///   frame at the clip's rate), computed in the camera from its gyroscope and accelerometer. The raw
///   gyroscope and accelerometer readings are not in the file; they exist only on the Osmo 360 II,
///   which uses another schema. [`MotionSample::gyro`] is therefore derived from the fused attitude,
///   in the sensor's frame.
/// - The per-frame `camera_acc` (`FrameMetaOfCamera` field 10) is linear acceleration WITHOUT gravity
///   (magnitudes 0.6 to 5 on the sample), so it does not tell which way is up and is not used.
/// - How the sensor's axes lie in the 360 view (the sensor-to-view mapping) is unknown, and on the
///   sample the first 4 seconds of the fused attitude claim a 20 degree tilt that the picture does not
///   show. That is why the Osmo 360 is not levelled yet (`DualFisheye::can_level` stays false).
pub fn read_motion(path: &Path) -> Option<Motion> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    read_motion_reader(&mut f, len)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    const SAMPLE: &str = r"C:\WebDev\campioni-360\dji-osmo360\CAM_20250715191201_0003_D.OSV";

    fn real_sample() -> Option<std::path::PathBuf> {
        let dir = std::env::var_os("LANTERNA_CAMPIONI").map(std::path::PathBuf::from);
        let p = dir.map_or_else(|| std::path::PathBuf::from(SAMPLE), |d| d.join("dji-osmo360/CAM_20250715191201_0003_D.OSV"));
        if !p.is_file() {
            println!("SKIPPED: {} not found", p.display());
            return None;
        }
        Some(p)
    }

    // ---- protobuf and MP4 builders

    fn var(mut v: u64) -> Vec<u8> {
        let mut out = Vec::new();
        loop {
            let b = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                out.push(b);
                return out;
            }
            out.push(b | 0x80);
        }
    }

    fn vi(n: u32, v: u64) -> Vec<u8> {
        [var(u64::from(n) << 3), var(v)].concat()
    }

    fn f32f(n: u32, x: f32) -> Vec<u8> {
        [var(u64::from(n) << 3 | 5), x.to_le_bytes().to_vec()].concat()
    }

    fn len(n: u32, b: &[u8]) -> Vec<u8> {
        [var(u64::from(n) << 3 | 2), var(b.len() as u64), b.to_vec()].concat()
    }

    /// `DewarpParams` of the real clip's slave lens, with `fx` and the tangential terms changeable.
    fn lens_msg(fx: f32, tangential: Option<[f32; 2]>) -> Vec<u8> {
        let mut m = Vec::new();
        for (n, x) in [(1, fx), (2, 1046.17), (3, 1920.85), (4, 1916.73), (5, 0.068134), (6, -0.013797), (7, 0.0117944), (8, -0.00733225), (10, 3840.0), (11, 3840.0), (12, 179.546), (13, 90.6169), (14, -1.35563), (15, 0.00104408)] {
            m.extend(f32f(n, x));
        }
        if let Some(p) = tangential {
            m.extend(len(20, &[p[0].to_le_bytes(), p[1].to_le_bytes()].concat()));
        }
        m
    }

    /// A first `djmd` sample: `ClipMeta` of `product` (and IMU rate), `StreamMeta` with the lens slots.
    fn first_sample(product: &str, slots: &[(u32, Vec<u8>)], mode: Option<u64>) -> Vec<u8> {
        let proto: &[u8] = if product.contains("360") && !product.contains("II") { b"dvtm_oq101.proto" } else { b"dvtm_other.proto" };
        let header = [len(1, proto), len(10, product.as_bytes())].concat();
        let clip = [len(1, &header), len(10, &vi(1, 1000))].concat();
        let pano: Vec<u8> = slots.iter().flat_map(|(n, m)| len(*n, m)).collect();
        let mut stream = len(6, &pano);
        if let Some(m) = mode {
            stream.extend(vi(7, m));
        }
        [len(1, &clip), len(2, &stream)].concat()
    }

    /// A later sample: one `FrameMeta` with the attitude packet.
    fn frame_sample(stamp: u32, quaternions: &[[f32; 4]]) -> Vec<u8> {
        let mut att = vi(1, u64::from(stamp));
        for q in quaternions {
            let msg: Vec<u8> = q.iter().enumerate().flat_map(|(i, x)| f32f(i as u32 + 1, *x)).collect();
            att.extend(len(3, &msg));
        }
        let fused = len(1, &att);
        let imu = len(2, &fused);
        len(3, &len(3, &imu))
    }

    fn bx(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        [(payload.len() as u32 + 8).to_be_bytes().to_vec(), kind.to_vec(), payload.to_vec()].concat()
    }

    fn full(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        bx(kind, &[vec![0u8; 4], payload.to_vec()].concat())
    }

    fn be(v: u32) -> Vec<u8> {
        v.to_be_bytes().to_vec()
    }

    /// An MP4 with a decoy video track and a `djmd` track holding `samples`, `per_chunk` samples to a
    /// chunk. Samples are stored back to back after a decoy `free` box.
    fn mp4(samples: &[Vec<u8>], per_chunk: usize) -> Vec<u8> {
        let ftyp = bx(b"ftyp", b"isom\0\0\0\0");
        let data: Vec<u8> = samples.concat();
        let first = (ftyp.len() + 8) as u32;
        let mut offsets = Vec::new();
        let mut at = first;
        for chunk in samples.chunks(per_chunk) {
            offsets.push(at);
            at += chunk.iter().map(|s| s.len() as u32).sum::<u32>();
        }
        let sizes: Vec<u8> = samples.iter().flat_map(|s| be(s.len() as u32)).collect();
        let stbl = [
            full(b"stsd", &[be(1), bx(b"djmd", &[0u8; 8])].concat()),
            full(b"stsc", &[be(1), be(1), be(per_chunk as u32), be(1)].concat()),
            full(b"stsz", &[be(0), be(samples.len() as u32), sizes].concat()),
            full(b"stco", &[be(offsets.len() as u32), offsets.iter().flat_map(|o| be(*o)).collect()].concat()),
        ]
        .concat();
        let trak = |entry: &[u8; 4], stbl: &[u8]| {
            let stsd = full(b"stsd", &[be(1), bx(entry, &[0u8; 8])].concat());
            let stbl = if entry == b"djmd" { bx(b"stbl", stbl) } else { bx(b"stbl", &stsd) };
            bx(b"trak", &bx(b"mdia", &bx(b"minf", &stbl)))
        };
        let moov = bx(b"moov", &[trak(b"hvc1", &[]), trak(b"djmd", &stbl)].concat());
        [ftyp, bx(b"mdat", &data), moov].concat()
    }

    fn slots_for(product: &str) -> Vec<u8> {
        first_sample(product, &[(1, lens_msg(1046.38, Some([-0.0005, 0.0006]))), (2, lens_msg(1048.03, Some([-0.0005, 0.0006])))], None)
    }

    // ---- tests

    #[test]
    fn damaged_and_truncated_samples_give_none_and_never_panic() {
        let good = slots_for("Osmo 360");
        assert!(parse_calibration(&good).is_some());
        for n in 0..good.len() {
            assert_eq!(parse_calibration(&good[..n]), None, "prefix of {n} bytes");
        }
        for junk in [&[0xffu8; 40][..], &[0x0a, 0xff, 0xff, 0xff, 0xff, 0x0f][..], &[0x0b, 0x01][..], &[0x00][..], &[][..]] {
            assert_eq!(parse_calibration(junk), None);
            assert!(fields(junk).count() <= 1);
        }
        // Flipping any single byte never panics (it may still parse).
        for i in 0..good.len() {
            let mut bad = good.clone();
            bad[i] ^= 0xa5;
            let _ = parse_calibration(&bad);
        }
        assert_eq!(read_calibration_reader(&mut Cursor::new(&good[..]), good.len() as u64), None);
        assert_eq!(read_motion_reader(&mut Cursor::new(&[1u8, 2, 3][..]), 3), None);
    }

    #[test]
    fn only_the_osmo_360_schema_is_read() {
        assert!(parse_calibration(&slots_for("Osmo 360")).is_some());
        assert!(parse_calibration(&slots_for("DJI Osmo360")).is_some());
        assert_eq!(parse_calibration(&slots_for("Osmo 360 II")), None);
        assert_eq!(parse_calibration(&slots_for("Osmo Action 5")), None);
    }

    #[test]
    fn the_pair_is_chosen_by_housing_mode_then_by_order() {
        let pair = |a: u32, fx: f32| [(a, lens_msg(fx, Some([0.1, 0.1]))), (a + 1, lens_msg(fx + 1.0, Some([0.1, 0.1])))];
        let fx_of = |slots: &[(u32, Vec<u8>)], mode| {
            parse_calibration(&first_sample("Osmo 360", slots, mode)).map(|c| c.lenses.map(|l| l.fx.round()))
        };
        let all: Vec<_> = [(1, 100.0), (3, 300.0), (5, 500.0), (7, 700.0), (9, 900.0), (11, 1100.0)].into_iter().flat_map(|(a, fx)| pair(a, fx)).collect();
        // Slave (odd field) is track 0, master track 1.
        assert_eq!(fx_of(&all, None), Some([100.0, 101.0]));
        assert_eq!(fx_of(&all, Some(1)), Some([500.0, 501.0]));
        assert_eq!(fx_of(&all, Some(2)), Some([900.0, 901.0]));
        // Without the first pair, and with half a pair in front: the next filled non-housing pair.
        let rest: Vec<_> = all.iter().filter(|(n, _)| *n >= 4).cloned().collect();
        assert_eq!(fx_of(&rest, None), Some([1100.0, 1101.0]));
        let half: Vec<_> = pair(1, 100.0).into_iter().take(1).chain(pair(3, 300.0)).collect();
        assert_eq!(fx_of(&half, None), Some([300.0, 301.0]));
        // A housing mode whose pair is missing falls back to the bare camera.
        assert_eq!(fx_of(&pair(1, 100.0), Some(2)), Some([100.0, 101.0]));
        // Only housing pairs: nothing.
        let housing: Vec<_> = pair(5, 500.0).into_iter().chain(pair(7, 700.0)).collect();
        assert_eq!(fx_of(&housing, None), None);
        // A slot without a focal length is not filled.
        let empty = [(1, lens_msg(0.0, None)), (2, lens_msg(1000.0, None))];
        assert_eq!(fx_of(&empty, None), None);
    }

    #[test]
    fn without_tangential_terms_k3_and_k4_are_not_radial() {
        let k = |m: Vec<u8>| parse_lens(&m).k;
        let with = k(lens_msg(1000.0, Some([-0.0005, 0.0006])));
        assert!((with[2] - 0.0117944).abs() < 1e-7 && (with[3] + 0.00733225).abs() < 1e-7 && (with[4] - 0.00104408).abs() < 1e-8, "{with:?}");
        for none in [k(lens_msg(1000.0, None)), k(lens_msg(1000.0, Some([0.0, 0.0])))] {
            assert_eq!((none[2], none[3]), (0.0, 0.0));
            assert!((none[0] - 0.068134).abs() < 1e-7 && (none[4] - 0.00104408).abs() < 1e-8);
        }
        // Repeated unpacked fixed32 values count as well.
        let mut m = lens_msg(1000.0, None);
        m.extend(f32f(20, 0.001));
        assert!((parse_lens(&m).k[2] - 0.0117944).abs() < 1e-7);
    }

    fn real_lens() -> LensModel {
        let l = parse_lens(&lens_msg(1046.38, Some([-0.0005, 0.0006])));
        LensModel { fy: 1046.17, ..l }
    }

    #[test]
    fn the_usable_field_is_where_the_polynomial_reaches_the_nearest_edge() {
        let slave = real_lens();
        let slave_fov = slave.usable_half_fov().expect("fov");
        // The step of 0.01 degree after the exact 99.105 where fx * theta_d reaches the nearest edge (cy).
        assert!((slave_fov - 99.11).abs() < 0.0011, "{slave_fov}");
        let master = LensModel {
            fx: 1048.03,
            cx: 1910.77,
            cy: 1916.24,
            k: [0.0644356, -0.00886799, 0.00849704, -0.00639127, 0.000955506],
            ..slave.clone()
        };
        let master_fov = master.usable_half_fov().expect("fov");
        assert!((master_fov - 98.56).abs() < 0.0011, "{master_fov}");
        // Equidistant lens with its image circle 1000 px in radius, 500 px/rad: reaches it at 2 rad.
        let plain = LensModel { fx: 500.0, cx: 1000.0, cy: 1000.0, width: 2000.0, height: 2000.0, k: [0.0; 5], ..slave.clone() };
        assert!((plain.usable_half_fov().unwrap() - 2.0f64.to_degrees()).abs() < 0.011);
        // Never reaches the edge within 180 degrees: unusable. Folds back first: stops at the fold.
        assert_eq!(LensModel { fx: 100.0, ..plain.clone() }.usable_half_fov(), None);
        let fold = LensModel { fx: 300.0, k: [-0.5, 0.0, 0.0, 0.0, 0.0], ..plain };
        // theta_d = t (1 - 0.5 t^2) peaks at t = sqrt(2/3) = 46.8 degrees, below the target.
        assert!((fold.usable_half_fov().unwrap() - 46.77).abs() < 0.05);
        assert_eq!(LensModel { cx: -5.0, ..slave }.usable_half_fov(), None);
    }

    #[test]
    fn dji_angles_become_the_view_lens_angles() {
        let close = |got: (f64, f64, f64), want: (f64, f64, f64)| {
            assert!((got.0 - want.0).abs() < 1e-3 && (got.1 - want.1).abs() < 1e-3 && (got.2 - want.2).abs() < 1e-3, "{got:?} {want:?}");
        };
        close(view_angles(179.546, 90.6169, -1.35563), (-179.5607, 0.6275, -1.3557));
        close(view_angles(-0.522708, 90.5975, 0.403851), (0.5185, 0.6012, -0.4039));
        close(view_angles(0.0, 90.0, 0.0), (0.0, 0.0, 0.0));
    }

    #[test]
    fn a_synthetic_file_gives_calibration_and_motion() {
        let theta = 0.001f32; // radians per reading about z
        let q = |i: f32| [(i * theta / 2.0).cos(), 0.0, 0.0, (i * theta / 2.0).sin()];
        // Packet 0 also carries ClipMeta/StreamMeta (as in the real file); packet 1's timestamp wraps.
        let mut p0 = slots_for("Osmo 360");
        p0.extend(frame_sample(u32::MAX - 999, &[q(0.0), q(1.0), q(2.0)]));
        let mut neg = q(5.0);
        for x in &mut neg {
            *x = -*x;
        }
        // The sign flip must not show up as a spin; a NaN and a zero reading are skipped.
        let p1 = frame_sample(1000, &[q(3.0), q(4.0), neg, [f32::NAN, 0.0, 0.0, 0.0], [0.0; 4], q(6.0)]);
        let p2 = vec![0xffu8; 5];
        for per_chunk in [1, 2, 3] {
            let file = mp4(&[p0.clone(), p1.clone(), p2.clone()], per_chunk);
            let n = file.len() as u64;
            let cal = read_calibration_reader(&mut Cursor::new(&file[..]), n).expect("calibration");
            assert_eq!(cal.lenses[0].fx.round(), 1046.0);
            assert_eq!(cal.lenses[1].fx.round(), 1048.0);
            let m = read_motion_reader(&mut Cursor::new(&file[..]), n).expect("motion");
            assert_eq!(m.rate_hz, 1000.0);
            let t: Vec<i64> = m.samples.iter().map(|s| s.t_us).collect();
            let frames: Vec<u32> = m.samples.iter().map(|s| s.frame).collect();
            // Packet 1 starts 2000 us after packet 0 across the wrap; its 6 readings (two skipped) keep their slots.
            assert_eq!(t, vec![0, 1000, 2000, 2000, 3000, 4000, 7000], "{per_chunk}");
            assert_eq!(frames, vec![0, 0, 0, 1, 1, 1, 1]);
            assert_eq!(m.samples[0].gyro, [0.0; 3]);
            // 0.001 rad per reading, 1000 readings per second: 1 rad/s about z (in the quaternion's frame).
            for s in &m.samples[1..3] {
                assert!((s.gyro[2] - 1.0).abs() < 1e-3 && s.gyro[0].abs() < 1e-6 && s.gyro[1].abs() < 1e-6, "{:?}", s.gyro);
            }
            // The negated reading is stored as it was, and still spins the same way.
            assert!(m.samples[5].attitude[0] < 0.0);
            assert!((m.samples[5].gyro[2] - 1.0).abs() < 1e-3, "{:?}", m.samples[5].gyro);
            assert!(m.samples.iter().all(|s| s.gyro.iter().all(|g| g.is_finite())));
        }
    }

    #[test]
    fn the_motion_needs_a_sampling_rate() {
        let header = len(1, &len(10, b"Osmo 360"));
        let p0 = [len(1, &header), frame_sample(0, &[[1.0, 0.0, 0.0, 0.0]])].concat();
        let file = mp4(&[p0], 1);
        assert_eq!(read_motion_reader(&mut Cursor::new(&file[..]), file.len() as u64), None);
    }

    #[test]
    fn a_file_without_a_djmd_track_has_neither() {
        let file = bx(b"moov", &bx(b"trak", &bx(b"mdia", &bx(b"minf", &bx(b"stbl", &full(b"stsd", &[be(1), bx(b"hvc1", &[0u8; 8])].concat()))))));
        assert_eq!(read_calibration_reader(&mut Cursor::new(&file[..]), file.len() as u64), None);
        assert_eq!(read_motion_reader(&mut Cursor::new(&file[..]), file.len() as u64), None);
        assert_eq!(read_calibration(Path::new("Z:/missing/file.osv")), None);
        assert_eq!(read_motion(Path::new("Z:/missing/file.osv")), None);
    }

    #[test]
    fn the_real_osmo_360_clip_has_its_calibration() {
        let Some(p) = real_sample() else { return };
        let c = read_calibration(&p).expect("calibration");
        let (slave, master) = (&c.lenses[0], &c.lenses[1]);
        let near = |a: f64, b: f64, tol: f64| (a - b).abs() <= tol;
        assert!(near(slave.fx, 1046.38, 0.01) && near(slave.cx, 1920.85, 0.01) && near(slave.cy, 1916.73, 0.01), "{slave:?}");
        assert!(near(master.fx, 1048.03, 0.01) && near(master.cx, 1910.77, 0.01) && near(master.cy, 1916.24, 0.01), "{master:?}");
        assert!(near(slave.k[0], 0.068134, 1e-6) && near(slave.k[2], 0.0117944, 1e-6) && near(slave.k[4], 0.00104408, 1e-7));
        assert!(near(master.k[0], 0.0644356, 1e-6) && near(master.k[3], -0.00639127, 1e-6));
        assert_eq!((slave.width, slave.height), (3840.0, 3840.0));
        // The usable fields (the search steps by 0.01 degree).
        assert!(near(slave.usable_half_fov().unwrap(), 99.11, 0.011) && near(master.usable_half_fov().unwrap(), 98.56, 0.011));
        assert!(near(slave.yaw, 179.546, 1e-3) && near(master.yaw, -0.522708, 1e-3));
    }

    #[test]
    fn the_real_osmo_360_clip_has_its_motion() {
        let Some(p) = real_sample() else { return };
        let m = read_motion(&p).expect("motion");
        assert_eq!(m.rate_hz, 1000.0);
        assert!((22_000..=24_500).contains(&m.samples.len()), "{}", m.samples.len());
        assert!(m.samples.windows(2).all(|w| w[1].t_us > w[0].t_us), "t_us is not increasing");
        assert!(m.samples.iter().all(|s| (s.attitude.iter().map(|x| x * x).sum::<f64>().sqrt() - 1.0).abs() < 1e-2));
        assert!(m.samples.iter().all(|s| s.gyro.iter().all(|g| g.is_finite())));
        assert_eq!(m.samples[0].frame, 0);
        assert!(m.samples.last().unwrap().frame >= 580);
        // 585 frames at 25 fps are 23.4 s.
        let seconds = m.samples.last().unwrap().t_us as f64 * 1e-6;
        assert!((22.0..25.0).contains(&seconds), "{seconds}");
    }
}
