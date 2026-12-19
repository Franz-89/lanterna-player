//! Lens calibration.

use super::*;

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
    pub(super) fn rate_field(self) -> u32 {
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
    pub(super) fn of_clip(clip: &[u8]) -> Option<Schema> {
        let header = message(clip, 1)?;
        let text = |n| match first(header, n) {
            Some(Value::Bytes(b)) => String::from_utf8_lossy(b).to_ascii_lowercase(),
            _ => String::new(),
        };
        let product: String = text(10)
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect();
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
        let edge = self
            .cx
            .min(self.width - self.cx)
            .min(self.cy)
            .min(self.height - self.cy);
        let target = edge / self.fx;
        if !(target.is_finite() && target > 0.0) {
            return None;
        }
        let mut previous = 0.0f64;
        for step in 1..=18_000u32 {
            let degrees = f64::from(step) * 0.01;
            let t = degrees.to_radians();
            let t2 = t * t;
            let td = t
                * (1.0
                    + t2 * (self.k[0]
                        + t2 * (self.k[1] + t2 * (self.k[2] + t2 * (self.k[3] + t2 * self.k[4])))));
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
    let e = multiply(
        &multiply(
            &rotation_z(-roll.to_radians()),
            &rotation_y(-yaw.to_radians()),
        ),
        &rotation_x((pitch - 90.0).to_radians()),
    );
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
pub(super) fn parse_lens(buf: &[u8]) -> LensModel {
    let mut l = LensModel {
        fx: 0.0,
        fy: 0.0,
        cx: 0.0,
        cy: 0.0,
        k: [0.0; 5],
        width: 0.0,
        height: 0.0,
        yaw: 0.0,
        pitch: 0.0,
        roll: 0.0,
    };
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
                Value::Bytes(b) => tangential.extend(
                    b.as_chunks::<4>()
                        .0
                        .iter()
                        .map(|c| f64::from(f32::from_le_bytes(*c))),
                ),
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
    wanted.and_then(pair).or_else(|| {
        [0usize, 1, 5, 6, 7, 8, 9, 10, 11]
            .into_iter()
            .find_map(pair)
    })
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
    let lenses = if schema.master_track() == 1 {
        [slave, master]
    } else {
        [master, slave]
    };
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
