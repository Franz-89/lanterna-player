//! How a camera's motion sensor maps into the 360 view: axis tables, horizon tracks and levelling.

use super::*;

/// How the axes of a camera's motion sensor lie in the frame of the 360 view (x right, y up, z out
/// of lens 1): row `i` gives view axis `i` in sensor components. Matched on the model name (letters
/// and digits only, lower case, whole name) and, when given, the calibration space size.
pub(super) struct ImuAxes {
    model: &'static str,
    eq_size: Option<(u32, u32)>,
    pub(super) axes: [[f64; 3]; 3],
    /// The gyroscope is proven to share the accelerometer's axes and to have the unit the format
    /// gives it (16-bit: the full scale of the metadata's `gyro_range` degrees per second; doubles:
    /// radians per second): the camera gets the continuous level ([`level_track`]). See `GYRO_FIT`
    /// below for how.
    pub(super) gyro: bool,
}

/// The 16-bit sensors of the X4, X5 and ONE RS 1-inch: up is -x, lens 1 looks along +y.
const IMU_XYZ_RAW: [[f64; 3]; 3] = [[0.0, 0.0, 1.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
/// The X3: up is -x as on the X5, but its `_00_` file holds the lens on the other side, which looks
/// along -y.
const IMU_X3: [[f64; 3]; 3] = [[0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, -1.0, 0.0]];
/// The ONE X2: up is +x, lens 1 looks along -y.
const IMU_ONE_X2: [[f64; 3]; 3] = [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0]];

/// Found by rendering tilted real footage (X5 on a motorbike, X3 and X4 laid on their side on a
/// motorbike and tipped sideways, ONE RS 1-inch picked up off its tripod, ONE X2 on a selfie stick)
/// with every signed permutation of the axes and keeping the one with a level horizon at two
/// moments tilted about different axes. Cameras without such footage get no level, because a wrong
/// sign would double the tilt; the ONE RS 360 lens module is left out for that reason (its frames
/// may be turned otherwise than the 1-inch's).
///
/// GYRO_FIT, the gyroscope column (`gyro`): proven on real footage by how well the gyroscope
/// carries the direction of gravity that the accelerometer measures ([`crate::video360::horizon`]'s
/// `gyro_fit_residual`). A forward complementary filter (the levelling's own, time constant 2 s)
/// is run with each of the 48 signed permutations of the gyroscope's axes, and with its own axes at
/// several full scales; the score is the RMS angle between the filter's up and the smoothed
/// accelerometer's direction, weighted as the filter weighs the accelerometer (by how close it
/// reads to 1 g). A wrong axis, sign or scale turns the estimate the wrong way between the
/// accelerometer's pulls and scores worse. (The per-sample derivative fit of `da/dt = -w x a` could
/// not tell the mappings apart: engine vibration swamps it.)
///
/// On the X3 (motorbike clip turned onto its side by hand), the X4 (same ride) and the ONE RS
/// 1-inch (picked up off its tripod) the gyroscope's own axes, those of the accelerometer, win by
/// a clear margin (X3 5.40 degrees against 9.44 for the runner-up, X4 5.22 against 9.74, ONE RS
/// 1.39 against 2.10: at least 1.5 times) and the best full scale is 2000 degrees per second, the
/// metadata's `gyro_range`. The X5 sample (a motorbike leaning through bends, whose accelerometer
/// follows the lean) cannot tell: no gyroscope at all scores better than any mapping, so the X5
/// keeps the fixed level.
///
/// The ONE X2 stores doubles (no range in its metadata). On five handheld recordings of one ONE X2
/// (22 to 103 s) its own axes win all 48 permutations, by 1.58 to 2.25 times on four recordings and
/// 1.24 times on one, and the best full scale is exactly 1.0: the doubles are radians per second
/// (0.75 and 1.5 both score worse). With them the residual is 1.7 to 3.6 times lower than with no
/// gyroscope (6.87 against 23.66 degrees, 2.60 against 5.14, 3.27 against 5.47, 4.27 against 15.33,
/// 1.65 against 5.26). A sixth, mildly rotating recording (145 s) cannot tell, like the X5's: its
/// accelerometer follows the lean (0.77 against 0.82 with no gyroscope). The long quiet recordings
/// near a tripod cannot tell anything either.
const IMU_AXES: [ImuAxes; 5] = [
    ImuAxes {
        model: "insta360onex2",
        eq_size: None,
        axes: IMU_ONE_X2,
        gyro: true,
    },
    ImuAxes {
        model: "insta360x3",
        eq_size: None,
        axes: IMU_X3,
        gyro: true,
    },
    ImuAxes {
        model: "insta360x4",
        eq_size: None,
        axes: IMU_XYZ_RAW,
        gyro: true,
    },
    ImuAxes {
        model: "insta360x5",
        eq_size: None,
        axes: IMU_XYZ_RAW,
        gyro: false,
    },
    ImuAxes {
        model: "insta360oners",
        eq_size: Some((6528, 3264)),
        axes: IMU_XYZ_RAW,
        gyro: true,
    },
];

pub(super) fn imu_entry(model: Option<&str>, eq_size: (u32, u32)) -> Option<&'static ImuAxes> {
    let wanted: String = model?
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    IMU_AXES
        .iter()
        .find(|a| a.model == wanted && a.eq_size.is_none_or(|s| s == eq_size))
}

