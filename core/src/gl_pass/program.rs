//! Compiling and linking the programs of the passes.

use glow::HasContext;

/// One triangle over the whole target: `gl_VertexID` 0, 1, 2 are the corners (-1, -1), (3, -1) and
/// (-1, 3) of clip space.
const VERTEX_BODY: &str = "
void main() {
    vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
";

/// The vertex shader for desktop GL 3.2 core, or for GLES 3.0 when `es`.
pub(super) fn vertex_source(es: bool) -> String {
    let version = if es {
        "#version 300 es\nprecision highp float;\nprecision highp int;\nprecision highp sampler2D;\n"
    } else {
        "#version 150\n"
    };
    format!("{version}{VERTEX_BODY}")
}

/// Compiles and links a program; `what` names it in the error.
///
/// # Safety
/// The context must be current.
pub(super) unsafe fn link(
    gl: &glow::Context,
    what: &str,
    vertex: &str,
    fragment: &str,
) -> Result<glow::Program, String> {
    // SAFETY: the caller promises a current context; the objects are created and owned here.
    unsafe {
        let program = gl.create_program()?;
        let mut shaders = Vec::new();
        let mut result = Ok(());
        for (kind, source) in [
            (glow::VERTEX_SHADER, vertex),
            (glow::FRAGMENT_SHADER, fragment),
        ] {
            let compiled = gl.create_shader(kind).and_then(|s| {
                gl.shader_source(s, source);
                gl.compile_shader(s);
                if gl.get_shader_compile_status(s) {
                    Ok(s)
                } else {
                    let log = gl.get_shader_info_log(s);
                    gl.delete_shader(s);
                    Err(format!(
                        "the {what} shader does not compile: {}",
                        log.trim()
                    ))
                }
            });
            match compiled {
                Ok(s) => {
                    gl.attach_shader(program, s);
                    shaders.push(s);
                }
                Err(e) => {
                    result = Err(e);
                    break;
                }
            }
        }
        if result.is_ok() {
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                result = Err(format!(
                    "the {what} shader does not link: {}",
                    gl.get_program_info_log(program).trim()
                ));
            }
        }
        for s in shaders {
            gl.detach_shader(program, s);
            gl.delete_shader(s);
        }
        if let Err(e) = result {
            gl.delete_program(program);
            return Err(e);
        }
        Ok(program)
    }
}

/// Checks that the context is OpenGL 3.2 or later, or OpenGL ES 3.0 or later, and that the
/// functions the passes call exist in `get_proc`'s answers.
pub(super) fn check_context(
    gl: &glow::Context,
    mut get_proc: impl FnMut(&str) -> *const std::ffi::c_void,
) -> Result<bool, String> {
    for name in [
        "glGenVertexArrays",
        "glGenFramebuffers",
        "glFramebufferTexture2D",
        "glGetUniformLocation",
    ] {
        if get_proc(name).is_null() {
            return Err(format!("the OpenGL function {name} is missing"));
        }
    }
    let version = gl.version();
    let es = version.is_embedded;
    let supported = if es {
        version.major >= 3
    } else {
        (version.major, version.minor) >= (3, 2)
    };
    if supported {
        Ok(es)
    } else {
        Err(format!(
            "OpenGL {}{}.{} is too old: the passes need OpenGL 3.2 or OpenGL ES 3.0",
            if es { "ES " } else { "" },
            version.major,
            version.minor
        ))
    }
}
