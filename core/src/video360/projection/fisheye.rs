//! Camera quirks and the dual-fisheye lens geometry.

use super::*;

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
    CameraQuirk {
        model: "onex2",
        eq_size: (6080, 3040),
        half_fov: Some(91.0),
        roll: 0.0,
    },
    CameraQuirk {
        model: "oners",
        eq_size: (6528, 3264),
        half_fov: None,
        roll: 90.0,
    },
];

/// Half field of view of the lenses when nothing says otherwise.
const DEFAULT_HALF_FOV: f64 = 95.0;

/// The quirk of the camera `model` whose calibration space is `eq_size`. The size alone decides when
/// the trailer has no model name; a named camera needs to be the one the quirk is for.
fn camera_quirk(model: Option<&str>, eq_size: (u32, u32)) -> Option<&'static CameraQuirk> {
    let wanted: Option<String> = model
        .map(|m| {
            m.chars()
                .filter(char::is_ascii_alphanumeric)
                .map(|c| c.to_ascii_lowercase())
                .collect::<String>()
        })
        .filter(|m| !m.is_empty());
    CAMERA_QUIRKS
        .iter()
        .find(|q| q.eq_size == eq_size && wanted.as_deref().is_none_or(|m| m.contains(q.model)))
}

impl DualFisheye {
    /// A camera without calibration: both circles centred in their half and filling its height,
    /// `fov` degrees across, lens 2 looking backward, nothing rotated.
    pub fn nominal(fov: f64) -> DualFisheye {
        let half_fov = if fov.is_finite() {
            (fov * 0.5).clamp(60.0, 140.0)
        } else {
            100.0
        };
        let lens = |u: f64, yaw: f64| FisheyeLens {
            u,
            v: 0.5,
            radius: 0.5,
            yaw,
            pitch: 0.0,
            roll: 0.0,
            half_fov,
            k: [0.0; 5],
        };
        DualFisheye {
            lenses: [lens(0.25, 0.0), lens(0.75, 180.0)],
            level: None,
        }
    }

    /// The same geometry levelled by the camera's up direction `imu_up`, given in the frame of its
    /// motion sensor (see [`insta360::read_up`]); unchanged (no level) when the axes of the sensor of
    /// `model` with calibration space `eq_size` are not known.
    pub fn with_level(
        self,
        model: Option<&str>,
        eq_size: (u32, u32),
        imu_up: [f64; 3],
    ) -> DualFisheye {
        let level = imu_axes(model, eq_size).and_then(|m| {
            level_rotation(
                m.map(|row| row[0] * imu_up[0] + row[1] * imu_up[1] + row[2] * imu_up[2]),
            )
        });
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
            let Some(half_fov) = l.usable_half_fov() else {
                return nominal;
            };
            let (cx, cy, radius) = (
                l.cx / l.width,
                l.cy / l.height,
                l.fx * half_fov.to_radians() / l.height,
            );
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