pub(super) fn imu_axes(model: Option<&str>, eq_size: (u32, u32)) -> Option<&'static [[f64; 3]; 3]> {
    imu_entry(model, eq_size).map(|a| &a.axes)
}

/// `v` (sensor axes) in the frame of the 360 view.
pub(super) fn to_view(m: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    m.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

pub(super) fn determinant(m: &[[f64; 3]; 3]) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

/// The conversion of a camera's motion samples into the frame of the 360 view, ready for
/// [`horizon::fuse`]: accelerometer and gyroscope turned by the camera's axis table, the gyroscope
/// scaled to radians per second: from its counts at the metadata's full scale for 16-bit records,
/// not at all for double records (already radians per second, see `GYRO_FIT`). `None` unless the
/// camera's gyroscope is proven (`gyro` in [`IMU_AXES`]) and the record is either 16-bit with a
/// known gyroscope range or doubles.
///
/// The view frame (x right, y up, z forward) is left-handed while the sensors are right-handed, so
/// every table is a reflection; a rotation rate is an axial vector and takes the reflection's
/// determinant as an extra sign, which keeps `da/dt = -w x a` true in view components.
pub fn motion_in_view(
    model: Option<&str>,
    eq_size: (u32, u32),
    format: insta360::MotionFormat,
) -> Option<impl FnMut(insta360::RawMotion) -> horizon::ImuSample> {
    let entry = imu_entry(model, eq_size).filter(|e| e.gyro)?;
    let k = if format.sixteen_bit {
        gyro_scale(&entry.axes, format.gyro_range?)
    } else {
        determinant(&entry.axes).signum()
    };
    Some(move |raw| sample_in_view(&entry.axes, k, &IDENTITY, &raw))
}

/// Radians per second of one gyroscope count at full scale `range` (degrees per second), with the
/// sign of the axis table's reflection.
pub(super) fn gyro_scale(axes: &[[f64; 3]; 3], range: f64) -> f64 {
    (range / 32768.0).to_radians() * determinant(axes).signum()
}

/// One sample in the view frame, the gyroscope's sensor axes first rearranged by `gyro_axes` (the
/// identity in use; the other signed permutations for the fit that proves it).
pub(super) fn sample_in_view(
    axes: &[[f64; 3]; 3],
    k: f64,
    gyro_axes: &Rotation,
    s: &insta360::RawMotion,
) -> horizon::ImuSample {
    horizon::ImuSample {
        t: s.t,
        acc: to_view(axes, s.acc),
        gyro: to_view(axes, to_view(gyro_axes, s.gyro)).map(|x| x * k),
    }
}

/// The continuous level of the Insta360 recording at `path` ([`horizon::UpTrack`], up in the view
/// frame by seconds of video), read from the file that holds its trailer (the `_00_` file of a
/// pair; for an LRV preview its full-quality original when it is there, else the preview's own
/// trailer, which carries the same samples). `None` for any other file, a camera whose gyroscope
/// is not proven, missing or unusable motion data, and once `cancelled` says yes (asked between
/// the reads of the motion record and before the fusion). Reads the whole motion record, turning
/// each sample into the view frame as it is read: run it off the event and UI threads.
pub fn level_track(path: &Path, cancelled: &dyn Fn() -> bool) -> Option<horizon::UpTrack> {
    let source = insta360::lrv_original_of(path)
        .filter(|o| o.is_file())
        .unwrap_or_else(|| path.to_path_buf());
    let info = insta360::inspect(&source)?;
    let trailer_file = match &info.layout {
        insta360::Layout::PairOfFiles { primary, .. } => primary.clone(),
        _ => source.clone(),
    };
    let trailer = info.trailer?;
    let c = trailer.calibration?;
    let eq_size = (c.eq_width, c.eq_height);
    let model = trailer.model;
    imu_entry(model.as_deref(), eq_size).filter(|e| e.gyro)?;
    let samples = insta360::read_motion(&trailer_file, cancelled, |format| {
        motion_in_view(model.as_deref(), eq_size, format)
    })?;
    if cancelled() {
        return None;
    }
    horizon::fuse(&samples)
}

/// The smallest turn that takes the world's up `(0, 1, 0)` to `up` (the camera's up direction in
/// the frame of the 360 view): the rotation that levels the picture without turning it about the
/// vertical. A camera upside down is turned about the forward axis. `None` for a zero or
/// non-finite vector.
pub fn level_rotation(up: [f64; 3]) -> Option<Rotation> {
    let n = (up[0] * up[0] + up[1] * up[1] + up[2] * up[2]).sqrt();
    if !(n.is_finite() && n > 1e-9) {
        return None;
    }
    let u = up.map(|x| x / n);
    // Axis y x u = (u.z, 0, -u.x), |axis| = sin(angle), cos(angle) = u.y.
    let (c, k) = (u[1], [u[2], 0.0, -u[0]]);
    let s = (k[0] * k[0] + k[2] * k[2]).sqrt();
    if s < 1e-9 {
        return Some(if c > 0.0 {
            IDENTITY
        } else {
            [[-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]]
        });
    }
    let k = k.map(|x| x / s);
    // Rodrigues: R = c I + s [k]x + (1 - c) k k^T.
    let cross = [[0.0, -k[2], k[1]], [k[2], 0.0, -k[0]], [-k[1], k[0], 0.0]];
    let mut r = IDENTITY;
    for (i, row) in r.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = if i == j { c } else { 0.0 } + s * cross[i][j] + (1.0 - c) * k[i] * k[j];
        }
    }
    Some(r)
}
