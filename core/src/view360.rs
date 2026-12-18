//! 360 degree rendering: the view state, its limits and the GPU shader that draws it.
//!
//! The picture is drawn by `shaders/equirect.glsl`, an mpv/libplacebo user shader (hook `MAIN`) that
//! maps the equirectangular frame (or, in its `eq_mode` 1, a dual-fisheye frame: two lens circles side
//! by side, see [`crate::projection::DualFisheye`]) to a perspective view of the size of the output. It never touches
//! the CPU and works with hardware decoding. Its parameters are `DYNAMIC`, so moving the view only
//! rewrites mpv's `glsl-shader-opts` (no recompilation, no new frame needed from the caller).
//!
//! While a 360 video plays, the output is stretched to the window (`keepaspect=no`, zoom and pan
//! reset) because the shader reads the real window shape from `target_size` and draws square pixels
//! itself; the previous values are restored when the mode ends. Thumbnails (a separate headless mpv)
//! keep showing the flat equirectangular frame.

use std::path::{Path, PathBuf};

use crate::error::Result;
use crate::projection::{DualFisheye, IDENTITY, Projection, ProjectionKind, Rotation, StereoLayout};
use crate::util::write_atomic;

/// Narrowest horizontal field of view, degrees (most zoomed in).
pub const FOV_MIN: f64 = 30.0;
/// Widest horizontal field of view, degrees.
pub const FOV_MAX: f64 = 120.0;
/// Field of view a 360 video starts with, degrees.
pub const FOV_DEFAULT: f64 = 90.0;
/// Largest look-up / look-down angle, degrees.
pub const PITCH_LIMIT: f64 = 90.0;

/// Where the 360 view is looking. Angles are degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewState {
    /// Direction to the right (+); always in (-180, 180].
    pub yaw: f64,
    /// Direction up (+), -90..=90.
    pub pitch: f64,
    /// Horizon tilt, -180..=180 (comes from the metadata; the setters keep it).
    pub roll: f64,
    /// Horizontal field of view, [`FOV_MIN`]..=[`FOV_MAX`].
    pub fov: f64,
}

impl Default for ViewState {
    fn default() -> ViewState {
        ViewState { yaw: 0.0, pitch: 0.0, roll: 0.0, fov: FOV_DEFAULT }
    }
}

impl ViewState {
    /// The view a video starts with: the direction from its metadata, the default field of view.
    pub fn initial(p: &Projection) -> ViewState {
        ViewState { yaw: wrap_yaw(p.yaw), pitch: p.pitch.clamp(-PITCH_LIMIT, PITCH_LIMIT), roll: p.roll.clamp(-180.0, 180.0), fov: FOV_DEFAULT }
    }

    /// The same view with every value inside its limits.
    pub fn clamped(self) -> ViewState {
        ViewState {
            yaw: wrap_yaw(self.yaw),
            pitch: self.pitch.clamp(-PITCH_LIMIT, PITCH_LIMIT),
            roll: self.roll.clamp(-180.0, 180.0),
            fov: self.fov.clamp(FOV_MIN, FOV_MAX),
        }
    }
}

/// Wraps an angle into (-180, 180].
pub fn wrap_yaw(yaw: f64) -> f64 {
    let y = yaw.rem_euclid(360.0);
    if y > 180.0 { y - 360.0 } else { y }
}

/// The rotation that levels a picture of `p` before the view turns: the camera's levelling of a
/// dual-fisheye picture that carries one while `level` is on, else `None` (nothing to turn).
pub fn level_rotation(p: &Projection, level: bool) -> Option<Rotation> {
    p.lenses.filter(|_| level && p.kind == ProjectionKind::DualFisheye).and_then(|l| l.level)
}

