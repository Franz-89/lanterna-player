//! The GLSL sources of the sphere pass. The fragment shader, the projection maths, is core's
//! (`lanterna_core::video360::shader`); the vertex shader draws one triangle over the target.

use lanterna_core::video360::shader::{GL_WITH_FLIP, GLES_WITH_FLIP};

const VERTEX_BODY: &str = "
void main() {
    vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
";

const GL_VERSION: &str = "#version 150\n";

const GLES_VERSION: &str =
    "#version 300 es\nprecision highp float;\nprecision highp int;\nprecision highp sampler2D;\n";

/// The vertex shader for desktop GL 3.2 core, or for GLES 3.0 when `es`.
pub(super) fn vertex_source(es: bool) -> String {
    format!("{}{VERTEX_BODY}", if es { GLES_VERSION } else { GL_VERSION })
}

/// The fragment shader for desktop GL 3.2 core, or for GLES 3.0 when `es`.
pub(super) fn fragment_source(es: bool) -> &'static str {
    if es {
        GLES_WITH_FLIP
    } else {
        GL_WITH_FLIP
    }
}
