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
//! The vertex shader is not here: it is three lines that draw one triangle over the target.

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

#[cfg(test)]
mod tests;
