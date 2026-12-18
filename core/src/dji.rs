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
//! `PanoDewarpParams` holds 24 `DewarpParams` slots. Field `2n - 1` is the "slave" lens and `2n` the
//! "master" lens of pair `n`: (1,2) native refine, (3,4) native refine far, (5,6) lens guards, (7,8)
//! and (9,10) the waterproof housing above and under water, (11,12) native, then a ladder of
//! refine-far pairs up to (23,24). [`LensModel`] is one slot. The master lens is the front one (yaw
//! about 0), the slave looks backward (yaw about 180).
//!
//! Two schemas are known ([`Schema`]), chosen by the product name in `ClipMeta` (field 1, header
//! field 10), and only for an unknown name by the proto file name (header field 1):
//! - `dvtm_oq101` (product "Osmo 360" / "DJI Osmo360"): `PanoDewarpParams` is `StreamMeta` field 6,
//!   `extri_lens_mode` field 7, the IMU rate `ClipMeta` field 10. The master lens was recorded to
//!   video track 1, the slave to track 0.
//! - `wa530` / "Eagle 4" (products "Osmo 360 II", "Osmo 360 Air", "DJI Avata360"; the Osmo 360 II
//!   names its proto file "dvtm_OQ102.proto", which says nothing, so only the product name counts
//!   there): `PanoDewarpParams` is `StreamMeta` field 5, `extri_lens_mode` field 6, the IMU rate
//!   `ClipMeta` field 8 (a message holding the rate as field 1). The master lens is on video track
//!   0 (checked on a real Osmo 360 II clip: track 0 shows the road ahead) and the slave on track 1.
//!
//! Any other camera is not read. [`Calibration::lenses`] is always in track order.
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

/// The calibration of a DJI 360 clip, the lenses in video track order: the first is the lens of track
/// 0 (the left half of the merged frame), the second that of track 1. Which of the two looks forward
/// depends on the camera ([`Schema::master_track`]); it is the one whose yaw is nearest 0.
#[derive(Debug, Clone, PartialEq)]
pub struct Calibration {
    pub lenses: [LensModel; 2],
}

/// How a DJI 360 camera lays out its `djmd` messages (see the module documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Schema {
    /// `dvtm_oq101`: the Osmo 360.
    Oq101,
    /// `wa530` ("Eagle 4"): the Osmo 360 II, Osmo 360 Air and DJI Avata360.
    Wa530,
}

impl Schema {
    /// `StreamMeta` field of the `PanoDewarpParams`.
    fn dewarp_field(self) -> u32 {
        match self {
            Schema::Oq101 => 6,
            Schema::Wa530 => 5,
        }
    }

    /// `StreamMeta` field of `extri_lens_mode`.
    fn mode_field(self) -> u32 {
        self.dewarp_field() + 1
    }

    /// `ClipMeta` field of the IMU sampling rate.
    fn rate_field(self) -> u32 {
        match self {
            Schema::Oq101 => 10,
            Schema::Wa530 => 8,
        }
    }

    /// The video track (0 or 1) that holds the master lens, the one looking forward.
    pub fn master_track(self) -> usize {
        match self {
            Schema::Oq101 => 1,
            Schema::Wa530 => 0,
        }
    }

