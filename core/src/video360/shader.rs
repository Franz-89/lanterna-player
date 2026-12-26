//! The GLSL of the 360 projection, one text assembled per target.
//!
//! `shaders/sphere.glsl` holds the maths (view rays, equirectangular, dual fisheye and cubemap
//! lookups, levelling, filtering) written against a fixed set of names. Each target puts a small
//! header in front of it and an entry point behind it:
//!
//! - [`MPV`]: an mpv/libplacebo user shader (Windows, and the fallback where mpv draws the picture
//!   itself). The names are macros over the shader's `//!PARAM` options and the frame.
//! - [`GL`], [`GL_WITH_FLIP`] and [`GLES_WITH_FLIP`]: a fragment shader for the sphere pass of an app
//!   that draws the flat picture into a texture and projects it itself (macOS, Linux). The apps own
//!   the program, the uniform upload and the draw; the uniforms are declared by the header under
//!   the names the text documents. [`GL`] is desktop GL 3.2 core (GLSL 150), [`GLES_WITH_FLIP`] is
//!   GLES 3.0; the `WITH_FLIP` ones take a `uFlip` uniform for a target whose rows run either way
//!   (a flag on the one that never needs it would add a select to every pixel).
//!
//! [`SphereUniforms`] holds the values the host passes and mpv's options take from a projection.
//!
//! The vertex shader is not here: it is three lines that draw one triangle over the target.

use super::gopro::EacLayout;
use super::projection::{
    DualFisheye, FisheyeLens, Projection, ProjectionKind, Rotation, StereoLayout,
};
use super::view360::{ViewState, offset_of};

/// The mpv user shader.
pub const MPV: &str = concat!(
    include_str!("../../shaders/sphere-mpv-head.glsl"),
    include_str!("../../shaders/sphere.glsl"),
    include_str!("../../shaders/sphere-mpv-tail.glsl"),
);

/// The fragment shader for a desktop OpenGL 3.2 core context. The first row of the target is the
/// bottom one, as framebuffers have it.
pub const GL: &str = concat!(
    "#version 150\n",
    include_str!("../../shaders/sphere-host-head.glsl"),
    include_str!("../../shaders/sphere.glsl"),
    include_str!("../../shaders/sphere-host-tail.glsl"),
);

/// [`GL`] with the `uFlip` uniform: 1 when the first row of the target is the top one.
pub const GL_WITH_FLIP: &str = concat!(
    "#version 150\n",
    include_str!("../../shaders/sphere-host-head.glsl"),
    include_str!("../../shaders/sphere-host-flip-head.glsl"),
    include_str!("../../shaders/sphere.glsl"),
    include_str!("../../shaders/sphere-host-flip-tail.glsl"),
);

/// [`GL_WITH_FLIP`] for an OpenGL ES 3.0 context.
pub const GLES_WITH_FLIP: &str = concat!(
    "#version 300 es\nprecision highp float;\nprecision highp int;\nprecision highp sampler2D;\n",
    include_str!("../../shaders/sphere-host-head.glsl"),
    include_str!("../../shaders/sphere-host-flip-head.glsl"),
    include_str!("../../shaders/sphere.glsl"),
    include_str!("../../shaders/sphere-host-flip-tail.glsl"),
);

/// What the sphere shader of a host pass takes for one picture and one view, in the units the
/// shader's names use (degrees for angles). [`shader_opts`](super::view360::shader_opts) writes the
/// same values as mpv options, so the Windows user shader and the host passes of macOS and Linux
/// cannot read a projection differently.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SphereUniforms {
    pub view: ViewState,
    /// Coverage of the picture on the sphere, horizontal and vertical, degrees.
    pub cov: (f64, f64),
    /// Where the middle of the picture lies on the sphere, (right, up) degrees; 0 unless the
    /// picture is equirectangular.
    pub offset: (f64, f64),
    /// 0 mono (or the host shows one eye), 1 top-bottom, 2 left-right.
    pub stereo: i32,
    /// 0 equirectangular, 1 dual fisheye, 2 cubemap.
    pub mode: i32,
    /// Always set: the nominal lenses when the picture is not a dual fisheye.
    pub lenses: [FisheyeLens; 2],
    /// Cubemap layout: face core, margin, overlap and strip height in pixels.
    pub eac: [f64; 4],
    /// Levelling rotation, every entry within -1..=1 (the identity when off).
    pub level: Rotation,
}

impl SphereUniforms {
    /// The values for `view` of `p` with the levelling `level`. `first_eye_only` says that the
    /// host's picture already is one eye (mpv cropped it), so the shader must not crop again.
    pub fn new(view: &ViewState, p: &Projection, level: Rotation, first_eye_only: bool) -> Self {
        let stereo = match p.stereo {
            _ if first_eye_only => 0,
            StereoLayout::Mono => 0,
            StereoLayout::TopBottom => 1,
            StereoLayout::LeftRight => 2,
        };
        let dual = p.kind == ProjectionKind::DualFisheye;
        let lenses = p
            .lenses
            .filter(|_| dual)
            .unwrap_or_else(|| DualFisheye::nominal(200.0))
            .lenses;
        let mode = match p.kind {
            ProjectionKind::DualFisheye => 1,
            ProjectionKind::Eac => 2,
            _ => 0,
        };
        let eac = p.eac.unwrap_or_else(EacLayout::max_5k);
        Self {
            view: *view,
            cov: (p.coverage_h, p.coverage_v),
            offset: (
                offset_of(p, p.center_h, 180.0),
                offset_of(p, p.center_v, 90.0),
            ),
            stereo,
            mode,
            lenses,
            eac: [
                f64::from(eac.core),
                f64::from(eac.margin),
                f64::from(eac.overlap),
                f64::from(eac.height),
            ],
            level: level.map(|row| row.map(|x| x.clamp(-1.0, 1.0))),
        }
    }
}

#[cfg(test)]
mod tests;
