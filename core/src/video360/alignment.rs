//! Lens and horizon alignment for camera videos and photos.

use std::path::Path;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use super::projection::{DualFisheye, IDENTITY, Rotation};
use super::{dji, horizon, insta360};
use insta360::{Calibration, Layout, TrailerInfo};

mod cameras;
use cameras::{Camera, camera_for_lenses, camera_for_level};

#[cfg(test)]
mod tests;

/// The player waits only a few seconds for detection. A late level must leave the 360 view usable.
const LEVEL_TIMEOUT: Duration = Duration::from_secs(1);

/// Lenses and fixed horizon of an Insta360 or DJI recording.
pub(crate) fn video(path: &Path) -> Option<DualFisheye> {
    let info = insta360::inspect(path)?;
    let trailer = info.trailer.as_ref();
    let mut lenses = video_lenses(path, trailer);
    if let Some(camera) = trailer.and_then(level_camera) {
        lenses.level = level_within(trailer_file(path, &info.layout), move |path| {
            sensor_level(camera, insta360::read_up(path)?)
        });
    }
    Some(lenses)
}

/// Video geometry without a motion read, also used to frame thumbnails.
pub(crate) fn video_lenses(path: &Path, trailer: Option<&TrailerInfo>) -> DualFisheye {
    trailer.and_then(calibrated_lenses).unwrap_or_else(|| {
        // DJI .osv stores lens calibration in the djmd track.
        dji::read_calibration(path).map_or_else(
            || DualFisheye::nominal(200.0),
            |cal| DualFisheye::from_dji(&cal),
        )
    })
}

/// Lenses and horizon at the shutter timestamp of an Insta360 photo.
pub(crate) fn photo(path: &Path) -> DualFisheye {
    let Some(trailer) = insta360::read_trailer(path) else {
        return DualFisheye::nominal(200.0);
    };
    let Some(mut lenses) = calibrated_lenses(&trailer) else {
        return DualFisheye::nominal(200.0);
    };
    if let Some(camera) = level_camera(&trailer) {
        lenses.level = level_within(path, move |path| {
            fused_track(path, camera, &|| false)
                .and_then(|track| level_rotation(track.at(0.0)))
                .or_else(|| sensor_level(camera, insta360::read_photo_up(path)?))
        });
    }
    lenses
}

fn calibrated_lenses(trailer: &TrailerInfo) -> Option<DualFisheye> {
    let cal = trailer.calibration.as_ref()?;
    Some(lenses_from_calibration(
        trailer.model.as_deref(),
        cal,
        trailer.window_crop,
    ))
}

fn lenses_from_calibration(
    model: Option<&str>,
    cal: &Calibration,
    crop: Option<insta360::WindowCrop>,
) -> DualFisheye {
    let camera = camera_for_lenses(model, (cal.eq_width, cal.eq_height));
    let half_fov = camera.map_or(95.0, |camera| camera.half_fov(crop));
    let roll = camera.map_or(0.0, |camera| camera.roll);
    DualFisheye::from_calibration(cal, half_fov, roll)
}

fn level_camera(trailer: &TrailerInfo) -> Option<&'static Camera> {
    let cal = trailer.calibration.as_ref()?;
    camera_for_level(trailer.model.as_deref(), (cal.eq_width, cal.eq_height))
}

fn trailer_file<'a>(path: &'a Path, layout: &'a Layout) -> &'a Path {
    match layout {
        Layout::PairOfFiles { primary, .. } => primary,
        _ => path,
    }
}

/// Read the optional level on a helper thread. If the read is late, the thread finishes on its own.
fn level_within(
    path: &Path,
    read: impl FnOnce(&Path) -> Option<Rotation> + Send + 'static,
) -> Option<Rotation> {
    let (tx, rx) = mpsc::channel();
    let path = path.to_path_buf();
    thread::Builder::new()
        .name("lanterna-level".into())
        .spawn(move || {
            let _ = tx.send(read(&path));
        })
        .ok()?;
    rx.recv_timeout(LEVEL_TIMEOUT).ok().flatten()
}

impl DualFisheye {
    /// Set the lens level from an up vector in the camera's sensor frame, when its axes are known.
    pub fn with_level(
        self,
        model: Option<&str>,
        eq_size: (u32, u32),
        imu_up: [f64; 3],
    ) -> DualFisheye {
        let level =
            camera_for_level(model, eq_size).and_then(|camera| sensor_level(camera, imu_up));
        DualFisheye { level, ..self }
    }

    /// Whether the camera's sensor axes are known for levelling.
    pub fn can_level(model: Option<&str>, eq_size: (u32, u32)) -> bool {
        camera_for_level(model, eq_size).is_some()
    }
}

fn sensor_level(camera: &Camera, up: [f64; 3]) -> Option<Rotation> {
    level_rotation(to_view(&camera.axes, up))
}

/// `v` (sensor axes) in the frame of the 360 view.
fn to_view(m: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    m.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

fn determinant(m: &[[f64; 3]; 3]) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

/// The conversion of a camera's motion samples into the frame of the 360 view, ready for
/// [`horizon::fuse`]: accelerometer and gyroscope turned by the camera's axis table, the gyroscope
/// scaled from counts using the metadata's full scale for 16-bit records. Doubles are already
/// in radians per second. The camera must have a proven gyroscope and
/// the record must be either 16-bit with a known gyroscope range or doubles.
///
/// The view frame (x right, y up, z forward) is left-handed while the sensors are right-handed, so
/// every table is a reflection; a rotation rate is an axial vector and takes the reflection's
/// determinant as an extra sign, which keeps `da/dt = -w x a` true in view components.
pub fn motion_in_view(
    model: Option<&str>,
    eq_size: (u32, u32),
    format: insta360::MotionFormat,
) -> Option<impl FnMut(insta360::RawMotion) -> horizon::ImuSample> {
    let camera = camera_for_level(model, eq_size).filter(|camera| camera.gyro)?;
    motion_for_camera(camera, format)
}

fn motion_for_camera(
    entry: &Camera,
    format: insta360::MotionFormat,
) -> Option<impl FnMut(insta360::RawMotion) -> horizon::ImuSample + '_> {
    let k = if format.sixteen_bit {
        gyro_scale(&entry.axes, format.gyro_range?)
    } else {
        determinant(&entry.axes).signum()
    };
    Some(move |raw| sample_in_view(&entry.axes, k, &IDENTITY, &raw))
}

/// Radians per second of one gyroscope count at full scale `range` (degrees per second), with the
/// sign of the axis table's reflection.
fn gyro_scale(axes: &[[f64; 3]; 3], range: f64) -> f64 {
    (range / 32768.0).to_radians() * determinant(axes).signum()
}

/// One sample in the view frame, the gyroscope's sensor axes first rearranged by `gyro_axes` (the
/// identity in use; the other signed permutations for the fit that proves it).
fn sample_in_view(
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
    let camera = level_camera(info.trailer.as_ref()?)?;
    fused_track(trailer_file(&source, &info.layout), camera, cancelled)
}

fn fused_track(
    path: &Path,
    camera: &Camera,
    cancelled: &dyn Fn() -> bool,
) -> Option<horizon::UpTrack> {
    if !camera.gyro {
        return None;
    }
    let samples =
        insta360::read_motion(path, cancelled, |format| motion_for_camera(camera, format))?;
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