    /// The schema of the camera that wrote `clip` (`ClipMeta`): by product name first, else for a
    /// name that is not known by the proto file name. Not by guessing from a name like "OQ102".
    fn of_clip(clip: &[u8]) -> Option<Schema> {
        let header = message(clip, 1)?;
        let text = |n| match first(header, n) {
            Some(Value::Bytes(b)) => String::from_utf8_lossy(b).to_ascii_lowercase(),
            _ => String::new(),
        };
        let product: String = text(10).chars().filter(char::is_ascii_alphanumeric).collect();
        match product.strip_prefix("dji").unwrap_or(&product) {
            "osmo360" => return Some(Schema::Oq101),
            "osmo360ii" | "osmo360air" | "avata360" => return Some(Schema::Wa530),
            _ => {}
        }
        let proto = text(1);
        if proto.contains("oq101") {
            Some(Schema::Oq101)
        } else if proto.contains("wa530") {
            Some(Schema::Wa530)
        } else {
            None
        }
    }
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

/// The calibration in the first sample of the `djmd` track (a `ProductMeta` message). `None` when it
/// is not a sample of a known DJI 360 camera or has no complete pair of lenses.
pub fn parse_calibration(sample: &[u8]) -> Option<Calibration> {
    let schema = Schema::of_clip(message(sample, 1)?)?;
    let stream = message(sample, 2)?;
    let mode = match first(stream, schema.mode_field()) {
        Some(Value::Varint(m)) => m,
        _ => 0,
    };
    let mut slots: [Option<LensModel>; SLOTS] = std::array::from_fn(|_| None);
    for (n, v) in fields(message(stream, schema.dewarp_field())?) {
        if let Value::Bytes(b) = v
            && (1..=SLOTS as u32).contains(&n)
            && slots[n as usize - 1].is_none()
        {
            slots[n as usize - 1] = Some(parse_lens(b));
        }
    }
    let [slave, master] = choose_pair(&slots, mode)?;
    let lenses = if schema.master_track() == 1 { [slave, master] } else { [master, slave] };
    Some(Calibration { lenses })
}

/// [`read_calibration`] on any seekable source of `len` bytes.
pub fn read_calibration_reader<R: Read + Seek>(r: &mut R, len: u64) -> Option<Calibration> {
    parse_calibration(&read_samples(r, len, 1)?.pop()?)
}

/// The lens calibration of a DJI 360 file: one sample of the `djmd` track, a few KB. `None` for any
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
    /// (which wraps; differences are taken modulo 2^32) plus `j` readings at the clip's rate. Raw
    /// readings are never earlier than 1 microsecond after the one before.
    pub t_us: i64,
    /// Video frame index (the packet index).
    pub frame: u32,
    /// The camera's own fused attitude `w, x, y, z`, as stored; the identity when the packet has
    /// readings but no fused attitude (or fewer attitudes than readings).
    pub attitude: [f64; 4],
    /// Angular rate of the camera about its own sensor axes, rad/s. The raw gyroscope reading when
    /// the file has one ([`Schema::Wa530`]); otherwise `2 log(q_prev^-1 q) / dt` of consecutive fused
    /// attitudes (made sign-continuous first), zero for the first reading.
    pub gyro: [f64; 3],
    /// The raw accelerometer reading in g, in the sensor's axes (gravity included: the mean over the
    /// Osmo 360 II sample is 1 g, -0.99 on z, while single readings swing between 0.4 and 4.6 g with
    /// the engine's vibration); `None` when the file stores no raw readings ([`Schema::Oq101`]).
    pub acc: Option<[f64; 3]>,
}

/// The motion data of a clip.
#[derive(Debug, Clone, PartialEq)]
pub struct Motion {
    /// Readings per second (`ClipMeta.IMU_sampling_rate`, 1000 on both samples).
    pub rate_hz: f64,
    pub samples: Vec<MotionSample>,
}

/// What one packet (frame) holds of the motion data: the device-clock timestamp of the first
/// reading, the fused attitudes and the raw readings `(gyroscope rad/s, accelerometer g)`.
struct Packet {
    stamp: u32,
    quaternions: Vec<[f64; 4]>,
    raw: Vec<([f64; 3], [f64; 3])>,
}

/// The quaternions of a `DeviceAttitude` (`current`): timestamp field 1, one quaternion per field 3.
fn parse_attitude(current: &[u8]) -> (u32, Vec<[f64; 4]>) {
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
    (timestamp, quaternions)
}

