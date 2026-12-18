//! 360 degree video: projection types and detection of spherical metadata in the container.
//!
//! mpv (0.42, checked) exposes only the stereo layout (`video-params/stereo-in`) and nothing about
//! the projection or the pose, so the container is parsed here, reading only what is needed:
//!
//! - MP4/MOV: Spherical Video V2 (`st3d`, `sv3d` > `svhd`/`proj` > `prhd` + `equi`/`cbmp`/`mshp`) in
//!   the video sample entry, and Google's V1 (`uuid` box with a `GSpherical` XMP packet in the `trak`).
//!   Boxes are walked by header with seeks, so a `moov` at the end of a large file costs a handful
//!   of small reads, not a scan.
//! - Matroska/WebM: `Video` > `StereoMode` and `Projection` (type, private data, pose), found through
//!   the first `Tracks` element (or the `SeekHead` when the clusters come first).
//! - Insta360 `.insv` / `.lrv`: always a dual fisheye ([`ProjectionKind::DualFisheye`]), the lens
//!   geometry built from the calibration in the trailer ([`crate::insta360`], [`DualFisheye`]).
//!
//! Every read is bounded and every length is checked: truncated or garbage files give `None`, never
//! a panic. [`detect`] is the entry point; files with other extensions are skipped without opening.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::{dji, horizon, insta360};

/// How the picture maps onto the world.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectionKind {
    /// An ordinary rectangular video.
    Flat,
    /// Equirectangular (360 x 180, or a part of the sphere such as VR180, see the coverage fields).
    Equirectangular,
    /// Cube map. Detected and reported, not rendered yet.
    Cubemap,
    /// Mesh projection. Detected and reported, not rendered.
    Mesh,
    /// Two fisheye circles side by side (Insta360 cameras): lens 1 in the left half of the frame,
    /// lens 2 in the right half, geometry in [`Projection::lenses`].
    DualFisheye,
}

/// Where the two eyes of a stereoscopic video are in the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StereoLayout {
    Mono,
    /// One eye above the other. Only the top one is shown.
    TopBottom,
    /// Eyes side by side. Only the left one is shown.
    LeftRight,
}

/// Why the player treats a video as it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectionSource {
    /// Nothing special found: a flat video.
    None,
    /// Read from the file's metadata.
    Metadata,
    /// Chosen by the user with `Player::set_projection`.
    Override,
}

/// Projection of the current video. Angles are degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Projection {
    pub kind: ProjectionKind,
    pub stereo: StereoLayout,
    /// Initial view direction from the metadata: to the right (+).
    pub yaw: f64,
    /// Initial view direction: up (+).
    pub pitch: f64,
    /// Initial horizon tilt.
    pub roll: f64,
    /// Horizontal extent of the picture on the sphere (360 for a full equirectangular picture).
    pub coverage_h: f64,
    /// Vertical extent of the picture on the sphere (180 for a full equirectangular picture).
    pub coverage_v: f64,
    pub source: ProjectionSource,
    /// Lens geometry of a [`ProjectionKind::DualFisheye`] picture, `None` for every other kind.
    pub lenses: Option<DualFisheye>,
}

/// One fisheye lens of a dual-fisheye frame. Positions are normalised over the whole side-by-side
/// frame (`u` 0..1 across its width, `v` 0..1 down its height); angles are degrees.
///
/// The lens model is a polynomial in the angle `theta` of a ray from the lens axis: it lands at
/// `radius * theta_d / half_fov` from the centre (in the direction of the ray around the axis) with
/// `theta_d = theta * (1 + k1 theta^2 + ... + k5 theta^10)`, theta in radians. With `k` all zero this
/// is the equidistant model: `radius` is the image radius at `half_fov`. With a polynomial it is only
/// a scale (a focal length in disguise: `radius * H / half_fov` pixels per radian), not the radius of
/// the image circle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FisheyeLens {
    /// Centre of the circle.
    pub u: f64,
    pub v: f64,
    /// Image radius at `half_fov` from the axis, as a fraction of the frame HEIGHT.
    pub radius: f64,
    /// Where the lens looks, with the conventions of the 360 view: yaw to the right (+), pitch up (+).
    pub yaw: f64,
    pub pitch: f64,
    /// Rotation of the picture about the lens axis (same sense as the view's roll).
    pub roll: f64,
    /// Angle from the axis to the edge of the image circle (half the field of view).
    pub half_fov: f64,
    /// Distortion polynomial `k1 ..= k5` (see above); all zero is equidistant.
    pub k: [f64; 5],
}

/// Geometry of a dual-fisheye frame: lens 1 (left half) looks forward, lens 2 (right half) backward.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DualFisheye {
    pub lenses: [FisheyeLens; 2],
    /// How the camera was held, from its accelerometer: the turn from the levelled world to the
    /// camera (`camera = level * world`, row-major, the frame of the 360 view: x right, y up, z out
    /// of lens 1). `None` when the file has no usable motion data or the camera's sensor axes are
    /// not known. See [`level_rotation`].
    pub level: Option<Rotation>,
}

/// A 3 x 3 rotation matrix, row-major.
pub type Rotation = [[f64; 3]; 3];

/// The identity rotation.
pub const IDENTITY: Rotation = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// How the axes of a camera's motion sensor lie in the frame of the 360 view (x right, y up, z out
/// of lens 1): row `i` gives view axis `i` in sensor components. Matched on the model name (letters
/// and digits only, lower case, whole name) and, when given, the calibration space size.
struct ImuAxes {
    model: &'static str,
    eq_size: Option<(u32, u32)>,
    axes: [[f64; 3]; 3],
    /// The gyroscope is proven to share the accelerometer's axes and to have the unit the format
    /// gives it (16-bit: the full scale of the metadata's `gyro_range` degrees per second; doubles:
    /// radians per second): the camera gets the continuous level ([`level_track`]). See `GYRO_FIT`
    /// below for how.
    gyro: bool,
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
/// carries the direction of gravity that the accelerometer measures ([`crate::horizon`]'s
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
    ImuAxes { model: "insta360onex2", eq_size: None, axes: IMU_ONE_X2, gyro: true },
    ImuAxes { model: "insta360x3", eq_size: None, axes: IMU_X3, gyro: true },
    ImuAxes { model: "insta360x4", eq_size: None, axes: IMU_XYZ_RAW, gyro: true },
    ImuAxes { model: "insta360x5", eq_size: None, axes: IMU_XYZ_RAW, gyro: false },
    ImuAxes { model: "insta360oners", eq_size: Some((6528, 3264)), axes: IMU_XYZ_RAW, gyro: true },
];

fn imu_entry(model: Option<&str>, eq_size: (u32, u32)) -> Option<&'static ImuAxes> {
    let wanted: String = model?.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
    IMU_AXES.iter().find(|a| a.model == wanted && a.eq_size.is_none_or(|s| s == eq_size))
}

fn imu_axes(model: Option<&str>, eq_size: (u32, u32)) -> Option<&'static [[f64; 3]; 3]> {
    imu_entry(model, eq_size).map(|a| &a.axes)
}

