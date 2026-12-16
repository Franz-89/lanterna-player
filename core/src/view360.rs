//! 360 degree rendering: the view state, its limits and the GPU shader that draws it.
//!
//! The picture is drawn by `shaders/equirect.glsl`, an mpv/libplacebo user shader (hook `MAIN`) that
//! maps the equirectangular frame to a perspective view of the size of the output. It never touches
//! the CPU and works with hardware decoding. Its parameters are `DYNAMIC`, so moving the view only
//! rewrites mpv's `glsl-shader-opts` (no recompilation, no new frame needed from the caller).
//!
//! While a 360 video plays, the output is stretched to the window (`keepaspect=no`, zoom and pan
//! reset) because the shader reads the real window shape from `target_size` and draws square pixels
//! itself; the previous values are restored when the mode ends. Thumbnails (a separate headless mpv)
//! keep showing the flat equirectangular frame.

use std::path::{Path, PathBuf};

use crate::error::Result;
use crate::projection::{Projection, StereoLayout};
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

/// Value of mpv's `glsl-shader-opts` for a view of `p`.
pub(crate) fn shader_opts(v: &ViewState, p: &Projection) -> String {
    let stereo = match p.stereo {
        StereoLayout::Mono => 0,
        StereoLayout::TopBottom => 1,
        StereoLayout::LeftRight => 2,
    };
    format!(
        "eq_yaw={:.4},eq_pitch={:.4},eq_roll={:.4},eq_fov={:.4},eq_stereo={stereo},eq_cov_h={:.4},eq_cov_v={:.4}",
        v.yaw, v.pitch, v.roll, v.fov, p.coverage_h, p.coverage_v
    )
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
        let o = shader_opts(&ViewState { yaw: 12.5, ..ViewState::default() }, &p);
        assert!(o.contains("eq_yaw=12.5000") && o.contains("eq_stereo=1") && o.contains("eq_cov_h=180.0000"));
        // every PARAM declared by the shader is set (names must stay in step)
        for line in SHADER_SOURCE.lines().filter_map(|l| l.strip_prefix("//!PARAM ")) {
            assert!(o.contains(&format!("{}=", line.trim())), "missing {line}");
        }
    }
}