/// The motion data of one packet. `FrameMeta` (3) holds `FrameMetaOfIMU` (3), whose fused attitude is
/// field 2 (`DeviceMultiAttitude`, its `current_frame` field 1) on the Osmo 360. The wa530 schema
/// also has a single `DeviceAttitude` at field 4 and the raw readings (`DeviceRawAttitude`) at field
/// 5: timestamp in microseconds (field 1, the first reading) and one `ImuRawData` per reading
/// (field 2: gyroscope x, y, z in rad/s as fields 1 to 3, accelerometer x, y, z in g as fields 4 to
/// 6, floats). `None` when the packet has neither.
fn parse_packet(sample: &[u8], schema: Schema) -> Option<Packet> {
    let imu = message(message(sample, 3)?, 3)?;
    let multi = message(imu, 2).and_then(|m| message(m, 1));
    let fused = match schema {
        Schema::Oq101 => multi,
        Schema::Wa530 => message(imu, 4).or(multi),
    };
    let (mut stamp, quaternions) = fused.map_or((0, Vec::new()), parse_attitude);
    let mut raw = Vec::new();
    if schema == Schema::Wa530
        && let Some(r) = message(imu, 5)
    {
        if fused.is_none()
            && let Some(Value::Varint(t)) = first(r, 1)
        {
            stamp = t as u32;
        }
        for (n, v) in fields(r) {
            let Value::Bytes(b) = v else { continue };
            if n != 2 {
                continue;
            }
            let mut x = [0.0f64; 6];
            for (i, v) in fields(b) {
                if let (1..=6, Some(f)) = (i, v.number()) {
                    x[i as usize - 1] = f;
                }
            }
            raw.push(([x[0], x[1], x[2]], [x[3], x[4], x[5]]));
        }
    }
    (fused.is_some() || !raw.is_empty()).then_some(Packet { stamp, quaternions, raw })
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
    let schema = Schema::of_clip(clip)?;
    let rate = first(message(clip, schema.rate_field())?, 1)?.number()?;
    if !(rate.is_finite() && rate > 0.0) {
        return None;
    }
    let mut samples = Vec::new();
    let mut base = 0i64;
    let mut last_stamp: Option<u32> = None;
    let mut last: Option<(i64, [f64; 4])> = None;
    let mut last_t: Option<i64> = None;
    for (frame, packet) in packets.iter().enumerate() {
        let Some(Packet { stamp, quaternions, raw }) = parse_packet(packet, schema) else { continue };
        if let Some(previous) = last_stamp {
            base += i64::from(stamp.wrapping_sub(previous));
        }
        last_stamp = Some(stamp);
        // The raw readings, when there are any, set the readings; else the fused attitudes do.
        for j in 0..quaternions.len().max(raw.len()) {
            let q = quaternions.get(j).copied();
            let reading = raw.get(j).copied();
            let mut t_us = base + (j as f64 * 1e6 / rate).round() as i64;
            // The device clock's packets start up to 0.125 ms off their nominal spacing, so a packet
            // of 41 readings can run into the next one (seen on the Osmo 360 II): raw readings are
            // kept in order, 1 microsecond apart where they would otherwise tie or cross.
            if reading.is_some()
                && let Some(t) = last_t
            {
                t_us = t_us.max(t + 1);
            }
            if let Some(q) = q {
                let norm = q.iter().map(|x| x * x).sum::<f64>().sqrt();
                if !(norm.is_finite() && norm > 1e-9) {
                    continue;
                }
            }
            if reading.is_some_and(|(g, a)| !g.iter().chain(&a).all(|x| x.is_finite())) {
                continue;
            }
            // Same hemisphere as the previous reading, so the difference is the short way round.
            let continuous = q.map(|q| match last {
                Some((_, p)) if p.iter().zip(&q).map(|(a, b)| a * b).sum::<f64>() < 0.0 => q.map(|x| -x),
                _ => q,
            });
            let derived = match (last, continuous) {
                (Some((t, p)), Some(c)) if t_us > t => {
                    let dt = (t_us - t) as f64 * 1e-6;
                    rotation_vector(p, c).map(|x| x / dt)
                }
                _ => [0.0; 3],
            };
            samples.push(MotionSample {
                t_us,
                frame: frame as u32,
                attitude: q.unwrap_or([1.0, 0.0, 0.0, 0.0]),
                gyro: reading.map_or(derived, |(g, _)| g),
                acc: reading.map(|(_, a)| a),
            });
            last_t = Some(t_us);
            if let Some(c) = continuous {
                last = Some((t_us, c));
            }
        }
    }
    (!samples.is_empty()).then_some(Motion { rate_hz: rate, samples })
}