/// `v` (sensor axes) in the frame of the 360 view.
fn to_view(m: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    m.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

fn determinant(m: &[[f64; 3]; 3]) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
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
pub fn motion_in_view(model: Option<&str>, eq_size: (u32, u32), format: insta360::MotionFormat) -> Option<impl FnMut(insta360::RawMotion) -> horizon::ImuSample> {
    let entry = imu_entry(model, eq_size).filter(|e| e.gyro)?;
    let k = if format.sixteen_bit { gyro_scale(&entry.axes, format.gyro_range?) } else { determinant(&entry.axes).signum() };
    Some(move |raw| sample_in_view(&entry.axes, k, &IDENTITY, &raw))
}

/// Radians per second of one gyroscope count at full scale `range` (degrees per second), with the
/// sign of the axis table's reflection.
fn gyro_scale(axes: &[[f64; 3]; 3], range: f64) -> f64 {
    (range / 32768.0).to_radians() * determinant(axes).signum()
}

/// One sample in the view frame, the gyroscope's sensor axes first rearranged by `gyro_axes` (the
/// identity in use; the other signed permutations for the fit that proves it).
fn sample_in_view(axes: &[[f64; 3]; 3], k: f64, gyro_axes: &Rotation, s: &insta360::RawMotion) -> horizon::ImuSample {
    horizon::ImuSample { t: s.t, acc: to_view(axes, s.acc), gyro: to_view(axes, to_view(gyro_axes, s.gyro)).map(|x| x * k) }
}

/// The continuous level of the Insta360 recording at `path` ([`horizon::UpTrack`], up in the view
/// frame by seconds of video), read from the file that holds its trailer (the `_00_` file of a
/// pair; for an LRV preview its full-quality original when it is there, else the preview's own
/// trailer, which carries the same samples). `None` for any other file, a camera whose gyroscope
/// is not proven, missing or unusable motion data, and once `cancelled` says yes (asked between
/// the reads of the motion record and before the fusion). Reads the whole motion record, turning
/// each sample into the view frame as it is read: run it off the event and UI threads.
pub fn level_track(path: &Path, cancelled: &dyn Fn() -> bool) -> Option<horizon::UpTrack> {
    let source = insta360::lrv_original_of(path).filter(|o| o.is_file()).unwrap_or_else(|| path.to_path_buf());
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
    let samples = insta360::read_motion(&trailer_file, cancelled, |format| motion_in_view(model.as_deref(), eq_size, format))?;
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
        return Some(if c > 0.0 { IDENTITY } else { [[-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]] });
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

/// A camera whose calibration space has a known peculiarity: matched on the model name and the
/// calibration space size together (the model name is compared with letters and digits only, in
/// lower case).
struct CameraQuirk {
    model: &'static str,
    eq_size: (u32, u32),
    /// Half field of view tied to the calibration radius (`None`: the usual one).
    half_fov: Option<f64>,
    /// Extra turn of the whole picture about the forward axis, degrees.
    roll: f64,
}

/// Found empirically by rendering real footage and looking for the value where far objects line up
/// across the seam (ONE X2 91 degrees, the others about 95), and on a tripod shot and its accelerometer
/// for the roll: the ONE RS 1-inch 360 stores its frames upside down when the camera stands upright,
/// which the calibration angles do not say.
const CAMERA_QUIRKS: [CameraQuirk; 2] = [
    CameraQuirk { model: "onex2", eq_size: (6080, 3040), half_fov: Some(91.0), roll: 0.0 },
    CameraQuirk { model: "oners", eq_size: (6528, 3264), half_fov: None, roll: 90.0 },
];

/// Half field of view of the lenses when nothing says otherwise.
const DEFAULT_HALF_FOV: f64 = 95.0;

/// The quirk of the camera `model` whose calibration space is `eq_size`. The size alone decides when
/// the trailer has no model name; a named camera needs to be the one the quirk is for.
fn camera_quirk(model: Option<&str>, eq_size: (u32, u32)) -> Option<&'static CameraQuirk> {
    let wanted: Option<String> = model
        .map(|m| m.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect::<String>())
        .filter(|m| !m.is_empty());
    CAMERA_QUIRKS
        .iter()
        .find(|q| q.eq_size == eq_size && wanted.as_deref().is_none_or(|m| m.contains(q.model)))
}

impl DualFisheye {
    /// A camera without calibration: both circles centred in their half and filling its height,
    /// `fov` degrees across, lens 2 looking backward, nothing rotated.
    pub fn nominal(fov: f64) -> DualFisheye {
        let half_fov = if fov.is_finite() { (fov * 0.5).clamp(60.0, 140.0) } else { 100.0 };
        let lens = |u: f64, yaw: f64| FisheyeLens { u, v: 0.5, radius: 0.5, yaw, pitch: 0.0, roll: 0.0, half_fov, k: [0.0; 5] };
        DualFisheye { lenses: [lens(0.25, 0.0), lens(0.75, 180.0)], level: None }
    }

    /// The same geometry levelled by the camera's up direction `imu_up`, given in the frame of its
    /// motion sensor (see [`insta360::read_up`]); unchanged (no level) when the axes of the sensor of
    /// `model` with calibration space `eq_size` are not known.
    pub fn with_level(self, model: Option<&str>, eq_size: (u32, u32), imu_up: [f64; 3]) -> DualFisheye {
        let level = imu_axes(model, eq_size).and_then(|m| level_rotation(m.map(|row| row[0] * imu_up[0] + row[1] * imu_up[1] + row[2] * imu_up[2])));
        DualFisheye { level, ..self }
    }

    /// Whether [`insta360::read_up`] can help: the camera's sensor axes are known.
    pub fn can_level(model: Option<&str>, eq_size: (u32, u32)) -> bool {
        imu_axes(model, eq_size).is_some()
    }

    /// The geometry described by an Insta360 calibration string (calibration lens 0 = lens 1, left).
    ///
    /// Meaning of the numbers, found on real ONE X2, ONE RS 1-inch, X3 and X5 footage (the format is not
    /// documented):
    /// - per lens `radius, cx, cy` in a sensor space where each lens image is `eq_height` square and lens
    ///   1 sits `eq_height` to the right (see [`insta360::LensCalibration`]); the encoded lens images
    ///   are these images scaled, not rotated or mirrored, so the values are just normalised here. The
    ///   frame size does not matter: everything is a fraction of the lens side.
    /// - the radius is the image of the ray at the lens half field of view (95 degrees, 91 for the X2) (equidistant
    ///   model; the distortion coefficients of the detailed lens model are not used).
    /// - the third angle `a3` turns the picture about the lens axis: the lens roll is `a3 - 90` for
    ///   both lenses (X3/X5 store `a3` near 90 with upright circles; the ONE X2 stores -178 / 0 and
    ///   its circles are turned by 90 degrees, which this rule undoes: horizon level with the camera
    ///   upright, checked against its accelerometer). The ONE RS 1-inch needs an extra turn
    ///   (`CAMERA_QUIRKS`, keyed on `model` and the calibration space size; the size alone when the
    ///   model is unknown).
    /// - the first two angles (at most about 2 degrees) are small tilt corrections whose axes could
    ///   not be pinned down; none of the plausible readings made the seams visibly better, so they
    ///   are not used.
    ///
    /// Out-of-range values (a damaged string) fall back to the nominal geometry for that lens.
    pub fn from_calibration(model: Option<&str>, cal: &insta360::Calibration) -> DualFisheye {
        let side = f64::from(cal.eq_height.max(1));
        let found = camera_quirk(model, (cal.eq_width, cal.eq_height));
        let half_fov = found.and_then(|q| q.half_fov).unwrap_or(DEFAULT_HALF_FOV);
        let quirk = found.map_or(0.0, |q| q.roll);
        let nominal = DualFisheye::nominal(2.0 * half_fov);
        let mut out = nominal;
        for (i, l) in cal.lenses.iter().enumerate() {
            let own = cal.in_own_image(i);
            let (cx, cy, radius) = (own.cx / side, own.cy / side, own.radius / side);
            let roll = l.angles[2] - 90.0 + if i == 0 { quirk } else { -quirk };
            let sane = (0.25..=0.75).contains(&cx)
                && (0.25..=0.75).contains(&cy)
                && (0.3..=0.7).contains(&radius)
                && roll.is_finite();
            if sane {
                out.lenses[i] = FisheyeLens {
                    u: (cx + i as f64) * 0.5,
                    v: cy,
                    radius,
                    roll: wrap_degrees(roll),
                    ..nominal.lenses[i]
                };
            }
        }
        out
    }
}

impl DualFisheye {
    /// The geometry of a DJI 360 calibration ([`dji::Calibration`]: lens 0 = video track 0 = the
    /// left half of the merged frame; the Osmo 360 II has its front lens there, the Osmo 360 its back one). Each lens image is `width` x `height` pixels of its own track, and
    /// the merged frame is the two side by side, so with `H` = `height`:
    /// - `u = (cx + i W) / 2W`, `v = cy / H` (lens `i` = 0 or 1), whatever size the track was coded at,
    ///   because the calibration size is the reference;
    /// - `radius = fx * radians(half_fov) / H`, which makes the shader's `radius * H / half_fov`
    ///   equal `fx` pixels per radian (a scale here, not the radius of the image circle);
    /// - `half_fov` is the usable field of the polynomial ([`dji::LensModel::usable_half_fov`]);
    /// - the angles come from [`dji::view_angles`], and `k` is the polynomial.
    ///
    /// A calibration with out-of-range values in either lens gives the nominal geometry for both:
    /// lenses of two different models do not make a sphere. No `level`: the camera's attitude is not
    /// used (see [`dji::read_motion`]).
    pub fn from_dji(cal: &dji::Calibration) -> DualFisheye {
        let nominal = DualFisheye::nominal(200.0);
        let mut out = nominal;
        for (i, l) in cal.lenses.iter().enumerate() {
            let Some(half_fov) = l.usable_half_fov() else { return nominal };
            let (cx, cy, radius) = (l.cx / l.width, l.cy / l.height, l.fx * half_fov.to_radians() / l.height);
            let (yaw, pitch, roll) = dji::view_angles(l.yaw, l.pitch, l.roll);
            let sane = (0.25..=0.75).contains(&cx)
                && (0.25..=0.75).contains(&cy)
                && (0.2..=1.0).contains(&radius)
                && (60.0..=140.0).contains(&half_fov)
                && l.k.iter().all(|k| k.is_finite() && k.abs() <= 10.0)
                && [yaw, pitch, roll].iter().all(|a| a.is_finite());
            if !sane {
                return nominal;
            }
            out.lenses[i] = FisheyeLens {
                u: (cx + i as f64) * 0.5,
                v: cy,
                radius,
                yaw: wrap_degrees(yaw),
                pitch,
                roll: wrap_degrees(roll),
                half_fov,
                k: l.k,
            };
        }
        out
    }
}

/// Wraps an angle into (-180, 180].
fn wrap_degrees(a: f64) -> f64 {
    let a = a.rem_euclid(360.0);
    if a > 180.0 { a - 360.0 } else { a }
}

impl Projection {
    /// An ordinary video.
    pub const fn flat() -> Projection {
        Projection {
            kind: ProjectionKind::Flat,
            stereo: StereoLayout::Mono,
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            coverage_h: 360.0,
            coverage_v: 180.0,
            source: ProjectionSource::None,
            lenses: None,
        }
    }

    /// A dual-fisheye picture with lens geometry `lenses`, read from the file's metadata, the initial
    /// view looking out of lens 1.
    pub fn dual_fisheye(lenses: DualFisheye) -> Projection {
        Projection {
            kind: ProjectionKind::DualFisheye,
            source: ProjectionSource::Metadata,
            lenses: Some(lenses),
            ..Projection::flat()
        }
    }

    /// True when the player renders this video as a sphere (equirectangular or dual fisheye).
    pub fn is_360(&self) -> bool {
        matches!(self.kind, ProjectionKind::Equirectangular | ProjectionKind::DualFisheye)
    }

    /// True for a spherical projection the player cannot render yet (cube map, mesh).
    pub fn is_unsupported(&self) -> bool {
        matches!(self.kind, ProjectionKind::Cubemap | ProjectionKind::Mesh)
    }

    /// True for a dual-fisheye picture that the camera's motion data can level
    /// ([`DualFisheye::level`]).
    pub fn can_level(&self) -> bool {
        self.kind == ProjectionKind::DualFisheye && self.lenses.is_some_and(|l| l.level.is_some())
    }
}

impl Default for Projection {
    fn default() -> Projection {
        Projection::flat()
    }
}

/// A manual choice for files whose metadata is missing or wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectionOverride {
    /// Play as an ordinary video even if the file says it is 360.
    Flat,
    /// A full equirectangular sphere (360 x 180).
    Equirectangular { stereo: StereoLayout },
    /// A half sphere (180 x 180, "VR180") in equirectangular form.
    Equirectangular180 { stereo: StereoLayout },
}