/// Value of mpv's `glsl-shader-opts` for a view of `p`. With `level` a dual-fisheye picture is
/// levelled by the camera's motion data ([`crate::projection::DualFisheye::level`]) before the view
/// turns; every other picture ignores it (the levelling parameters stay the identity).
pub(crate) fn shader_opts(v: &ViewState, p: &Projection, level: bool) -> String {
    let stereo = match p.stereo {
        StereoLayout::Mono => 0,
        StereoLayout::TopBottom => 1,
        StereoLayout::LeftRight => 2,
    };
    let mut opts = format!(
        "eq_yaw={:.4},eq_pitch={:.4},eq_roll={:.4},eq_fov={:.4},eq_stereo={stereo},eq_cov_h={:.4},eq_cov_v={:.4}",
        v.yaw, v.pitch, v.roll, v.fov, p.coverage_h, p.coverage_v
    );
    // The dual-fisheye parameters are always set (the nominal lenses in mode 0), so switching between
    // files never leaves stale values in mpv.
    let dual = p.kind == ProjectionKind::DualFisheye;
    let lenses = p.lenses.filter(|_| dual).unwrap_or_else(|| DualFisheye::nominal(200.0));
    opts.push_str(&format!(",eq_mode={}", u8::from(dual)));
    for (i, l) in lenses.lenses.iter().enumerate() {
        let n = i + 1;
        opts.push_str(&format!(
            ",eq_l{n}_u={:.6},eq_l{n}_v={:.6},eq_l{n}_r={:.6},eq_l{n}_yaw={:.4},eq_l{n}_pitch={:.4},eq_l{n}_roll={:.4},eq_l{n}_hfov={:.4}",
            l.u, l.v, l.radius, l.yaw, l.pitch, l.roll, l.half_fov
        ));
        for (j, k) in l.k.iter().enumerate() {
            opts.push_str(&format!(",eq_l{n}_k{}={k:.10}", j + 1));
        }
    }
    let rotation = level_rotation(p, level).unwrap_or(IDENTITY);
    for (i, row) in rotation.iter().enumerate() {
        for (j, x) in row.iter().enumerate() {
            opts.push_str(&format!(",eq_lv_{i}{j}={:.6}", x.clamp(-1.0, 1.0)));
        }
    }
    opts
}

/// The shader, built into the crate.
pub(crate) const SHADER_SOURCE: &str = include_str!("../shaders/equirect.glsl");

/// Writes the shader under `<data_dir>/shaders` (only when missing or different) and returns the
/// path in the form mpv takes (forward slashes).
pub(crate) fn install_shader(data_dir: &Path) -> Result<String> {
    let path: PathBuf = data_dir.join("shaders").join("equirect.glsl");
    if std::fs::read_to_string(&path).map_or(true, |on_disk| on_disk != SHADER_SOURCE) {
        write_atomic(&path, SHADER_SOURCE.as_bytes())?;
    }
    Ok(path.to_string_lossy().replace('\\', "/"))
}