/// The camera's motion data over the whole clip: one `djmd` sample per frame, read one by one. Meant
/// for a later continuous horizon levelling; nothing uses it yet.
///
/// What the Osmo 360 stores, and what it does not:
/// - Only DJI's FUSED attitude (`IMU_attitude_after_fusion.current_frame`, about 40 quaternions per
///   frame at the clip's rate), computed in the camera from its gyroscope and accelerometer. The raw
///   gyroscope and accelerometer readings are not in its file. [`MotionSample::gyro`] is therefore
///   derived from the fused attitude, in the sensor's frame, and [`MotionSample::acc`] is `None`.
/// - The Osmo 360 II (and Air, Avata360, [`Schema::Wa530`]) stores both: about 40 raw readings per
///   frame at 1000 Hz (10 372 in 258 packets on a 10.3 s clip),
///   which become [`MotionSample::gyro`] and [`MotionSample::acc`], plus the fused attitude when the
///   packet has it.
/// - The per-frame `camera_acc` (`FrameMetaOfCamera` field 10) is linear acceleration WITHOUT gravity
///   (magnitudes 0.6 to 5 on the sample), so it does not tell which way is up and is not used.
/// - How the sensor's axes lie in the 360 view (the sensor-to-view mapping) is unknown, and on the
///   sample the first 4 seconds of the fused attitude claim a 20 degree tilt that the picture does not
///   show. That is why the Osmo 360 is not levelled yet (`DualFisheye::can_level` stays false).
/// - No DJI camera is levelled: the sensor-to-view axis mapping is not verified on any of them. The
///   only Osmo 360 II sample is a level motorbike ride, whose accelerometer reads about -1 g on the
///   sensor's z axis throughout, which fixes one axis and says nothing of the others.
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

    /// A first `djmd` sample of the wa530 schema: the product name and proto file name in the header,
    /// the IMU rate at `ClipMeta` field 8, the lens slots at `StreamMeta` field 5, the mode at 6.
    fn wa_first_sample(product: &str, proto: &str, slots: &[(u32, Vec<u8>)], mode: Option<u64>) -> Vec<u8> {
        let header = [len(1, proto.as_bytes()), len(10, product.as_bytes())].concat();
        let clip = [len(1, &header), len(8, &vi(1, 1000))].concat();
        let pano: Vec<u8> = slots.iter().flat_map(|(n, m)| len(*n, m)).collect();
        let mut stream = len(5, &pano);
        if let Some(m) = mode {
            stream.extend(vi(6, m));
        }
        [len(1, &clip), len(2, &stream)].concat()
    }

    /// A wa530 frame: raw readings `(gyroscope, accelerometer)` from `stamp` (microseconds) and, when
    /// given, the single fused attitude (`DeviceAttitude`, field 4) with its own timestamp.
    fn wa_frame_sample(stamp: u64, raw: &[([f32; 3], [f32; 3])], fused: Option<(u32, &[[f32; 4]])>) -> Vec<u8> {
        let mut imu = Vec::new();
        if let Some((t, quaternions)) = fused {
            let mut att = vi(1, u64::from(t));
            for q in quaternions {
                let msg: Vec<u8> = q.iter().enumerate().flat_map(|(i, x)| f32f(i as u32 + 1, *x)).collect();
                att.extend(len(3, &msg));
            }
            imu.extend(len(4, &att));
        }
        let mut r = vi(1, stamp);
        for (g, a) in raw {
            let msg: Vec<u8> = g.iter().chain(a).enumerate().flat_map(|(i, x)| f32f(i as u32 + 1, *x)).collect();
            r.extend(len(2, &msg));
        }
        imu.extend(len(5, &r));
        len(3, &len(3, &imu))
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
        assert_eq!(parse_calibration(&slots_for("Osmo Action 5")), None);
        // The wa530 products need the wa530 layout: the Osmo 360's slots (field 6) are not read for them.
        assert_eq!(parse_calibration(&slots_for("Osmo 360 II")), None);
    }

    #[test]
    fn the_schema_is_chosen_by_product_name_then_by_proto_file_name() {
        let schema = |product: &str, proto: &str| {
            let header = [len(1, proto.as_bytes()), len(10, product.as_bytes())].concat();
            Schema::of_clip(&len(1, &header))
        };
        for product in ["Osmo 360", "DJI Osmo360", "DJI OSMO 360"] {
            assert_eq!(schema(product, "dvtm_OQ101.proto"), Some(Schema::Oq101), "{product}");
            // The product name wins over a proto file name of the other schema.
            assert_eq!(schema(product, "dvtm_wa530.proto"), Some(Schema::Oq101), "{product}");
        }
        for product in ["Osmo 360 II", "DJI Osmo 360 II", "Osmo 360 Air", "DJI Avata360", "DJI Avata 360"] {
            assert_eq!(schema(product, "dvtm_OQ102.proto"), Some(Schema::Wa530), "{product}");
            assert_eq!(schema(product, "dvtm_oq101.proto"), Some(Schema::Wa530), "{product}");
        }
        // An unknown product name falls back on the proto file name, and "OQ102" says nothing.
        assert_eq!(schema("Some Camera", "dvtm_oq101.proto"), Some(Schema::Oq101));
        assert_eq!(schema("", "dvtm_wa530.proto"), Some(Schema::Wa530));
        assert_eq!(schema("Some Camera", "dvtm_OQ102.proto"), None);
        assert_eq!(schema("Osmo Action 5", "dvtm_ac203.proto"), None);
        assert_eq!(Schema::of_clip(&[]), None);
    }

    #[test]
    fn the_wa530_master_lens_is_on_track_0_and_the_osmo_360_s_on_track_1() {
        let lens = |fx: f32| lens_msg(fx, Some([0.1, 0.1]));
        // Field 1 is the slave, 2 the master, in both schemas.
        let wa = wa_first_sample("Osmo 360 II", "dvtm_OQ102.proto", &[(1, lens(1000.0)), (2, lens(1001.0))], None);
        let c = parse_calibration(&wa).expect("wa530");
        assert_eq!(c.lenses.map(|l| l.fx.round()), [1001.0, 1000.0]);
        let oq = first_sample("Osmo 360", &[(1, lens(1000.0)), (2, lens(1001.0))], None);
        assert_eq!(parse_calibration(&oq).expect("oq101").lenses.map(|l| l.fx.round()), [1000.0, 1001.0]);
        assert_eq!((Schema::Wa530.master_track(), Schema::Oq101.master_track()), (0, 1));
        // The housing mode is field 6 of the wa530 StreamMeta (1: lens guards, pair 3).
        let pair = |n: u32, fx: f32| [(n, lens(fx)), (n + 1, lens(fx + 1.0))];
        let all: Vec<_> = pair(1, 100.0).into_iter().chain(pair(5, 500.0)).collect();
        let guards = parse_calibration(&wa_first_sample("Osmo 360 Air", "x", &all, Some(1))).expect("guards");
        assert_eq!(guards.lenses.map(|l| l.fx.round()), [501.0, 500.0]);
        // The wa530 rate is field 8 of ClipMeta, not 10.
        let mut rate_in_oq_field = wa_first_sample("Osmo 360 II", "x", &[(1, lens(1.0))], None);
        rate_in_oq_field.extend(len(1, &len(10, &vi(1, 1000))));
        let file = mp4(&[rate_in_oq_field], 1);
        assert_eq!(read_motion_reader(&mut Cursor::new(&file[..]), file.len() as u64), None);
    }

    #[test]
    fn wa530_motion_comes_from_the_raw_readings_with_the_fused_attitude_beside_them() {
        let theta = 0.001f32;
        let q = |i: f32| [(i * theta / 2.0).cos(), 0.0, 0.0, (i * theta / 2.0).sin()];
        let reading = |gz: f32| ([0.0, 0.0, gz], [0.0, 0.0, -1.0]);
        let mut p0 = wa_first_sample("Osmo 360 II", "dvtm_OQ102.proto", &[(1, lens_msg(1000.0, None)), (2, lens_msg(1001.0, None))], None);
        // Raw readings with their own timestamp (microseconds); the fused attitude's stamp is the one
        // that places them when it is there.
        p0.extend(wa_frame_sample(5_000_000, &[reading(1.0), reading(2.0), reading(3.0)], Some((100, &[q(0.0), q(1.0), q(2.0)]))));
        // No fused attitude in this frame: the raw timestamp places the readings (2000 us later); one
        // reading is not finite and is skipped.
        let p1 = wa_frame_sample(5_002_100, &[reading(4.0), ([f32::NAN, 0.0, 0.0], [0.0; 3]), reading(6.0)], None);
        // Not even raw readings: skipped.
        let p2 = len(3, &len(3, &[]));
        let file = mp4(&[p0, p1, p2], 2);
        let m = read_motion_reader(&mut Cursor::new(&file[..]), file.len() as u64).expect("motion");
        assert_eq!(m.rate_hz, 1000.0);
        // Packet 1 has no stamp from the attitude: its timestamp (truncated to 32 bits) is compared with
        // packet 0's fused one, so only its readings' order and spacing are asserted.
        assert_eq!(m.samples.len(), 5);
        assert_eq!(m.samples.iter().map(|s| s.frame).collect::<Vec<_>>(), vec![0, 0, 0, 1, 1]);
        let t: Vec<i64> = m.samples.iter().map(|s| s.t_us).collect();
        assert_eq!(&t[..3], &[0, 1000, 2000]);
        assert_eq!(t[4] - t[3], 2000);
        // The gyroscope is the raw one (not derived from the attitudes) and the accelerometer is kept.
        assert_eq!(m.samples.iter().map(|s| s.gyro[2]).collect::<Vec<_>>(), vec![1.0, 2.0, 3.0, 4.0, 6.0]);
        assert!(m.samples.iter().all(|s| s.acc == Some([0.0, 0.0, -1.0])));
        // The fused attitude is as stored where there is one, the identity where there is none.
        assert!((m.samples[1].attitude[3] - (theta / 2.0).sin() as f64).abs() < 1e-7);
        assert_eq!(m.samples[3].attitude, [1.0, 0.0, 0.0, 0.0]);
        // The Osmo 360 keeps deriving the gyroscope and has no accelerometer.
        let oq = mp4(&[{
            let mut p = slots_for("Osmo 360");
            p.extend(frame_sample(0, &[q(0.0), q(1.0)]));
            p
        }], 1);
        let m = read_motion_reader(&mut Cursor::new(&oq[..]), oq.len() as u64).expect("oq101");
        assert!(m.samples.iter().all(|s| s.acc.is_none()));
        assert!((m.samples[1].gyro[2] - 1.0).abs() < 1e-3);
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

    const SAMPLE_II: &str = r"C:\WebDev\campioni-360\dji-osmo360-ii\CAM_20260822131942_0016_D_1.osv";

    /// The Osmo 360 II sample: a level motorbike ride, 10.3 s.
    fn real_sample_ii() -> Option<std::path::PathBuf> {
        let dir = std::env::var_os("LANTERNA_CAMPIONI").map(std::path::PathBuf::from);
        let p = dir.map_or_else(|| std::path::PathBuf::from(SAMPLE_II), |d| d.join("dji-osmo360-ii/CAM_20260822131942_0016_D_1.osv"));
        if !p.is_file() {
            println!("SKIPPED: {} not found", p.display());
            return None;
        }
        Some(p)
    }

    #[test]
    fn the_real_osmo_360_ii_clip_has_its_calibration_master_lens_first() {
        let Some(p) = real_sample_ii() else { return };
        let c = read_calibration(&p).expect("calibration");
        let (master, slave) = (&c.lenses[0], &c.lenses[1]);
        let near = |a: f64, b: f64, tol: f64| assert!((a - b).abs() <= tol, "{a} {b}");
        // Track 0 holds the master lens (slot 2 of the first pair, native refine).
        near(master.fx, 1050.21, 0.01);
        near(master.fy, 1050.05, 0.01);
        near(master.cx, 1922.37, 0.01);
        near(master.cy, 1919.53, 0.01);
        for (got, want) in master.k.iter().zip([0.0603333, -0.00535294, 0.00550366, -0.0051927, 0.000793635]) {
            near(*got, want, 1e-6);
        }
        near(master.yaw, 0.155815, 1e-4);
        near(master.pitch, 90.8544, 1e-3);
        near(master.roll, -0.314221, 1e-4);
        near(slave.fx, 1053.16, 0.01);
        near(slave.fy, 1052.9, 0.01);
        near(slave.cx, 1917.94, 0.01);
        near(slave.cy, 1915.26, 0.01);
        for (got, want) in slave.k.iter().zip([0.0607044, -0.00599649, 0.00463063, -0.0047307, 0.000739646]) {
            near(*got, want, 1e-6);
        }
        near(slave.yaw, -179.895, 1e-3);
        near(slave.pitch, 90.8466, 1e-3);
        near(slave.roll, 0.0551802, 1e-4);
        assert_eq!((master.width, master.height), (3840.0, 3840.0));
    }

    #[test]
    fn the_real_osmo_360_ii_clip_has_raw_motion_data() {
        let Some(p) = real_sample_ii() else { return };
        let m = read_motion(&p).expect("motion");
        assert_eq!(m.rate_hz, 1000.0);
        println!("Osmo 360 II: {} readings, last at {:.3} s", m.samples.len(), m.samples.last().unwrap().t_us as f64 * 1e-6);
        assert!((10_300..=10_450).contains(&m.samples.len()), "{}", m.samples.len());
        assert!(m.samples.windows(2).all(|w| w[1].t_us > w[0].t_us), "t_us is not increasing");
        assert!(m.samples.iter().all(|s| s.gyro.iter().all(|g| g.is_finite())));
        // Gravity shows in the mean over the ride, not in single readings: engine vibration swings
        // the magnitude of one reading from 0.4 to 4.6 g (median 1.9 g).
        let mean: Vec<f64> = (0..3).map(|k| m.samples.iter().map(|s| s.acc.expect("raw accelerometer")[k]).sum::<f64>() / m.samples.len() as f64).collect();
        let magnitude = mean.iter().map(|x| x * x).sum::<f64>().sqrt();
        println!("Osmo 360 II: mean acc {mean:.3?}, {magnitude:.3} g");
        assert!((0.9..1.1).contains(&magnitude), "{magnitude}");
        assert!((-1.1..-0.9).contains(&mean[2]) && mean[0].abs() < 0.3 && mean[1].abs() < 0.3, "{mean:?}");
        assert_eq!(m.samples[0].frame, 0);
        assert!(m.samples.last().unwrap().frame >= 250);
        let seconds = m.samples.last().unwrap().t_us as f64 * 1e-6;
        assert!((9.5..11.0).contains(&seconds), "{seconds}");
    }
}