impl ProjectionOverride {
    /// The projection this choice stands for, with the initial view looking straight ahead.
    pub fn to_projection(self) -> Projection {
        let base = Projection { source: ProjectionSource::Override, ..Projection::flat() };
        match self {
            ProjectionOverride::Flat => Projection { source: ProjectionSource::Override, ..Projection::flat() },
            ProjectionOverride::Equirectangular { stereo } => {
                Projection { kind: ProjectionKind::Equirectangular, stereo, ..base }
            }
            ProjectionOverride::Equirectangular180 { stereo } => {
                Projection { kind: ProjectionKind::Equirectangular, stereo, coverage_h: 180.0, ..base }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Entry point

/// Largest XMP packet or `sv3d` box that is read, and the cap on `Tracks` content.
const MAX_SMALL_BOX: u64 = 64 * 1024;
const MAX_TRACKS: u64 = 1024 * 1024;
/// Header reads allowed per file: a damaged file cannot make detection loop.
pub(crate) const MAX_STEPS: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Container {
    Mp4,
    Matroska,
}

fn container_for_extension(path: &Path) -> Option<Container> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "mp4" | "m4v" | "mov" | "qt" | "3gp" | "3g2" => Some(Container::Mp4),
        "mkv" | "webm" | "mk3d" => Some(Container::Matroska),
        _ => None,
    }
}

/// Whether [`detect`] looks at files like `path` (by extension).
pub(crate) fn applies_to(path: &Path) -> bool {
    container_for_extension(path).is_some() || insta360::is_insta360_name(path)
}

/// Spherical metadata of the file at `path`, `None` for flat videos, unsupported containers and
/// anything unreadable. A few small reads for MP4/MOV/MKV/WebM; other extensions are skipped
/// without touching the disk.
pub fn detect(path: &Path) -> Option<Projection> {
    if insta360::is_insta360_name(path) {
        return detect_insta360(path);
    }
    container_for_extension(path)?;
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    detect_reader(&mut f, len)
}

/// [`detect`] on any seekable source of `len` bytes (the container is recognised by its magic).
pub fn detect_reader<R: Read + Seek>(r: &mut R, len: u64) -> Option<Projection> {
    let head = read_at(r, 0, 12, len)?;
    if head[..4] == [0x1A, 0x45, 0xDF, 0xA3] {
        detect_matroska(r, len)
    } else if matches!(&head[4..8], b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free" | b"skip" | b"pnot") {
        detect_mp4(r, len)
    } else {
        None
    }
}

/// Longest wait for the motion data. The player waits a few seconds for the whole detection and
/// drops the projection when it is late: the level is optional and must never cost the 360 view.
const LEVEL_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(1000);

/// [`insta360::read_up`] on a helper thread, `None` when it takes longer than `limit` (the thread
/// finishes on its own) or fails.
fn read_up_within(path: &Path, limit: std::time::Duration) -> Option<[f64; 3]> {
    let (tx, rx) = std::sync::mpsc::channel();
    let path = path.to_path_buf();
    std::thread::Builder::new()
        .name("lanterna-level".into())
        .spawn(move || {
            let _ = tx.send(insta360::read_up(&path));
        })
        .ok()?;
    rx.recv_timeout(limit).ok().flatten()
}

/// An Insta360 file (any layout) is a dual fisheye; its geometry comes from the calibration in the
/// trailer, else the nominal 200-degree lenses. `None` when the file is not an Insta360 file at all.
///
/// With a calibration, the camera's motion data (read from the file that holds the trailer) also
/// levels the picture when the camera's sensor axes are known.
fn detect_insta360(path: &Path) -> Option<Projection> {
    let info = insta360::inspect(path)?;
    let trailer_file = match &info.layout {
        insta360::Layout::PairOfFiles { primary, .. } => primary.as_path(),
        _ => path,
    };
    let lenses = match info.trailer {
        Some(insta360::TrailerInfo { model, calibration: Some(c), .. }) => {
            let lenses = DualFisheye::from_calibration(model.as_deref(), &c);
            let eq_size = (c.eq_width, c.eq_height);
            match DualFisheye::can_level(model.as_deref(), eq_size).then(|| read_up_within(trailer_file, LEVEL_TIMEOUT)).flatten() {
                Some(up) => lenses.with_level(model.as_deref(), eq_size, up),
                None => lenses,
            }
        }
        // A DJI 360 camera (`.osv`, no trailer) carries its calibration in the `djmd` data track.
        _ => dji::read_calibration(path).map_or_else(|| DualFisheye::nominal(200.0), |c| DualFisheye::from_dji(&c)),
    };
    Some(Projection::dual_fisheye(lenses))
}

/// Reads exactly `n` bytes at `pos`, `None` when they are not all inside the file.
pub(crate) fn read_at<R: Read + Seek>(r: &mut R, pos: u64, n: u64, len: u64) -> Option<Vec<u8>> {
    if pos.checked_add(n)? > len {
        return None;
    }
    r.seek(SeekFrom::Start(pos)).ok()?;
    let mut buf = vec![0u8; usize::try_from(n).ok()?];
    r.read_exact(&mut buf).ok()?;
    Some(buf)
}

pub(crate) fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn be_i32(b: &[u8], at: usize) -> Option<i32> {
    be32(b, at).map(|v| v as i32)
}

/// Builds the result for a spherical video; flat results become `None`.
fn finish(kind: ProjectionKind, stereo: StereoLayout, pose: (f64, f64, f64), coverage: (f64, f64)) -> Option<Projection> {
    if kind == ProjectionKind::Flat {
        return None;
    }
    let sane = |v: f64, lim: f64| if v.is_finite() { v.clamp(-lim, lim) } else { 0.0 };
    let cov = |v: f64, full: f64| if v.is_finite() && v >= 1.0 && v <= full { v } else { full };
    Some(Projection {
        kind,
        stereo,
        yaw: sane(pose.0, 360.0),
        pitch: sane(pose.1, 90.0),
        roll: sane(pose.2, 180.0),
        coverage_h: cov(coverage.0, 360.0),
        coverage_v: cov(coverage.1, 180.0),
        source: ProjectionSource::Metadata,
        lenses: None,
    })
}

// ---------------------------------------------------------------------------------------------
// MP4 / MOV

#[derive(Debug, Clone, Copy)]
pub(crate) struct BoxHdr {
    pub(crate) pos: u64,
    /// Whole box, header included.
    pub(crate) size: u64,
    pub(crate) kind: [u8; 4],
    pub(crate) hdr: u64,
}

impl BoxHdr {
    pub(crate) fn end(&self) -> u64 {
        self.pos + self.size
    }
    pub(crate) fn content(&self) -> u64 {
        self.pos + self.hdr
    }
}

/// Reads the header of the box at `pos` inside a parent ending at `end`.
pub(crate) fn box_header<R: Read + Seek>(r: &mut R, pos: u64, end: u64, len: u64) -> Option<BoxHdr> {
    if pos.checked_add(8)? > end {
        return None;
    }
    let b = read_at(r, pos, 8, len)?;
    let size32 = u64::from(be32(&b, 0)?);
    let kind: [u8; 4] = b[4..8].try_into().ok()?;
    let (size, hdr) = match size32 {
        0 => (end - pos, 8),
        1 => {
            let e = read_at(r, pos + 8, 8, len)?;
            (u64::from_be_bytes(e.try_into().ok()?), 16)
        }
        n => (n, 8),
    };
    // `end()` is `pos + size`: a size that overflows it would panic in debug builds.
    if size < hdr || pos.checked_add(size).is_none() {
        return None;
    }
    Some(BoxHdr { pos, size, kind, hdr })
}

/// Direct children of `parent` (a box whose content is a plain list of boxes), at most `max` of them.
pub(crate) fn children<R: Read + Seek>(r: &mut R, content: u64, end: u64, len: u64, steps: &mut usize, max: usize) -> Vec<BoxHdr> {
    let mut out = Vec::new();
    let mut pos = content;
    while out.len() < max && *steps < MAX_STEPS {
        *steps += 1;
        let Some(h) = box_header(r, pos, end, len) else { break };
        if h.end() > end {
            break;
        }
        pos = h.end();
        out.push(h);
    }
    out
}

fn detect_mp4<R: Read + Seek>(r: &mut R, len: u64) -> Option<Projection> {
    let mut steps = 0usize;
    // Top level: boxes are skipped by size (an `mdat` is never read); the last one may overrun the
    // file, which is fine for skipping.
    let mut pos = 0u64;
    while steps < MAX_STEPS {
        steps += 1;
        let h = box_header(r, pos, len, len)?;
        if &h.kind == b"moov" {
            if h.end() > len {
                return None; // truncated before the end of moov
            }
            return parse_moov(r, &h, len, &mut steps);
        }
        pos = h.end();
    }
    None
}

fn parse_moov<R: Read + Seek>(r: &mut R, moov: &BoxHdr, len: u64, steps: &mut usize) -> Option<Projection> {
    let kids = children(r, moov.content(), moov.end(), len, steps, 64);
    let mut xmp = None;
    for k in &kids {
        match &k.kind {
            b"trak" => {
                if let Some(p) = parse_trak(r, k, len, steps) {
                    return Some(p);
                }
            }
            b"uuid" if xmp.is_none() => xmp = read_xmp(r, k, len),
            _ => {}
        }
    }
    xmp
}

fn read_xmp<R: Read + Seek>(r: &mut R, h: &BoxHdr, len: u64) -> Option<Projection> {
    let payload = h.size.checked_sub(h.hdr)?;
    if !(16..=MAX_SMALL_BOX).contains(&payload) {
        return None;
    }
    let data = read_at(r, h.content(), payload, len)?;
    parse_xmp_uuid(&data)
}

fn parse_trak<R: Read + Seek>(r: &mut R, trak: &BoxHdr, len: u64, steps: &mut usize) -> Option<Projection> {
    let kids = children(r, trak.content(), trak.end(), len, steps, 32);
    let mut v1 = None;
    let mut v2 = None;
    for k in &kids {
        match &k.kind {
            b"uuid" if v1.is_none() => v1 = read_xmp(r, k, len),
            b"mdia" if v2.is_none() => v2 = parse_mdia(r, k, len, steps),
            _ => {}
        }
    }
    v2.or(v1)
}

fn parse_mdia<R: Read + Seek>(r: &mut R, mdia: &BoxHdr, len: u64, steps: &mut usize) -> Option<Projection> {
    let kids = children(r, mdia.content(), mdia.end(), len, steps, 16);
    let hdlr = kids.iter().find(|k| &k.kind == b"hdlr")?;
    // full box (4) + pre_defined (4) + handler_type (4)
    let h = read_at(r, hdlr.content(), 12, len)?;
    if &h[8..12] != b"vide" {
        return None;
    }
    let minf = kids.iter().find(|k| &k.kind == b"minf")?;
    let kids = children(r, minf.content(), minf.end(), len, steps, 16);
    let stbl = kids.iter().find(|k| &k.kind == b"stbl")?;
    let kids = children(r, stbl.content(), stbl.end(), len, steps, 32);
    let stsd = kids.iter().find(|k| &k.kind == b"stsd")?;
    // full box (4) + entry count (4), then the first sample entry.
    let entry = box_header(r, stsd.content() + 8, stsd.end(), len)?;
    if entry.end() > stsd.end() {
        return None;
    }
    // A visual sample entry has 78 bytes of fields after its header; the extension boxes follow.
    let first = entry.content() + 78;
    if first > entry.end() {
        return None;
    }
    let kids = children(r, first, entry.end(), len, steps, 32);
    let mut stereo = None;
    let mut sphere = None;
    for k in &kids {
        let payload = k.size - k.hdr;
        match &k.kind {
            b"st3d" if (5..=64).contains(&payload) => {
                stereo = read_at(r, k.content(), payload, len).and_then(|b| parse_st3d(&b));
            }
            b"sv3d" if payload <= MAX_SMALL_BOX => {
                sphere = read_at(r, k.content(), payload, len).and_then(|b| parse_sv3d(&b));
            }
            _ => {}
        }
    }
    let mut p = sphere?;
    if let Some(s) = stereo {
        p.stereo = s;
    }
    Some(p)
}

/// Iterates the boxes of an in-memory box list as `(type, payload)`.
fn mem_boxes(buf: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos + 8 <= buf.len() && out.len() < 64 {
        let Some(size) = be32(buf, pos) else { break };
        let kind: [u8; 4] = match buf[pos + 4..pos + 8].try_into() {
            Ok(k) => k,
            Err(_) => break,
        };
        let (size, hdr) = match size {
            0 => (buf.len() - pos, 8),
            1 => match buf.get(pos + 8..pos + 16).and_then(|b| <[u8; 8]>::try_from(b).ok()) {
                Some(b) => (usize::try_from(u64::from_be_bytes(b)).unwrap_or(usize::MAX), 16),
                None => break,
            },
            n => (n as usize, 8),
        };
        if size < hdr || pos.checked_add(size).is_none_or(|e| e > buf.len()) {
            break;
        }
        out.push((kind, &buf[pos + hdr..pos + size]));
        pos += size;
    }
    out
}

/// Payload of an `st3d` box (after its header).
pub(crate) fn parse_st3d(payload: &[u8]) -> Option<StereoLayout> {
    Some(match *payload.get(4)? {
        1 => StereoLayout::TopBottom,
        2 => StereoLayout::LeftRight,
        _ => StereoLayout::Mono,
    })
}

/// Payload of an `sv3d` box (after its header): `svhd`, then `proj` with `prhd` and the projection box.
pub(crate) fn parse_sv3d(payload: &[u8]) -> Option<Projection> {
    let proj = mem_boxes(payload).into_iter().find(|(k, _)| k == b"proj")?.1;
    let mut pose = (0.0, 0.0, 0.0);
    let mut kind = None;
    let mut coverage = (360.0, 180.0);
    for (k, p) in mem_boxes(proj) {
        match &k {
            b"prhd" => {
                // version/flags (4) + yaw, pitch, roll as 16.16 fixed point
                let fx = |at| be_i32(p, at).map(|v| f64::from(v) / 65536.0);
                pose = (fx(4)?, fx(8)?, fx(12)?);
            }
            b"equi" => {
                kind = Some(ProjectionKind::Equirectangular);
                // version/flags (4) + top, bottom, left, right bounds as 0.32 fractions of the full
                // sphere that are cut away. All zero: the full sphere.
                if let (Some(t), Some(b), Some(l), Some(rt)) = (be32(p, 4), be32(p, 8), be32(p, 12), be32(p, 16)) {
                    let frac = |a: u32, b: u32| (f64::from(a) + f64::from(b)) / 4_294_967_296.0;
                    coverage = (360.0 * (1.0 - frac(l, rt)), 180.0 * (1.0 - frac(t, b)));
                }
            }
            b"cbmp" => kind = Some(ProjectionKind::Cubemap),
            b"mshp" => kind = Some(ProjectionKind::Mesh),
            _ => {}
        }
    }
    finish(kind?, StereoLayout::Mono, pose, coverage)
}

const V1_UUID: [u8; 16] = [0xff, 0xcc, 0x82, 0x63, 0xf8, 0x55, 0x4a, 0x93, 0x88, 0x14, 0x58, 0x7a, 0x02, 0x52, 0x1f, 0xdd];

/// Payload of a `uuid` box (after its header): the Google V1 XMP packet, if that is what it holds.
pub(crate) fn parse_xmp_uuid(payload: &[u8]) -> Option<Projection> {
    if payload.get(..16)? != V1_UUID {
        return None;
    }
    parse_xmp(&String::from_utf8_lossy(&payload[16..]))
}

/// Value of an XMP property written either as `<name>value</name>` or `name="value"`.
fn xmp_value<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    if let Some(i) = xml.find(&open) {
        let rest = &xml[i + open.len()..];
        return Some(rest[..rest.find('<')?].trim());
    }
    let attr = format!("{name}=\"");
    let i = xml.find(&attr)?;
    let rest = &xml[i + attr.len()..];
    Some(rest[..rest.find('"')?].trim())
}

/// Parses a Google Spherical Video V1 XMP packet.
pub(crate) fn parse_xmp(xml: &str) -> Option<Projection> {
    if !xmp_value(xml, "GSpherical:Spherical")?.eq_ignore_ascii_case("true") {
        return None;
    }
    let kind = match xmp_value(xml, "GSpherical:ProjectionType") {
        Some(t) if t.eq_ignore_ascii_case("equirectangular") => ProjectionKind::Equirectangular,
        Some(t) if t.eq_ignore_ascii_case("cubemap") => ProjectionKind::Cubemap,
        Some(_) => ProjectionKind::Mesh,
        None => ProjectionKind::Equirectangular, // V1 files are equirectangular
    };
    let stereo = match xmp_value(xml, "GSpherical:StereoMode").map(str::to_ascii_lowercase).as_deref() {
        Some("top-bottom") => StereoLayout::TopBottom,
        Some("left-right") => StereoLayout::LeftRight,
        _ => StereoLayout::Mono,
    };
    let num = |name: &str| xmp_value(xml, name).and_then(|v| v.parse::<f64>().ok());
    let pose = (
        num("GSpherical:InitialViewHeadingDegrees").unwrap_or(0.0),
        num("GSpherical:InitialViewPitchDegrees").unwrap_or(0.0),
        num("GSpherical:InitialViewRollDegrees").unwrap_or(0.0),
    );
    // A cropped panorama: the cropped area as a fraction of the full panorama.
    let ratio = |part: &str, full: &str| match (num(part), num(full)) {
        (Some(p), Some(f)) if f > 0.0 && p > 0.0 && p <= f => Some(p / f),
        _ => None,
    };
    let coverage = (
        360.0 * ratio("GSpherical:CroppedAreaImageWidthPixels", "GSpherical:FullPanoWidthPixels").unwrap_or(1.0),
        180.0 * ratio("GSpherical:CroppedAreaImageHeightPixels", "GSpherical:FullPanoHeightPixels").unwrap_or(1.0),
    );
    finish(kind, stereo, pose, coverage)
}

// ---------------------------------------------------------------------------------------------
// Matroska / WebM

const ID_SEGMENT: u32 = 0x1853_8067;
const ID_SEEKHEAD: u32 = 0x114D_9B74;
const ID_TRACKS: u32 = 0x1654_AE6B;
const ID_CLUSTER: u32 = 0x1F43_B675;
const ID_SEEK: u32 = 0x4DBB;
const ID_SEEK_ID: u32 = 0x53AB;
const ID_SEEK_POS: u32 = 0x53AC;
const ID_TRACK_ENTRY: u32 = 0xAE;
const ID_TRACK_TYPE: u32 = 0x83;
const ID_VIDEO: u32 = 0xE0;
const ID_STEREO_MODE: u32 = 0x53B8;
const ID_PROJECTION: u32 = 0x7670;
const ID_PROJ_TYPE: u32 = 0x7671;
const ID_PROJ_PRIVATE: u32 = 0x7672;
const ID_POSE_YAW: u32 = 0x7673;
const ID_POSE_PITCH: u32 = 0x7674;
const ID_POSE_ROLL: u32 = 0x7675;

/// An EBML element header: id (marker bits kept), data size (`None` = unknown) and header length.
#[derive(Debug, Clone, Copy)]
struct Ebml {
    id: u32,
    size: Option<u64>,
    hdr: u64,
}

/// Decodes an element header at the start of `b`.
fn ebml_header(b: &[u8]) -> Option<Ebml> {
    let first = *b.first()?;
    let idlen = first.leading_zeros() as usize + 1;
    if idlen > 4 {
        return None;
    }
    let id = b.get(..idlen)?.iter().fold(0u32, |a, v| (a << 8) | u32::from(*v));
    let s0 = *b.get(idlen)?;
    let slen = s0.leading_zeros() as usize + 1;
    if slen > 8 {
        return None;
    }
    let sb = b.get(idlen..idlen + slen)?;
    let mut size = u64::from(sb[0]) & ((1u64 << (8 - slen)) - 1);
    let mut all_ones = size == (1u64 << (8 - slen)) - 1;
    for v in &sb[1..] {
        size = (size << 8) | u64::from(*v);
        all_ones &= *v == 0xFF;
    }
    Some(Ebml { id, size: (!all_ones).then_some(size), hdr: (idlen + slen) as u64 })
}

fn ebml_at<R: Read + Seek>(r: &mut R, pos: u64, len: u64) -> Option<Ebml> {
    let n = 12.min(len.checked_sub(pos)?);
    ebml_header(&read_at(r, pos, n, len)?)
}

fn detect_matroska<R: Read + Seek>(r: &mut R, len: u64) -> Option<Projection> {
    // The EBML header, skipped by size, then the Segment.
    let ebml = ebml_at(r, 0, len)?;
    let mut pos = ebml.hdr + ebml.size?;
    let mut seg = ebml_at(r, pos, len)?;
    while seg.id != ID_SEGMENT {
        pos = pos.checked_add(seg.hdr)?.checked_add(seg.size?)?;
        seg = ebml_at(r, pos, len)?;
    }
    let data = pos + seg.hdr;
    let end = seg.size.map_or(len, |s| data.saturating_add(s).min(len));

    let mut pos = data;
    let mut tracks_at: Option<u64> = None;
    for _ in 0..MAX_STEPS {
        let e = ebml_at(r, pos, end)?;
        if e.id == ID_CLUSTER {
            // Tracks normally comes before the clusters; when it does not, the SeekHead may say where.
            let p = tracks_at.filter(|p| *p >= data && *p < end)?;
            let t = ebml_at(r, p, end)?;
            let size = t.size.filter(|s| t.id == ID_TRACKS && *s <= MAX_TRACKS)?;
            return parse_mkv_tracks(&read_at(r, p + t.hdr, size, len)?);
        }
        let size = e.size?; // an unknown-size element other than a cluster cannot be skipped
        let content = pos + e.hdr;
        match e.id {
            ID_TRACKS if size <= MAX_TRACKS => return parse_mkv_tracks(&read_at(r, content, size, len)?),
            ID_TRACKS => return None,
            ID_SEEKHEAD if size <= 16 * 1024 && tracks_at.is_none() => {
                tracks_at = read_at(r, content, size, len).and_then(|b| tracks_seek_position(&b)).map(|p| data + p);
            }
            _ => {}
        }
        pos = content.checked_add(size)?;
    }
    None
}

/// `SeekPosition` (relative to the segment) of the `Tracks` entry in a `SeekHead` body.
fn tracks_seek_position(body: &[u8]) -> Option<u64> {
    for (id, seek) in ebml_elements(body) {
        if id != ID_SEEK {
            continue;
        }
        let mut is_tracks = false;
        let mut at = None;
        for (id, v) in ebml_elements(seek) {
            match id {
                ID_SEEK_ID => is_tracks = v.iter().fold(0u32, |a, b| (a << 8) | u32::from(*b)) == ID_TRACKS,
                ID_SEEK_POS => at = Some(uint(v)),
                _ => {}
            }
        }
        if is_tracks {
            return at;
        }
    }
    None
}

/// The elements of an in-memory EBML body, as `(id, data)`; stops at anything malformed.
fn ebml_elements(buf: &[u8]) -> Vec<(u32, &[u8])> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < buf.len() && out.len() < 256 {
        let Some(e) = ebml_header(&buf[pos..]) else { break };
        let start = pos + e.hdr as usize;
        let end = match e.size {
            Some(s) => usize::try_from(s).ok().and_then(|s| start.checked_add(s)),
            None => Some(buf.len()),
        };
        let Some(end) = end.filter(|e| *e <= buf.len()) else { break };
        out.push((e.id, &buf[start..end]));
        pos = end;
    }
    out
}

