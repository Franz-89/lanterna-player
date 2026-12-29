//! Dual-fisheye lens geometry.

use super::*;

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

    /// The geometry described by an Insta360 calibration string (calibration lens 0 = lens 1, left).
    ///
    /// Meaning of the numbers, found on real ONE X2, ONE RS 1-inch, X3 and X5 footage (the format is not
    /// documented):
    /// - per lens `radius, cx, cy` in a sensor space where each lens image is `eq_height` square and lens
    ///   1 sits `eq_height` to the right (see [`insta360::LensCalibration`]); the encoded lens images
    ///   are these images scaled, not rotated or mirrored, so the values are just normalised here. The
    ///   frame size does not matter: everything is a fraction of the lens side.
    /// - the radius is the image of the ray at the resolved half field of view (equidistant model).
    /// - the third angle `a3` turns the picture about the lens axis: the lens roll is `a3 - 90` for
    ///   both lenses (X3/X5 store `a3` near 90 with upright circles; the ONE X2 stores -178 / 0 and
    ///   its circles are turned by 90 degrees, which this rule undoes: horizon level with the camera
    ///   upright, checked against its accelerometer). Extra roll is measured about the forward axis.
    /// - the first two angles (at most about 2 degrees) are small tilt corrections whose axes could
    ///   not be pinned down; none of the plausible readings made the seams visibly better, so they
    ///   are not used.
    ///
    /// Out-of-range values (a damaged string) fall back to the nominal geometry for that lens.
    pub fn from_calibration(
        cal: &insta360::Calibration,
        half_fov: f64,
        extra_roll: f64,
    ) -> DualFisheye {
        let side = f64::from(cal.eq_height.max(1));
        let mut out = DualFisheye::nominal(200.0);
        for (i, lens) in out.lenses.iter_mut().enumerate() {
            lens.half_fov = half_fov;
            let own = cal.in_own_image(i);
            let (cx, cy, radius) = (own.cx / side, own.cy / side, own.radius / side);
            let roll = own.angles[2] - 90.0 + if i == 0 { extra_roll } else { -extra_roll };
            let sane = (0.25..=0.75).contains(&cx)
                && (0.25..=0.75).contains(&cy)
                && (0.3..=0.7).contains(&radius)
                && roll.is_finite();
            if sane {
                *lens = FisheyeLens {
                    u: (cx + i as f64) * 0.5,
                    v: cy,
                    radius,
                    roll: wrap_degrees(roll),
                    ..*lens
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
