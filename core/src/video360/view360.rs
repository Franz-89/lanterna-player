//! 360 degree rendering: the view state, its limits and the GPU shader that draws it.
//!
//! The picture is drawn by the mpv target of [`super::shader`] (installed as `equirect.glsl`), an mpv/libplacebo user shader (hook `MAIN`) that
//! maps the equirectangular frame (or, in its `eq_mode` 1, a dual-fisheye frame: two lens circles side
//! by side, see [`crate::video360::projection::DualFisheye`]) to a perspective view of the size of the output. It never touches
//! the CPU and works with hardware decoding. Its parameters are `DYNAMIC`, so moving the view only
//! rewrites mpv's `glsl-shader-opts` (no recompilation, no new frame needed from the caller).
//!
//! While a 360 video plays, the output is stretched to the window (`keepaspect=no`, zoom and pan
//! reset) because the shader reads the real window shape from `target_size` and draws square pixels
//! itself; the previous values are restored when the mode ends. Thumbnails (a separate headless mpv)
//! keep showing the flat equirectangular frame.

use std::path::{Path, PathBuf};

use crate::common::util::write_atomic;
use crate::error::Result;
use crate::video360::projection::{
    DualFisheye, IDENTITY, Projection, ProjectionKind, Rotation, StereoLayout,
};

/// Narrowest horizontal field of view, degrees (most zoomed in).
pub const FOV_MIN: f64 = 25.0;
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
        ViewState {
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            fov: FOV_DEFAULT,
        }
    }
}

impl ViewState {
    /// The view a video starts with: the direction from its metadata, the default field of view.
    pub fn initial(p: &Projection) -> ViewState {
        ViewState {
            yaw: wrap_yaw(p.yaw),
            pitch: p.pitch.clamp(-PITCH_LIMIT, PITCH_LIMIT),
            roll: p.roll.clamp(-180.0, 180.0),
            fov: FOV_DEFAULT,
        }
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

/// The rotation that levels a picture of `p` before the view turns, while `level` is on: the
/// camera's levelling of a dual-fisheye picture, or the pose of an equirectangular one, when the
/// picture carries one; else `None` (nothing to turn).
pub fn level_rotation(p: &Projection, level: bool) -> Option<Rotation> {
    if !level {
        return None;
    }
    match p.kind {
        ProjectionKind::DualFisheye => p.lenses.and_then(|l| l.level),
        ProjectionKind::Equirectangular => p.level,
        _ => None,
    }
}

/// Value of mpv's `glsl-shader-opts` for a view of `p`. With `level` a dual-fisheye picture is
/// levelled by the camera's motion data ([`crate::video360::projection::DualFisheye::level`]) and an
/// equirectangular one by its pose ([`Projection::level`]) before the view turns; every other
/// picture ignores it (the levelling parameters stay the identity). The place of the picture on the
/// sphere (`eq_off_h`, `eq_off_v`) is written for every picture, 0 when it has none.
pub(crate) fn shader_opts(v: &ViewState, p: &Projection, level: bool) -> String {
    let stereo = match p.stereo {
        StereoLayout::Mono => 0,
        StereoLayout::TopBottom => 1,
        StereoLayout::LeftRight => 2,
    };
    let mut opts = format!(
        "eq_yaw={:.4},eq_pitch={:.4},eq_roll={:.4},eq_fov={:.4},eq_stereo={stereo},eq_cov_h={:.4},eq_cov_v={:.4},eq_off_h={:.4},eq_off_v={:.4}",
        v.yaw,
        v.pitch,
        v.roll,
        v.fov,
        p.coverage_h,
        p.coverage_v,
        offset_of(p, p.center_h, 180.0),
        offset_of(p, p.center_v, 90.0)
    );
    // The dual-fisheye parameters are always set (the nominal lenses in mode 0), so switching between
    // files never leaves stale values in mpv.
    let dual = p.kind == ProjectionKind::DualFisheye;
    let lenses = p
        .lenses
        .filter(|_| dual)
        .unwrap_or_else(|| DualFisheye::nominal(200.0));
    let mode = match p.kind {
        ProjectionKind::DualFisheye => 1,
        ProjectionKind::Eac => 2,
        _ => 0,
    };
    opts.push_str(&format!(",eq_mode={mode}"));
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

/// The centre of the picture as the shader takes it: only an equirectangular picture is placed on
/// the sphere (a dual fisheye or a cubemap covers it by itself), within `limit` degrees.
fn offset_of(p: &Projection, centre: f64, limit: f64) -> f64 {
    if p.kind == ProjectionKind::Equirectangular && centre.is_finite() {
        centre.clamp(-limit, limit)
    } else {
        0.0
    }
}

/// The mpv user shader, built into the crate.
pub(crate) const SHADER_SOURCE: &str = super::shader::MPV;

/// Writes the shader under `<data_dir>/shaders` (only when missing or different) and returns the
/// path in the form mpv takes (forward slashes).
pub(crate) fn install_shader(data_dir: &Path) -> Result<String> {
    let path = shader_file(data_dir);
    if std::fs::read_to_string(&path).map_or(true, |on_disk| on_disk != SHADER_SOURCE) {
        write_atomic(&path, SHADER_SOURCE.as_bytes())?;
    }
    Ok(shader_arg(&path))
}

/// [`install_shader`] for the player's start: when the file cannot be written (a read-only data
/// folder, another instance holding the file open) it logs a warning and returns the path anyway.
/// Only the Windows 360 view reads the file, so everything else must keep playing; there mpv
/// reports the missing shader when 360 is switched on.
pub(crate) fn install_shader_or_path(data_dir: &Path) -> String {
    install_shader(data_dir).unwrap_or_else(|e| {
        log::warn!("360 shader not installed ({e}); 360 view may be unavailable");
        shader_arg(&shader_file(data_dir))
    })
}

fn shader_file(data_dir: &Path) -> PathBuf {
    data_dir.join("shaders").join("equirect.glsl")
}

fn shader_arg(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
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
mod tests;