fn uint(b: &[u8]) -> u64 {
    b.iter().take(8).fold(0u64, |a, v| (a << 8) | u64::from(*v))
}

fn float(b: &[u8]) -> Option<f64> {
    match b.len() {
        4 => Some(f64::from(f32::from_be_bytes(b.try_into().ok()?))),
        8 => Some(f64::from_be_bytes(b.try_into().ok()?)),
        _ => None,
    }
}

/// Body of a `Tracks` element: the first video track.
pub(crate) fn parse_mkv_tracks(body: &[u8]) -> Option<Projection> {
    for (id, entry) in ebml_elements(body) {
        if id != ID_TRACK_ENTRY {
            continue;
        }
        let mut video = None;
        let mut is_video = false;
        for (id, v) in ebml_elements(entry) {
            match id {
                ID_TRACK_TYPE => is_video = uint(v) == 1,
                ID_VIDEO => video = Some(v),
                _ => {}
            }
        }
        if is_video {
            return parse_mkv_video(video?);
        }
    }
    None
}

/// Body of a `Video` element.
fn parse_mkv_video(body: &[u8]) -> Option<Projection> {
    let mut stereo = StereoLayout::Mono;
    let mut kind = ProjectionKind::Flat;
    let mut private: &[u8] = &[];
    let mut pose = (0.0, 0.0, 0.0);
    for (id, v) in ebml_elements(body) {
        match id {
            ID_STEREO_MODE => {
                stereo = match uint(v) {
                    1 | 11 => StereoLayout::LeftRight,
                    2 | 3 => StereoLayout::TopBottom,
                    _ => StereoLayout::Mono,
                }
            }
            ID_PROJECTION => {
                for (id, v) in ebml_elements(v) {
                    match id {
                        ID_PROJ_TYPE => {
                            kind = match uint(v) {
                                0 => ProjectionKind::Flat,
                                1 => ProjectionKind::Equirectangular,
                                2 => ProjectionKind::Cubemap,
                                _ => ProjectionKind::Mesh,
                            }
                        }
                        ID_PROJ_PRIVATE => private = v,
                        ID_POSE_YAW => pose.0 = float(v).unwrap_or(0.0),
                        ID_POSE_PITCH => pose.1 = float(v).unwrap_or(0.0),
                        ID_POSE_ROLL => pose.2 = float(v).unwrap_or(0.0),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    let mut coverage = (360.0, 180.0);
    if kind == ProjectionKind::Equirectangular
        && let (Some(t), Some(b), Some(l), Some(r)) = (be32(private, 4), be32(private, 8), be32(private, 12), be32(private, 16))
    {
        // Same bounds as the MP4 `equi` box (private data = version/flags + four 0.32 fractions).
        let frac = |a: u32, b: u32| (f64::from(a) + f64::from(b)) / 4_294_967_296.0;
        coverage = (360.0 * (1.0 - frac(l, r)), 180.0 * (1.0 - frac(t, b)));
    }
    finish(kind, stereo, pose, coverage)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn bx(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut v = ((8 + payload.len()) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(kind);
        v.extend_from_slice(payload);
        v
    }

    fn full(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        bx(kind, &[&[0u8; 4][..], payload].concat())
    }

    fn fx(deg: f64) -> [u8; 4] {
        ((deg * 65536.0) as i32).to_be_bytes()
    }

    fn sv3d(proj_box: Vec<u8>, pose: (f64, f64, f64)) -> Vec<u8> {
        let prhd = full(b"prhd", &[fx(pose.0), fx(pose.1), fx(pose.2)].concat());
        bx(b"sv3d", &[full(b"svhd", b"test\0"), bx(b"proj", &[prhd, proj_box].concat())].concat())
    }

    /// A whole MP4: `ftyp`, an `mdat` of `mdat_len` zero bytes, `moov` last (as ffmpeg writes it) or first.
    fn mp4_with_entry(entry_children: &[u8], handler: &[u8; 4], moov_first: bool, extra_trak: &[u8]) -> Vec<u8> {
        let mut entry_body = vec![0u8; 78];
        entry_body.extend_from_slice(entry_children);
        let entry = bx(b"avc1", &entry_body);
        let stsd = full(b"stsd", &[&1u32.to_be_bytes()[..], &entry].concat());
        let stbl = bx(b"stbl", &[full(b"stts", &[0u8; 4]), stsd].concat());
        let minf = bx(b"minf", &[full(b"vmhd", &[0u8; 8]), stbl].concat());
        let hdlr = full(b"hdlr", &[&[0u8; 4][..], handler, &[0u8; 12]].concat());
        let mdia = bx(b"mdia", &[full(b"mdhd", &[0u8; 20]), hdlr, minf].concat());
        let trak = bx(b"trak", &[full(b"tkhd", &[0u8; 80]), mdia, extra_trak.to_vec()].concat());
        let moov = bx(b"moov", &[full(b"mvhd", &[0u8; 96]), trak].concat());
        let ftyp = bx(b"ftyp", b"isom\0\0\0\0isom");
        let mdat = bx(b"mdat", &vec![0u8; 50_000]);
        if moov_first { [ftyp, moov, mdat].concat() } else { [ftyp, mdat, moov].concat() }
    }

    fn detect_bytes(b: &[u8]) -> Option<Projection> {
        detect_reader(&mut Cursor::new(b), b.len() as u64)
    }

    #[test]
    fn mp4_box_with_a_64_bit_size_that_overflows_is_rejected_without_panic() {
        let mut huge = vec![0, 0, 0, 1];
        huge.extend_from_slice(b"free");
        huge.extend_from_slice(&u64::MAX.to_be_bytes());
        let ftyp = bx(b"ftyp", b"isom\0\0\0\0isom");
        let b = [ftyp.clone(), huge].concat();
        assert!(detect_bytes(&b).is_none());
        let n = b.len() as u64;
        assert!(box_header(&mut Cursor::new(&b), ftyp.len() as u64, n, n).is_none());
    }

    #[test]
    fn mp4_v2_equirectangular_with_pose_and_stereo() {
        let equi = full(b"equi", &[0u8; 16]);
        let st3d = full(b"st3d", &[1]);
        let entry = [st3d, sv3d(equi, (90.0, -15.5, 3.0))].concat();
        let p = detect_bytes(&mp4_with_entry(&entry, b"vide", false, &[])).expect("detected");
        assert_eq!(p.kind, ProjectionKind::Equirectangular);
        assert_eq!(p.stereo, StereoLayout::TopBottom);
        assert_eq!((p.yaw, p.pitch, p.roll), (90.0, -15.5, 3.0));
        assert_eq!((p.coverage_h, p.coverage_v), (360.0, 180.0));
        assert_eq!(p.source, ProjectionSource::Metadata);
        // Same file with moov first.
        assert_eq!(detect_bytes(&mp4_with_entry(&entry, b"vide", true, &[])), Some(p));
    }

    #[test]
    fn mp4_v2_vr180_bounds_and_cubemap_and_mesh() {
        // left and right bounds of a quarter each: 180 degrees wide.
        let q = (1u32 << 30).to_be_bytes();
        let equi = full(b"equi", &[&[0u8; 8][..], &q, &q].concat());
        let p = detect_bytes(&mp4_with_entry(&sv3d(equi, (0.0, 0.0, 0.0)), b"vide", false, &[])).unwrap();
        assert!((p.coverage_h - 180.0).abs() < 1e-9 && p.coverage_v == 180.0);

        let cbmp = full(b"cbmp", &[0u8; 8]);
        let p = detect_bytes(&mp4_with_entry(&sv3d(cbmp, (0.0, 0.0, 0.0)), b"vide", false, &[])).unwrap();
        assert_eq!(p.kind, ProjectionKind::Cubemap);
        assert!(p.is_unsupported() && !p.is_360());

        let mshp = full(b"mshp", &[0u8; 8]);
        let p = detect_bytes(&mp4_with_entry(&sv3d(mshp, (0.0, 0.0, 0.0)), b"vide", false, &[])).unwrap();
        assert_eq!(p.kind, ProjectionKind::Mesh);
    }

    #[test]
    fn mp4_without_spherical_boxes_or_audio_track_is_flat() {
        assert_eq!(detect_bytes(&mp4_with_entry(&[], b"vide", false, &[])), None);
        // an audio track carrying the boxes is not a video track
        let equi = full(b"equi", &[0u8; 16]);
        assert_eq!(detect_bytes(&mp4_with_entry(&sv3d(equi, (0.0, 0.0, 0.0)), b"soun", false, &[])), None);
        // st3d alone (flat stereo video) is not 360
        assert_eq!(detect_bytes(&mp4_with_entry(&full(b"st3d", &[2]), b"vide", false, &[])), None);
    }

    fn xmp(extra: &str) -> Vec<u8> {
        let xml = format!(
            "<?xml version=\"1.0\"?><rdf:SphericalVideo xmlns:rdf=\"x\" xmlns:GSpherical=\"y\">\
             <GSpherical:Spherical>true</GSpherical:Spherical>\
             <GSpherical:ProjectionType>equirectangular</GSpherical:ProjectionType>{extra}</rdf:SphericalVideo>"
        );
        bx(b"uuid", &[&V1_UUID[..], xml.as_bytes()].concat())
    }

    #[test]
    fn mp4_google_v1_xmp() {
        let u = xmp("<GSpherical:StereoMode>left-right</GSpherical:StereoMode>\
                     <GSpherical:InitialViewHeadingDegrees>90</GSpherical:InitialViewHeadingDegrees>\
                     <GSpherical:InitialViewPitchDegrees>-10</GSpherical:InitialViewPitchDegrees>");
        let p = detect_bytes(&mp4_with_entry(&[], b"vide", false, &u)).expect("v1");
        assert_eq!(p.kind, ProjectionKind::Equirectangular);
        assert_eq!(p.stereo, StereoLayout::LeftRight);
        assert_eq!((p.yaw, p.pitch, p.roll), (90.0, -10.0, 0.0));
    }

    #[test]
    fn xmp_variants() {
        // attribute style, cropped panorama (half the width and height), not spherical, wrong uuid
        let attr = "<rdf:Description GSpherical:Spherical=\"true\" GSpherical:ProjectionType=\"equirectangular\" \
                    GSpherical:FullPanoWidthPixels=\"4000\" GSpherical:CroppedAreaImageWidthPixels=\"2000\" \
                    GSpherical:FullPanoHeightPixels=\"2000\" GSpherical:CroppedAreaImageHeightPixels=\"1000\"/>";
        let p = parse_xmp(attr).unwrap();
        assert_eq!((p.coverage_h, p.coverage_v), (180.0, 90.0));
        assert_eq!(parse_xmp("<GSpherical:Spherical>false</GSpherical:Spherical>"), None);
        assert_eq!(parse_xmp("no xmp here"), None);
        assert_eq!(parse_xmp_uuid(b"0123456789abcdef<GSpherical:Spherical>true</GSpherical:Spherical>"), None);
        assert_eq!(parse_xmp_uuid(b"short"), None);
    }

    #[test]
    fn mp4_truncated_and_garbage_never_panic() {
        let equi = full(b"equi", &[0u8; 16]);
        let good = mp4_with_entry(&sv3d(equi, (1.0, 2.0, 3.0)), b"vide", false, &[]);
        assert!(detect_bytes(&good).is_some());
        for cut in (0..good.len()).step_by(997).chain(good.len() - 300..good.len()) {
            let _ = detect_bytes(&good[..cut]); // must not panic; usually None
        }
        // moov cut inside: None
        assert_eq!(detect_bytes(&good[..good.len() - 10]), None);
        // every single-byte corruption of the metadata area stays safe
        let tail = good.len() - 400;
        for i in tail..good.len() {
            let mut bad = good.clone();
            bad[i] ^= 0xFF;
            let _ = detect_bytes(&bad);
        }
        // sizes that point backwards / overflow
        let mut evil = good.clone();
        let moov_at = good.len() - bx(b"moov", &[]).len();
        let _ = moov_at;
        for b in evil.iter_mut().skip(4).step_by(7) {
            *b = 0xFF;
        }
        let _ = detect_bytes(&evil);
        assert_eq!(detect_bytes(&[]), None);
        assert_eq!(detect_bytes(&[0u8; 7]), None);
        assert_eq!(detect_bytes(&vec![0xABu8; 5000]), None);
        let mut zero_sized = bx(b"ftyp", b"isom");
        zero_sized.extend_from_slice(&[0, 0, 0, 0, b'f', b'r', b'e', b'e', 1, 2, 3]);
        assert_eq!(detect_bytes(&zero_sized), None);
    }

    // --- Matroska ---

    fn vint(n: usize) -> Vec<u8> {
        assert!(n < 1 << 28);
        if n < 127 { vec![0x80 | n as u8] } else { (0x1000_0000u32 | n as u32).to_be_bytes().to_vec() }
    }

    fn el(id: u32, body: &[u8]) -> Vec<u8> {
        let mut idb: Vec<u8> = id.to_be_bytes().iter().copied().skip_while(|b| *b == 0).collect();
        idb.extend(vint(body.len()));
        idb.extend_from_slice(body);
        idb
    }

    fn mkv_tracks(projection: Option<Vec<u8>>, stereo: Option<u8>, track_type: u8) -> Vec<u8> {
        let mut video = Vec::new();
        if let Some(s) = stereo {
            video.extend(el(ID_STEREO_MODE, &[s]));
        }
        if let Some(p) = projection {
            video.extend(el(ID_PROJECTION, &p));
        }
        el(ID_TRACKS, &el(ID_TRACK_ENTRY, &[el(ID_TRACK_TYPE, &[track_type]), el(ID_VIDEO, &video)].concat()))
    }

    fn mkv_file(segment_children: &[u8]) -> Vec<u8> {
        [el(0x1A45_DFA3, &el(0x4282, b"matroska")), el(ID_SEGMENT, segment_children)].concat()
    }

    fn proj(kind: u8, yaw: f32, pitch: f32, roll: f32, private: &[u8]) -> Vec<u8> {
        let mut v = el(ID_PROJ_TYPE, &[kind]);
        if !private.is_empty() {
            v.extend(el(ID_PROJ_PRIVATE, private));
        }
        v.extend(el(ID_POSE_YAW, &yaw.to_be_bytes()));
        v.extend(el(ID_POSE_PITCH, &f64::from(pitch).to_be_bytes()));
        v.extend(el(ID_POSE_ROLL, &roll.to_be_bytes()));
        v
    }

    #[test]
    fn matroska_projection_pose_and_stereo() {
        let tracks = mkv_tracks(Some(proj(1, 45.0, -20.0, 5.0, &[])), Some(3), 1);
        let file = mkv_file(&[el(0xEC, &[0; 100]), tracks].concat());
        let p = detect_bytes(&file).expect("mkv");
        assert_eq!(p.kind, ProjectionKind::Equirectangular);
        assert_eq!(p.stereo, StereoLayout::TopBottom);
        assert_eq!((p.yaw, p.pitch, p.roll), (45.0, -20.0, 5.0));
        // side-by-side
        let f = mkv_file(&mkv_tracks(Some(proj(1, 0.0, 0.0, 0.0, &[])), Some(1), 1));
        assert_eq!(detect_bytes(&f).unwrap().stereo, StereoLayout::LeftRight);
        // cubemap, rectangular, no projection, audio-only track
        let f = mkv_file(&mkv_tracks(Some(proj(2, 0.0, 0.0, 0.0, &[])), None, 1));
        assert_eq!(detect_bytes(&f).unwrap().kind, ProjectionKind::Cubemap);
        assert_eq!(detect_bytes(&mkv_file(&mkv_tracks(Some(proj(0, 0.0, 0.0, 0.0, &[])), None, 1))), None);
        assert_eq!(detect_bytes(&mkv_file(&mkv_tracks(None, Some(2), 1))), None);
        assert_eq!(detect_bytes(&mkv_file(&mkv_tracks(Some(proj(1, 0.0, 0.0, 0.0, &[])), None, 2))), None);
    }

    #[test]
    fn matroska_equirectangular_bounds() {
        let q = (1u32 << 30).to_be_bytes();
        let private = [&[0u8; 12][..], &q, &q].concat();
        let f = mkv_file(&mkv_tracks(Some(proj(1, 0.0, 0.0, 0.0, &private)), None, 1));
        let p = detect_bytes(&f).unwrap();
        assert!((p.coverage_h - 180.0).abs() < 1e-9);
    }

    #[test]
    fn matroska_tracks_after_clusters_found_through_seekhead() {
        let tracks = mkv_tracks(Some(proj(1, 0.0, 0.0, 0.0, &[])), None, 1);
        let cluster = el(ID_CLUSTER, &[0u8; 300]);
        // SeekHead placed first, pointing at Tracks after the cluster; positions are relative to the segment data.
        let seek_len = |pos: usize| {
            el(ID_SEEKHEAD, &el(ID_SEEK, &[el(ID_SEEK_ID, &ID_TRACKS.to_be_bytes()), el(ID_SEEK_POS, &(pos as u32).to_be_bytes())].concat()))
        };
        let head_len = seek_len(0).len();
        let head = seek_len(head_len + cluster.len());
        let f = mkv_file(&[head, cluster.clone(), tracks.clone()].concat());
        assert!(detect_bytes(&f).is_some());
        // Without a SeekHead there is nothing to find.
        let f = mkv_file(&[cluster, tracks].concat());
        assert_eq!(detect_bytes(&f), None);
    }

    #[test]
    fn matroska_truncated_and_garbage_never_panic() {
        let f = mkv_file(&mkv_tracks(Some(proj(1, 10.0, 0.0, 0.0, &[])), Some(2), 1));
        assert!(detect_bytes(&f).is_some());
        for cut in 0..f.len() {
            let _ = detect_bytes(&f[..cut]);
        }
        for i in 0..f.len() {
            let mut bad = f.clone();
            bad[i] ^= 0xA5;
            let _ = detect_bytes(&bad);
        }
        // unknown-size segment is fine; unknown-size element before Tracks is not skippable
        let tracks = mkv_tracks(Some(proj(1, 0.0, 0.0, 0.0, &[])), None, 1);
        let mut unknown = el(0x1A45_DFA3, &el(0x4282, b"webm"));
        unknown.extend([0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
        unknown.extend(tracks);
        assert!(detect_bytes(&unknown).is_some());
    }

    #[test]
    fn ebml_header_rejects_garbage() {
        assert!(ebml_header(&[]).is_none());
        assert!(ebml_header(&[0x00, 0x80]).is_none());
        assert!(ebml_header(&[0xAE]).is_none());
        let h = ebml_header(&[0xAE, 0x82]).unwrap();
        assert_eq!((h.id, h.size, h.hdr), (0xAE, Some(2), 2));
        assert_eq!(ebml_header(&[0xAE, 0xFF]).unwrap().size, None);
    }

    #[test]
    fn extension_gate_skips_other_files() {
        assert_eq!(container_for_extension(Path::new("a.MP4")), Some(Container::Mp4));
        assert_eq!(container_for_extension(Path::new("a.webm")), Some(Container::Matroska));
        assert_eq!(container_for_extension(Path::new("a.avi")), None);
        assert_eq!(container_for_extension(Path::new("noext")), None);
        assert_eq!(detect(Path::new("definitely-missing.avi")), None);
        assert_eq!(detect(Path::new("definitely-missing.mp4")), None);
    }

    const X2: &str = "2_1482.470_1513.140_1518.280_0.492_-1.413_-178.142_1482.010_4550.000_1515.690_-0.543_-1.860_-0.179_6080_3040_3113";
    const X3: &str = "2_2886.200_2971.070_3001.140_0.050_-0.146_90.082_2896.550_8929.650_2980.540_-0.056_-0.187_90.277_11904_5952_2887";
    const X5: &str = "2_2646.039_2688.390_2703.290_0.372_-0.441_90.142_2651.758_8078.340_2692.770_-0.361_-0.363_89.439_10752_5376_11378";
    const ONE_RS_1INCH: &str = "2_1632.300_1605.970_1629.610_-0.045_-0.138_179.385_1629.170_4870.500_1627.020_0.150_-0.366_0.672_6528_3264_3134";

    fn lenses_of(cal: &str) -> [FisheyeLens; 2] {
        lenses_of_model(None, cal)
    }

    fn lenses_of_model(model: Option<&str>, cal: &str) -> [FisheyeLens; 2] {
        DualFisheye::from_calibration(model, &insta360::parse_calibration(cal).expect("calibration")).lenses
    }

    #[test]
    fn dual_fisheye_from_the_calibration_of_four_real_cameras() {
        for cal in [X2, X3, X5, ONE_RS_1INCH] {
            let [a, b] = lenses_of(cal);
            for l in [a, b] {
                assert!((0.45..=0.55).contains(&l.v) && (0.45..=0.52).contains(&l.radius), "{cal}: {l:?}");
                assert!((90.0..=96.0).contains(&l.half_fov) && l.pitch == 0.0, "{cal}: {l:?}");
                assert!(l.roll.abs() <= 180.0, "{cal}: {l:?}");
            }
            assert!((0.2..0.3).contains(&a.u) && (0.7..0.8).contains(&b.u), "{cal}: lens 2 is in the right half");
            assert_eq!((a.yaw, b.yaw), (0.0, 180.0));
        }
        // X3 / X5: a3 near 90, circles upright: rolls near 0.
        let [a, b] = lenses_of(X3);
        assert!((a.roll - 0.082).abs() < 1e-9 && (b.roll - 0.277).abs() < 1e-9);
        assert!((a.u - 2971.07 / 5952.0 * 0.5).abs() < 1e-12 && (b.u - (0.5 + (8929.65 - 5952.0) / 5952.0 * 0.5)).abs() < 1e-12);
        assert!((a.v - 3001.14 / 5952.0).abs() < 1e-12 && (a.radius - 2886.2 / 5952.0).abs() < 1e-12);
        // ONE X2: circles turned by about 90 degrees, opposite senses for the two lenses.
        let [a, b] = lenses_of(X2);
        assert!((a.roll - 91.858).abs() < 1e-9 && (b.roll + 90.179).abs() < 1e-9, "{a:?} {b:?}");
        assert_eq!(a.half_fov, 91.0);
        // ONE RS 1-inch: frames upside down.
        let [a, b] = lenses_of(ONE_RS_1INCH);
        assert!((a.roll - 179.385).abs() < 1e-9 && (b.roll + 179.328).abs() < 1e-9, "{a:?} {b:?}");
    }

    #[test]
    fn camera_quirks_need_the_model_and_the_size_and_the_size_alone_when_the_model_is_unknown() {
        // The ONE X2 and ONE RS names as the cameras write them.
        let x2 = lenses_of_model(Some("Insta360 ONE X2"), X2);
        assert_eq!(x2[0].half_fov, 91.0);
        let rs = lenses_of_model(Some("Insta360 OneRS"), ONE_RS_1INCH);
        assert!((rs[0].roll - 179.385).abs() < 1e-9);
        // No model name: the size decides, as before.
        assert_eq!(lenses_of_model(None, X2)[0].half_fov, 91.0);
        assert_eq!(lenses_of_model(Some(""), X2)[0].half_fov, 91.0);
        assert!((lenses_of_model(None, ONE_RS_1INCH)[0].roll - 179.385).abs() < 1e-9);
        // Another camera that happens to use the same calibration space size gets no quirk.
        assert_eq!(lenses_of_model(Some("Insta360 X3"), X2)[0].half_fov, 95.0);
        let other = lenses_of_model(Some("Insta360 X3"), ONE_RS_1INCH);
        assert!((other[0].roll - 89.385).abs() < 1e-9, "{:?}", other[0]);
        // A camera of the quirk's model with another size gets none either.
        assert_eq!(lenses_of_model(Some("Insta360 ONE X2"), X3)[0].half_fov, 95.0);
    }

    #[test]
    fn dual_fisheye_nominal_and_damaged_calibration() {
        let n = DualFisheye::nominal(200.0);
        assert_eq!(n.lenses[0], FisheyeLens { u: 0.25, v: 0.5, radius: 0.5, yaw: 0.0, pitch: 0.0, roll: 0.0, half_fov: 100.0, k: [0.0; 5] });
        assert_eq!(n.lenses[1], FisheyeLens { u: 0.75, yaw: 180.0, ..n.lenses[0] });
        assert_eq!(DualFisheye::nominal(f64::NAN).lenses[0].half_fov, 100.0);
        // A lens with absurd values falls back to the nominal lens; the other keeps its calibration.
        let mut c = insta360::parse_calibration(X3).unwrap();
        c.lenses[1].cx = 1e9;
        let [a, b] = DualFisheye::from_calibration(None, &c).lenses;
        assert!((a.roll - 0.082).abs() < 1e-9);
        assert_eq!(b, DualFisheye::nominal(190.0).lenses[1]);
    }

    #[test]
    fn dual_fisheye_is_a_360_projection() {
        let p = Projection::dual_fisheye(DualFisheye::nominal(200.0));
        assert!(p.is_360() && !p.is_unsupported());
        assert_eq!((p.kind, p.source, p.yaw), (ProjectionKind::DualFisheye, ProjectionSource::Metadata, 0.0));
        assert_eq!(Projection::flat().lenses, None);
        assert!(applies_to(Path::new("VID_1_00_001.insv")) && applies_to(Path::new("a.LRV")));
        assert_eq!(detect(Path::new("definitely-missing.insv")), None);
    }

    fn apply(r: &Rotation, v: [f64; 3]) -> [f64; 3] {
        r.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
    }

    fn assert_vec(got: [f64; 3], want: [f64; 3]) {
        assert!(got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-9), "{got:?} != {want:?}");
    }

    /// Orthonormal with determinant +1.
    fn assert_rotation(r: &Rotation) {
        for i in 0..3 {
            for j in 0..3 {
                let dot: f64 = (0..3).map(|k| r[i][k] * r[j][k]).sum();
                assert!((dot - f64::from(u8::from(i == j))).abs() < 1e-9, "{r:?}");
            }
        }
        let det = r[0][0] * (r[1][1] * r[2][2] - r[1][2] * r[2][1]) - r[0][1] * (r[1][0] * r[2][2] - r[1][2] * r[2][0])
            + r[0][2] * (r[1][0] * r[2][1] - r[1][1] * r[2][0]);
        assert!((det - 1.0).abs() < 1e-9, "{r:?}");
    }

    #[test]
    fn levelling_takes_the_world_up_to_the_camera_up_with_the_smallest_turn() {
        assert_eq!(level_rotation([0.0, 2.0, 0.0]), Some(IDENTITY));
        let t = 20f64.to_radians();
        // Camera rolled 20 degrees to the right: a turn about the forward axis only.
        let r = level_rotation([t.sin(), t.cos(), 0.0]).expect("rotation");
        assert_rotation(&r);
        assert_vec(apply(&r, [0.0, 1.0, 0.0]), [t.sin(), t.cos(), 0.0]);
        assert_vec(apply(&r, [0.0, 0.0, 1.0]), [0.0, 0.0, 1.0]);
        // Camera tipped forward: a turn about the right axis only, so straight ahead stays ahead in yaw.
        let r = level_rotation([0.0, t.cos(), -t.sin()]).expect("rotation");
        assert_rotation(&r);
        assert_vec(apply(&r, [1.0, 0.0, 0.0]), [1.0, 0.0, 0.0]);
        assert_vec(apply(&r, [0.0, 1.0, 0.0]), [0.0, t.cos(), -t.sin()]);
        // Any direction, any length.
        for up in [[0.3, -0.2, 0.9], [-1.0, 0.1, 0.0], [0.0, -1.0, 1e-12]] {
            let r = level_rotation(up).expect("rotation");
            assert_rotation(&r);
            let n = (up[0] * up[0] + up[1] * up[1] + up[2] * up[2]).sqrt();
            assert_vec(apply(&r, [0.0, 1.0, 0.0]), up.map(|x| x / n));
        }
        // Upside down: turned about the forward axis.
        let r = level_rotation([0.0, -1.0, 0.0]).expect("rotation");
        assert_rotation(&r);
        assert_vec(apply(&r, [0.0, 0.0, 1.0]), [0.0, 0.0, 1.0]);
        assert_vec(apply(&r, [0.0, 1.0, 0.0]), [0.0, -1.0, 0.0]);
        for bad in [[0.0; 3], [f64::NAN, 1.0, 0.0], [f64::INFINITY, 0.0, 0.0]] {
            assert_eq!(level_rotation(bad), None);
        }
    }

    #[test]
    fn the_sensor_axes_of_each_camera_turn_its_up_reading_into_the_view_frame() {
        let lenses = DualFisheye::nominal(190.0);
        let up = |model: &str, eq: (u32, u32), imu: [f64; 3]| {
            lenses.with_level(Some(model), eq, imu).level.map(|r| apply(&r, [0.0, 1.0, 0.0]))
        };
        // X4 / X5 / ONE RS 1-inch: up is -x, x of the view is +z, forward is +y.
        for model in ["Insta360 X4", "Insta360 X5"] {
            assert_vec(up(model, (0, 0), [-1.0, 0.0, 0.0]).expect(model), [0.0, 1.0, 0.0]);
            assert_vec(up(model, (0, 0), [-0.6, 0.0, 0.8]).expect(model), [0.8, 0.6, 0.0]);
            assert_vec(up(model, (0, 0), [-0.6, 0.8, 0.0]).expect(model), [0.0, 0.6, 0.8]);
        }
        // X3: up is -x, x of the view is -z, forward is -y.
        assert_vec(up("Insta360 X3", (11904, 5952), [-1.0, 0.0, 0.0]).expect("X3"), [0.0, 1.0, 0.0]);
        assert_vec(up("Insta360 X3", (11904, 5952), [-0.6, 0.0, 0.8]).expect("X3"), [-0.8, 0.6, 0.0]);
        assert_vec(up("Insta360 X3", (11904, 5952), [-0.6, 0.8, 0.0]).expect("X3"), [0.0, 0.6, -0.8]);
        assert_vec(up("Insta360 OneRS", (6528, 3264), [-0.6, 0.0, 0.8]).expect("ONE RS"), [0.8, 0.6, 0.0]);
        // ONE X2: up is +x, x of the view is +z, forward is -y.
        assert_vec(up("Insta360 ONE X2", (6080, 3040), [1.0, 0.0, 0.0]).expect("X2"), [0.0, 1.0, 0.0]);
        assert_vec(up("Insta360 ONE X2", (6080, 3040), [0.6, -0.8, 0.0]).expect("X2"), [0.0, 0.6, 0.8]);
        assert_vec(up("Insta360 ONE X2", (6080, 3040), [0.6, 0.0, 0.8]).expect("X2"), [0.8, 0.6, 0.0]);
        // Unknown cameras, the ONE RS 360 lens module and names that only contain a known one: no level.
        assert_eq!(up("Insta360 ONE X", (6080, 3040), [1.0, 0.0, 0.0]), None);
        assert_eq!(up("Insta360 OneRS", (6080, 3040), [-1.0, 0.0, 0.0]), None);
        assert_eq!(up("Insta360 X30", (0, 0), [-1.0, 0.0, 0.0]), None);
        assert_eq!(lenses.with_level(None, (6080, 3040), [1.0, 0.0, 0.0]).level, None);
        assert_eq!(up("Insta360 X5", (0, 0), [0.0; 3]), None);
        assert!(DualFisheye::can_level(Some("insta360 x5"), (1, 1)) && !DualFisheye::can_level(None, (1, 1)));
    }

    #[test]
    fn only_a_dual_fisheye_with_a_level_can_be_levelled() {
        let lenses = DualFisheye::nominal(190.0);
        assert!(!Projection::dual_fisheye(lenses).can_level());
        let levelled = lenses.with_level(Some("Insta360 X5"), (10752, 5376), [-0.9, 0.2, 0.3]);
        assert!(Projection::dual_fisheye(levelled).can_level());
        assert!(!Projection { kind: ProjectionKind::Equirectangular, ..Projection::dual_fisheye(levelled) }.can_level());
        assert!(!Projection::flat().can_level());
    }

    #[test]
    fn real_insta360_recordings_are_levelled_by_their_motion_data() {
        let dir = std::env::var_os("LANTERNA_CAMPIONI").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\WebDev\campioni-360".into());
        let level_of = |file: &str| -> Option<Option<Rotation>> {
            let p = dir.join(file);
            if !p.is_file() {
                println!("SKIPPED: {} not found", p.display());
                return None;
            }
            Some(detect(&p).expect("projection").lenses.expect("lenses").level)
        };
        // (file, camera up in the view frame) - the X5 rode a motorbike about 21 degrees off level.
        for (file, up) in [
            ("insta360-x5/VID_20250416_143628_00_005.insv", [0.316, 0.933, 0.173]),
            ("insta360-oners-1inch/VID_20220625_140410_00_008.insv", [0.031, 0.999, 0.016]),
            ("insta360-oners-1inch/VID_20220625_140410_10_008.insv", [0.031, 0.999, 0.016]),
        ] {
            let Some(level) = level_of(file) else { continue };
            let got = apply(&level.expect(file), [0.0, 1.0, 0.0]);
            assert!(got.iter().zip(up).all(|(g, w)| (g - w).abs() < 0.01), "{file}: {got:?}");
        }
        // The preview of a recording is levelled exactly like the recording, so the horizon does not
        // move when one replaces the other.
        if let (Some(original), Some(preview)) = (
            level_of("insta360-oners-1inch/VID_20220625_140410_00_008.insv"),
            level_of("insta360-oners-1inch/LRV_20220625_140410_11_008.insv"),
        ) {
            assert!(preview.is_some());
            assert_eq!(preview, original);
        }
        // The X3 on its tripod stays (about two degrees from) level.
        if let Some(level) = level_of("zenodo/VID_20231218_150323_10_022.insv") {
            let got = apply(&level.expect("X3"), [0.0, 1.0, 0.0]);
            assert!(got.iter().zip([-0.039, 0.999, -0.018]).all(|(g, w)| (g - w).abs() < 0.01), "X3: {got:?}");
        }
    }

    /// X3 and X4 ride a motorbike: upright in the rider's hand for the first seconds, tipped while
    /// being mounted, then laid on their side for the rest of the ride. Their first ten seconds mix
    /// those, so the recordings get no level; their axes are checked at a tipped and a sideways
    /// moment instead (the renders that proved them showed a level horizon with exactly these).
    #[test]
    fn real_x3_and_x4_motion_data_turns_into_the_up_of_their_pictures() {
        let dir = std::env::var_os("LANTERNA_CAMPIONI").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\WebDev\campioni-360".into());
        let x3 = ("Insta360 X3", (11904, 5952), "insta360-x3-tilted/VID_20240415_213146_00_089.insv");
        let x4 = ("Insta360 X4", (16000, 6000), "insta360-x4/VID_20240415_213145_00_035.insv");
        // (camera, seconds of video, camera up in the view frame): on its side the X3's lens 1
        // looks at the sky and the X4's lens 2 does.
        for ((model, eq, file), from, to, want) in [
            (x3, 6.0, 6.25, [-0.40, 0.92, 0.03]),
            (x3, 19.5, 20.5, [0.01, -0.03, 1.0]),
            (x4, 3.5, 3.75, [0.51, 0.84, -0.20]),
            (x4, 19.5, 20.5, [0.03, -0.07, -1.0]),
        ] {
            let p = dir.join(file);
            if !p.is_file() {
                println!("SKIPPED: {} not found", p.display());
                continue;
            }
            let sensor = insta360::up_between(&p, from, to).expect(file);
            let level = DualFisheye::nominal(190.0).with_level(Some(model), eq, sensor).level.expect(model);
            let got = apply(&level, [0.0, 1.0, 0.0]);
            assert!(got.iter().zip(want).all(|(g, w)| (g - w).abs() < 0.05), "{model} at {from} s: {got:?}");
            let found = detect(&p).expect("projection").lenses.expect("lenses");
            assert_eq!(found.level, None, "{file}");
            // The X4's 8000 x 6000 sensor images: the circles sit in the middle of each video track.
            assert!((found.lenses[0].u - 0.25).abs() < 0.001 && (found.lenses[1].u - 0.75).abs() < 0.001, "{found:?}");
        }
    }

    /// The 48 signed permutations of three axes.
    fn signed_permutations() -> Vec<Rotation> {
        let mut out = Vec::new();
        for p in [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
            for signs in 0..8 {
                let mut m = [[0.0; 3]; 3];
                for (i, row) in m.iter_mut().enumerate() {
                    row[p[i]] = if signs >> i & 1 == 1 { -1.0 } else { 1.0 };
                }
                out.push(m);
            }
        }
        out
    }

    /// The fit of [`IMU_AXES`]'s gyroscope column (GYRO_FIT): the residual of every signed
    /// permutation of the gyroscope's axes at its metadata range, and of its own axes at other
    /// full scales. Printed for the record; the proven cameras must pick their own axes by a clear
    /// margin (the runner-up scores at least 1.4 times worse) with the best scale at the metadata's
    /// 2000 degrees per second (within 10 %), and the X5 sample must stay unproven (its best full
    /// scale is under half the metadata's: no gyroscope beats it).
    #[test]
    fn real_gyroscopes_fit_their_accelerometers_with_their_own_axes_and_range() {
        let dir = std::env::var_os("LANTERNA_CAMPIONI").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\WebDev\campioni-360".into());
        for (file, model, eq, proven) in [
            ("insta360-x3-tilted/VID_20240415_213146_00_089.insv", "Insta360 X3", (11904, 5952), true),
            ("insta360-x4/VID_20240415_213145_00_035.insv", "Insta360 X4", (16000, 6000), true),
            ("insta360-oners-1inch/VID_20220625_140410_00_008.insv", "Insta360 OneRS", (6528, 3264), true),
            ("insta360-x5/VID_20250416_143628_00_005.insv", "Insta360 X5", (10752, 5376), false),
        ] {
            let p = dir.join(file);
            if !p.is_file() {
                println!("SKIPPED: {} not found", p.display());
                continue;
            }
            let mut format = None;
            let raw = insta360::read_motion(&p, &|| false, |f| {
                format = Some(f);
                Some(|s| s)
            })
            .expect(file);
            let range = format.and_then(|f| f.gyro_range).expect("gyro range");
            assert_eq!(range, 2000.0, "{file}");
            let axes = imu_entry(Some(model), eq).expect(model).axes;
            assert_eq!(imu_entry(Some(model), eq).expect(model).gyro, proven, "{model}");
            let fit = |gyro_axes: &Rotation, range: f64| {
                let k = gyro_scale(&axes, range);
                horizon::gyro_fit_residual(&raw.iter().map(|s| sample_in_view(&axes, k, gyro_axes, s)).collect::<Vec<_>>())
            };
            let mut ranked: Vec<(f64, Rotation)> = signed_permutations().iter().map(|m| (fit(m, range), *m)).collect();
            ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
            let scales: Vec<(f64, f64)> = [0.0, 500.0, 1000.0, 1500.0, 1800.0, 2000.0, 2200.0, 2500.0, 3000.0].iter().map(|r| (*r, fit(&IDENTITY, *r))).collect();
            println!("{model}: best {:.2} {:?}, next {:.2} {:?}, third {:.2} {:?}", ranked[0].0, ranked[0].1, ranked[1].0, ranked[1].1, ranked[2].0, ranked[2].1);
            println!("{model}: own axes by full scale {scales:.2?}");
            let best_scale = scales.iter().min_by(|a, b| a.1.total_cmp(&b.1)).expect("scales").0;
            if proven {
                assert_eq!(ranked[0].1, IDENTITY, "{model}: the gyroscope's own axes fit best");
                assert!(ranked[1].0 > 1.4 * ranked[0].0, "{model}: by a clear margin ({:.2}x)", ranked[1].0 / ranked[0].0);
                assert!((best_scale - range).abs() <= 0.1 * range, "{model}: best full scale {best_scale}");
            } else {
                assert!(best_scale < 0.5 * range, "{model}: the sample now proves the gyroscope ({best_scale}); revisit IMU_AXES");
            }
        }
    }

    /// The folder of the user's own ONE X2 recordings, read in place: `LANTERNA_ONEX2_DIR`, else
    /// `Desktop\360\INSV` of the user profile.
    fn onex2_dir() -> Option<std::path::PathBuf> {
        std::env::var_os("LANTERNA_ONEX2_DIR")
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::var_os("USERPROFILE").map(|h| std::path::PathBuf::from(h).join("Desktop").join("360").join("INSV")))
    }

    /// The fit of the ONE X2's gyroscope column (GYRO_FIT): its doubles in the accelerometer's axes
    /// at 1 rad/s per unit beat every other signed permutation by a clear margin, and 1.0 is the
    /// best of the scales tried. Printed for the record.
    #[test]
    fn real_onex2_gyroscopes_fit_their_accelerometers_in_radians_per_second() {
        let Some(dir) = onex2_dir() else {
            println!("SKIPPED: no home folder for the ONE X2 recordings");
            return;
        };
        let (model, eq) = ("Insta360 ONE X2", (6080, 3040));
        for file in ["VID_20251031_150957_00_020.insv", "VID_20251031_153043_00_024.insv"] {
            let p = dir.join(file);
            if !p.is_file() {
                println!("SKIPPED: {} not found", p.display());
                continue;
            }
            let eq = insta360::inspect(&p).and_then(|i| i.trailer).and_then(|t| t.calibration).map_or(eq, |c| (c.eq_width, c.eq_height));
            let mut format = None;
            let raw = insta360::read_motion(&p, &|| false, |f| {
                format = Some(f);
                Some(|s| s)
            })
            .expect(file);
            assert!(!format.expect("format").sixteen_bit, "{file}");
            let entry = imu_entry(Some(model), eq).expect(model);
            assert!(entry.gyro, "{model}");
            let axes = entry.axes;
            let sign = determinant(&axes).signum();
            let fit = |gyro_axes: &Rotation, k: f64| horizon::gyro_fit_residual(&raw.iter().map(|s| sample_in_view(&axes, k * sign, gyro_axes, s)).collect::<Vec<_>>());
            let mut ranked: Vec<(f64, Rotation)> = signed_permutations().iter().map(|m| (fit(m, 1.0), *m)).collect();
            ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
            let scales: Vec<(f64, f64)> = [0.5, 0.75, 1.0, 1.5, 2.0].iter().map(|k| (*k, fit(&IDENTITY, *k))).collect();
            let none = fit(&IDENTITY, 0.0);
            println!("{file}: best {:.2} {:?}, next {:.2}, no gyroscope {none:.2}; own axes by scale {scales:.2?}", ranked[0].0, ranked[0].1, ranked[1].0);
            assert_eq!(ranked[0].1, IDENTITY, "{file}: the gyroscope's own axes fit best");
            assert!(ranked[1].0 > 1.4 * ranked[0].0, "{file}: by a clear margin ({:.2}x)", ranked[1].0 / ranked[0].0);
            let best = scales.iter().min_by(|a, b| a.1.total_cmp(&b.1)).expect("scales").0;
            assert_eq!(best, 1.0, "{file}: best scale");
            assert!(ranked[0].0 < none, "{file}: better than no gyroscope");
        }
    }

    /// A ONE X2 file gets a moving track from its doubles (its LRV preview too, which takes the
    /// original's trailer); the up direction swings while the camera is handheld.
    #[test]
    fn real_onex2_recordings_get_a_moving_up_track() {
        let Some(dir) = onex2_dir() else {
            println!("SKIPPED: no home folder for the ONE X2 recordings");
            return;
        };
        let p = dir.join("VID_20251031_150957_00_020.insv");
        if !p.is_file() {
            println!("SKIPPED: {} not found", p.display());
            return;
        }
        let track = level_track(&p, &|| false).expect("track");
        let spread = (0..=600).map(|i| degrees_between(track.at(f64::from(i) / 10.0), track.at(0.0))).fold(0.0, f64::max);
        println!("ONE X2: track {:.2} .. {:.2} s, spread {spread:.1} degrees over 0..60 s", track.start(), track.end());
        assert!(track.end() > 60.0 && spread > 5.0, "{spread}");
        let lrv = dir.join("LRV_20251031_150957_11_020.insv");
        if lrv.is_file() {
            assert_eq!(level_track(&lrv, &|| false).expect("lrv track"), track);
        }
    }

    fn degrees_between(a: [f64; 3], b: [f64; 3]) -> f64 {
        let n = (a.iter().map(|x| x * x).sum::<f64>() * b.iter().map(|x| x * x).sum::<f64>()).sqrt();
        ((a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) / n).clamp(-1.0, 1.0).acos().to_degrees()
    }

    /// The X3 on the motorbike: a track for the whole ride whose up swings by tens of degrees (the
    /// camera is tipped onto its side, then leans with the bike), from either file of the pair.
    #[test]
    fn the_real_x3_motorbike_ride_gets_a_moving_up_track() {
        let dir = std::env::var_os("LANTERNA_CAMPIONI").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\WebDev\campioni-360".into());
        let p = dir.join("insta360-x3-tilted/VID_20240415_213146_00_089.insv");
        if !p.is_file() {
            println!("SKIPPED: {} not found", p.display());
            return;
        }
        let started = std::time::Instant::now();
        let track = level_track(&p, &|| false).expect("track");
        println!("level_track took {:?}: {:.2} .. {:.2} s", started.elapsed(), track.start(), track.end());
        assert!(track.start() < 0.0 && track.end() > 40.0, "{} .. {}", track.start(), track.end());
        // Upright at the start (the static level of a still camera would say the same).
        assert!(degrees_between(track.at(0.0), [0.0, 1.0, 0.0]) < 10.0, "{:?}", track.at(0.0));
        // On its side during the ride: lens 1 looks at the sky.
        assert!(degrees_between(track.at(20.0), [0.0, 0.0, 1.0]) < 15.0, "{:?}", track.at(20.0));
        // And it moves while riding: the up direction differs by more than a few degrees within
        // the ride, not only between the hand-held start and the mount.
        let ride: Vec<[f64; 3]> = (150..450).map(|i| track.at(f64::from(i) / 10.0)).collect();
        let spread = ride.iter().map(|u| degrees_between(*u, ride[0])).fold(0.0, f64::max);
        println!("spread over 15..45 s: {spread:.1} degrees");
        assert!(spread > 5.0, "{spread}");
        let twin = level_track(&dir.join("insta360-x3-tilted/VID_20240415_213146_10_089.insv"), &|| false).expect("twin");
        assert_eq!(twin, track);
    }

    /// Still cameras: over the first ten seconds the track agrees with the fixed level within 2
    /// degrees (ONE RS 1-inch on its tripod, from the recording and from its LRV preview, and the
    /// X3 on its tripod). The X5 sample has no track: its gyroscope is not proven (GYRO_FIT).
    #[test]
    fn real_still_recordings_get_a_track_that_agrees_with_the_fixed_level() {
        let dir = std::env::var_os("LANTERNA_CAMPIONI").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\WebDev\campioni-360".into());
        for (file, model, eq) in [
            ("insta360-oners-1inch/VID_20220625_140410_00_008.insv", "Insta360 OneRS", (6528, 3264)),
            ("insta360-oners-1inch/LRV_20220625_140410_11_008.insv", "Insta360 OneRS", (6528, 3264)),
            ("zenodo/VID_20231218_150323_10_022.insv", "Insta360 X3", (11904, 5952)),
        ] {
            let p = dir.join(file);
            if !p.is_file() {
                println!("SKIPPED: {} not found", p.display());
                continue;
            }
            let track = level_track(&p, &|| false).expect(file);
            let trailer_file = insta360::primary_of(&p);
            let fixed = to_view(&imu_entry(Some(model), eq).expect(model).axes, insta360::read_up(&trailer_file).expect("still"));
            let worst = (0..=100).map(|i| degrees_between(track.at(f64::from(i) / 10.0), fixed)).fold(0.0, f64::max);
            println!("{file}: worst {worst:.2} degrees from the fixed level over 0..10 s");
            assert!(worst < 2.0, "{file}: {worst}");
        }
        let x5 = dir.join("insta360-x5/VID_20250416_143628_00_005.insv");
        if x5.is_file() {
            assert!(level_track(&x5, &|| false).is_none());
        }
        let osv = dir.join("dji-osmo360/CAM_20250715191201_0003_D.OSV");
        if osv.is_file() {
            assert!(level_track(&osv, &|| false).is_none());
        }
    }

    fn dji_lens(fx: f64, cx: f64, cy: f64, k: [f64; 5], angles: (f64, f64, f64)) -> dji::LensModel {
        dji::LensModel { fx, fy: fx, cx, cy, k, width: 3840.0, height: 3840.0, yaw: angles.0, pitch: angles.1, roll: angles.2 }
    }

    fn dji_calibration() -> dji::Calibration {
        dji::Calibration {
            lenses: [
                dji_lens(1046.38, 1920.85, 1916.73, [0.068134, -0.013797, 0.0117944, -0.00733225, 0.00104408], (179.546, 90.6169, -1.35563)),
                dji_lens(1048.03, 1910.77, 1916.24, [0.0644356, -0.00886799, 0.00849704, -0.00639127, 0.000955506], (-0.522708, 90.5975, 0.403851)),
            ],
        }
    }

    #[test]
    fn a_dji_calibration_places_both_lenses_in_the_merged_frame() {
        let g = DualFisheye::from_dji(&dji_calibration());
        assert_eq!(g.level, None);
        let (a, b) = (g.lenses[0], g.lenses[1]);
        // Track 0 left, track 1 right; u = (cx + i W) / 2W, v = cy / H.
        assert!((a.u - 1920.85 / 7680.0).abs() < 1e-9 && (b.u - (1910.77 + 3840.0) / 7680.0).abs() < 1e-9);
        assert!((a.v - 1916.73 / 3840.0).abs() < 1e-9 && (b.v - 1916.24 / 3840.0).abs() < 1e-9);
        assert!((a.half_fov - 99.11).abs() < 0.011 && (b.half_fov - 98.56).abs() < 0.011);
        // radius * H / half_fov is the focal length in pixels per radian.
        assert!((a.radius * 3840.0 / a.half_fov.to_radians() - 1046.38).abs() < 1e-6);
        assert!((b.radius * 3840.0 / b.half_fov.to_radians() - 1048.03).abs() < 1e-6);
        let close = |got: f64, want: f64| assert!((got - want).abs() < 1e-3, "{got} {want}");
        close(a.yaw, -179.5607);
        close(a.pitch, 0.6275);
        close(a.roll, -1.3557);
        close(b.yaw, 0.5185);
        close(b.pitch, 0.6012);
        close(b.roll, -0.4039);
        assert_eq!(a.k, [0.068134, -0.013797, 0.0117944, -0.00733225, 0.00104408]);
        assert_eq!(DualFisheye::nominal(200.0).lenses[0].k, [0.0; 5]);
    }

    #[test]
    fn an_unusable_dji_calibration_falls_back_to_the_nominal_lenses() {
        let nominal = DualFisheye::nominal(200.0);
        let mut c = dji_calibration();
        c.lenses[1].fx = 100.0; // the polynomial never reaches the edge of the image
        assert_eq!(DualFisheye::from_dji(&c), nominal);
        let mut c = dji_calibration();
        c.lenses[0].cx = 3000.0; // centre far from the middle
        assert_eq!(DualFisheye::from_dji(&c), nominal);
        let mut c = dji_calibration();
        c.lenses[0].k[0] = f64::NAN;
        assert_eq!(DualFisheye::from_dji(&c), nominal);
    }

    #[test]
    fn the_real_osmo_360_clip_is_a_calibrated_dual_fisheye() {
        let dir = std::env::var_os("LANTERNA_CAMPIONI").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\WebDev\campioni-360".into());
        let p = dir.join("dji-osmo360/CAM_20250715191201_0003_D.OSV");
        if !p.is_file() {
            println!("SKIPPED: {} not found", p.display());
            return;
        }
        let found = detect(&p).expect("projection").lenses.expect("lenses");
        assert_eq!(found.level, None);
        assert!(!Projection::dual_fisheye(found).can_level());
        let (a, b) = (found.lenses[0], found.lenses[1]);
        let near = |got: f64, want: f64, tol: f64| assert!((got - want).abs() <= tol, "{got} {want}");
        near(a.yaw, -179.5607, 2e-3);
        near(a.pitch, 0.6275, 2e-3);
        near(a.roll, -1.3557, 2e-3);
        near(b.yaw, 0.5185, 2e-3);
        near(b.pitch, 0.6012, 2e-3);
        near(b.roll, -0.4039, 2e-3);
        near(a.u, 1920.85 / 7680.0, 1e-5);
        near(b.u, (1910.77 + 3840.0) / 7680.0, 1e-5);
        near(a.v, 1916.73 / 3840.0, 1e-5);
        near(b.v, 1916.24 / 3840.0, 1e-5);
        near(a.half_fov, 99.11, 0.011);
        near(b.half_fov, 98.56, 0.011);
        assert!(a.k[0] > 0.06 && b.k[0] > 0.06);
    }

    #[test]
    fn the_real_osmo_360_ii_clip_is_a_calibrated_dual_fisheye_starting_on_its_front_lens() {
        let dir = std::env::var_os("LANTERNA_CAMPIONI").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\WebDev\campioni-360".into());
        let p = dir.join("dji-osmo360-ii/CAM_20260822131942_0016_D_1.osv");
        if !p.is_file() {
            println!("SKIPPED: {} not found", p.display());
            return;
        }
        // Two HEVC tracks of equal size make the merged dual fisheye; the data, audio and preview
        // tracks do not count as video.
        let info = insta360::inspect(&p).expect("inspect");
        assert_eq!(info.layout, insta360::Layout::TwoTracks);
        assert_eq!(info.video_tracks.len(), 2);
        assert!(info.trailer.is_none() && info.has_audio);
        let found = detect(&p).expect("projection").lenses.expect("lenses");
        assert_eq!(found.level, None);
        assert!(!Projection::dual_fisheye(found).can_level());
        let (a, b) = (found.lenses[0], found.lenses[1]);
        println!("360 II lens 1 (track 0): yaw {:.4} pitch {:.4} roll {:.4} u {:.5} v {:.5} fov {:.2}", a.yaw, a.pitch, a.roll, a.u, a.v, a.half_fov);
        println!("360 II lens 2 (track 1): yaw {:.4} pitch {:.4} roll {:.4} u {:.5} v {:.5} fov {:.2}", b.yaw, b.pitch, b.roll, b.u, b.v, b.half_fov);
        // The front lens is lens 1 (track 0, the left half), the back lens lens 2.
        assert!(a.yaw.abs() < 1.0, "{}", a.yaw);
        assert!(b.yaw.abs() > 179.0, "{}", b.yaw);
        let near = |got: f64, want: f64, tol: f64| assert!((got - want).abs() <= tol, "{got} {want}");
        near(a.yaw, -0.1511, 2e-3);
        near(a.pitch, 0.8553, 2e-3);
        near(a.roll, 0.3143, 2e-3);
        near(b.yaw, 179.8963, 2e-3);
        near(b.pitch, 0.8467, 2e-3);
        near(b.roll, 0.0552, 2e-3);
        near(a.u, 1922.37 / 7680.0, 1e-5);
        near(b.u, (1917.94 + 3840.0) / 7680.0, 1e-5);
        near(a.v, 1919.53 / 3840.0, 1e-5);
        near(b.v, 1915.26 / 3840.0, 1e-5);
        assert!(a.k[0] > 0.06 && b.k[0] > 0.06);
        assert!(a.half_fov > 90.0 && b.half_fov > 90.0);
    }

    #[test]
    fn override_to_projection() {
        let p = ProjectionOverride::Equirectangular { stereo: StereoLayout::TopBottom }.to_projection();
        assert!(p.is_360() && p.stereo == StereoLayout::TopBottom && p.source == ProjectionSource::Override);
        let p = ProjectionOverride::Equirectangular180 { stereo: StereoLayout::Mono }.to_projection();
        assert_eq!((p.coverage_h, p.coverage_v), (180.0, 180.0));
        let p = ProjectionOverride::Flat.to_projection();
        assert!(!p.is_360() && p.source == ProjectionSource::Override);
    }
}