/// mpv options the 360 mode overrides: `(name, value while in 360 mode)`.
pub(crate) const FORCED_OPTIONS: [(&str, &str); 5] = [
    ("keepaspect", "no"),
    ("panscan", "0"),
    ("video-zoom", "0"),
    ("video-pan-x", "0"),
    ("video-pan-y", "0"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projection::ProjectionOverride;

    #[test]
    fn yaw_wraps_into_half_open_range() {
        assert_eq!(wrap_yaw(0.0), 0.0);
        assert_eq!(wrap_yaw(180.0), 180.0);
        assert_eq!(wrap_yaw(-180.0), 180.0);
        assert_eq!(wrap_yaw(190.0), -170.0);
        assert_eq!(wrap_yaw(-190.0), 170.0);
        assert_eq!(wrap_yaw(720.0 + 10.0), 10.0);
        assert!((wrap_yaw(-1e6) - wrap_yaw(-1e6 + 360.0)).abs() < 1e-6);
    }

    #[test]
    fn clamping_limits_every_field() {
        let v = ViewState { yaw: 400.0, pitch: 120.0, roll: -300.0, fov: 5.0 }.clamped();
        assert_eq!((v.yaw, v.pitch, v.roll, v.fov), (40.0, 90.0, -180.0, FOV_MIN));
        assert_eq!(ViewState { fov: 500.0, ..ViewState::default() }.clamped().fov, FOV_MAX);
    }

    #[test]
    fn initial_view_follows_metadata() {
        let mut p = ProjectionOverride::Equirectangular { stereo: StereoLayout::Mono }.to_projection();
        p.yaw = 270.0;
        p.pitch = -100.0;
        let v = ViewState::initial(&p);
        assert_eq!((v.yaw, v.pitch, v.fov), (-90.0, -90.0, FOV_DEFAULT));
    }

    #[test]
    fn shader_opts_lists_every_parameter_of_the_shader() {
        let p = ProjectionOverride::Equirectangular180 { stereo: StereoLayout::TopBottom }.to_projection();
        let o = shader_opts(&ViewState { yaw: 12.5, ..ViewState::default() }, &p, true);
        assert!(o.contains("eq_yaw=12.5000") && o.contains("eq_stereo=1") && o.contains("eq_cov_h=180.0000"));
        // every PARAM declared by the shader is set (names must stay in step)
        for line in SHADER_SOURCE.lines().filter_map(|l| l.strip_prefix("//!PARAM ")) {
            assert!(o.contains(&format!("{}=", line.trim())), "missing {line}");
        }
        assert!(o.contains("eq_mode=0"));
    }

    #[test]
    fn shader_opts_of_a_dual_fisheye_lists_every_parameter_and_the_lenses() {
        let mut lenses = DualFisheye::nominal(190.0);
        lenses.lenses[1].roll = -12.5;
        let p = crate::projection::Projection::dual_fisheye(lenses);
        let o = shader_opts(&ViewState::initial(&p), &p, true);
        assert!(o.contains("eq_mode=1") && o.contains("eq_yaw=0.0000"), "{o}");
        assert!(o.contains("eq_l1_u=0.250000") && o.contains("eq_l2_u=0.750000") && o.contains("eq_l2_yaw=180.0000"), "{o}");
        assert!(o.contains("eq_l1_hfov=95.0000") && o.contains("eq_l2_roll=-12.5000"), "{o}");
        // Lenses without a polynomial are equidistant.
        assert!(o.contains("eq_l1_k1=0.0000000000") && o.contains("eq_l2_k5=0.0000000000"), "{o}");
        for line in SHADER_SOURCE.lines().filter_map(|l| l.strip_prefix("//!PARAM ")) {
            assert!(o.contains(&format!("{}=", line.trim())), "missing {line}");
        }
        // Every value lies inside the range the shader declares (mpv rejects the whole option otherwise).
        let decl: Vec<&str> = SHADER_SOURCE.lines().collect();
        for (i, line) in decl.iter().enumerate() {
            let Some(name) = line.strip_prefix("//!PARAM ") else { continue };
            let bound = |key: &str| -> f64 {
                decl[i..].iter().find_map(|l| l.strip_prefix(key)).expect("bound").trim().parse().expect("number")
            };
            let value: f64 = o
                .split(',')
                .find_map(|kv| kv.strip_prefix(&format!("{}=", name.trim())))
                .expect("value")
                .parse()
                .expect("number");
            assert!(value >= bound("//!MINIMUM ") && value <= bound("//!MAXIMUM "), "{name}={value}");
        }
    }

    fn lv(o: &str) -> Vec<f64> {
        (0..3)
            .flat_map(|i| (0..3).map(move |j| (i, j)))
            .map(|(i, j)| o.split(',').find_map(|kv| kv.strip_prefix(&format!("eq_lv_{i}{j}="))).expect("param").parse().expect("number"))
            .collect()
    }

    const IDENTITY_ROWS: [f64; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

    #[test]
    fn a_levelled_dual_fisheye_sends_its_rotation_only_while_levelling_is_on() {
        let lenses = DualFisheye::nominal(190.0).with_level(Some("Insta360 X5"), (10752, 5376), [-0.93, 0.17, 0.32]);
        let rot = lenses.level.expect("level");
        let p = crate::projection::Projection::dual_fisheye(lenses);
        let v = ViewState::initial(&p);
        let on = lv(&shader_opts(&v, &p, true));
        assert!(on.iter().zip(rot.iter().flatten()).all(|(a, b)| (a - b).abs() < 1e-6), "{on:?}");
        assert_ne!(on, IDENTITY_ROWS);
        assert_eq!(lv(&shader_opts(&v, &p, false)), IDENTITY_ROWS);
        // Without motion data the rotation stays the identity.
        let plain = crate::projection::Projection::dual_fisheye(DualFisheye::nominal(190.0));
        assert_eq!(lv(&shader_opts(&v, &plain, true)), IDENTITY_ROWS);
    }

    #[test]
    fn equirectangular_videos_are_untouched_by_the_levelling() {
        // The options are the same with levelling on or off, the rotation the identity...
        let p = ProjectionOverride::Equirectangular { stereo: StereoLayout::Mono }.to_projection();
        let v = ViewState { yaw: 30.0, pitch: -10.0, ..ViewState::default() };
        assert_eq!(shader_opts(&v, &p, true), shader_opts(&v, &p, false));
        assert_eq!(lv(&shader_opts(&v, &p, true)), IDENTITY_ROWS);
        // ...even for a projection that carries a level, once it is not a dual fisheye.
        let lenses = DualFisheye::nominal(190.0).with_level(Some("Insta360 X5"), (1, 1), [-0.5, 0.5, 0.5]);
        let mut q = crate::projection::Projection::dual_fisheye(lenses);
        q.kind = crate::projection::ProjectionKind::Equirectangular;
        assert_eq!(lv(&shader_opts(&v, &q, true)), IDENTITY_ROWS);
        // ...and the equirectangular path of the shader never reads it.
        let mode0 = SHADER_SOURCE.split("vec4 hook() {").nth(1).expect("hook");
        assert!(!mode0.contains("level(") && !mode0.contains("eq_lv_"));
        let level_calls: Vec<_> = SHADER_SOURCE.match_indices("level(").collect();
        assert!(level_calls.len() >= 3, "definition and the dual-fisheye calls");
    }

}
