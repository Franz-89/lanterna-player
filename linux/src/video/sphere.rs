//! The second pass of 360 video. The libmpv OpenGL render API uses mpv's old renderer, which cannot
//! run the core's equirect user shader, so the host projects: mpv renders the flat picture into an
//! offscreen texture at the video's size, and this pass draws it into the target framebuffer through
//! a GLSL port of `core/shaders/equirect.glsl` (same ray construction, coverage, stereo and
//! filtering: Catmull-Rom when magnified, an n x n ray grid when minified; only the first eye of a
//! stereo file is shown; a dual-fisheye picture, two lens circles side by side as Insta360 cameras
//! record them, is blended from both lenses). Both video paths (GtkGLArea and offload) use it while the projection is
//! 360; flat video keeps its single pass. Every method needs the GL context of the target current.

use lanterna_core::projection::{IDENTITY, Rotation};
use lanterna_core::{DualFisheye, Player, Projection, ProjectionKind, ViewState};

use crate::gl::GlLoader;

const TEXTURE_2D: u32 = 0x0DE1;
const RGBA: u32 = 0x1908;
const RGBA8: i32 = 0x8058;
const UNSIGNED_BYTE: u32 = 0x1401;
const TEXTURE_MAG_FILTER: u32 = 0x2800;
const TEXTURE_MIN_FILTER: u32 = 0x2801;
const TEXTURE_WRAP_S: u32 = 0x2802;
const TEXTURE_WRAP_T: u32 = 0x2803;
const LINEAR: i32 = 0x2601;
const CLAMP_TO_EDGE: i32 = 0x812F;
const FRAMEBUFFER: u32 = 0x8D40;
const COLOR_ATTACHMENT0: u32 = 0x8CE0;
const FRAMEBUFFER_COMPLETE: u32 = 0x8CD5;
const VERTEX_SHADER: u32 = 0x8B31;
const FRAGMENT_SHADER: u32 = 0x8B30;
const COMPILE_STATUS: u32 = 0x8B81;
const LINK_STATUS: u32 = 0x8B82;
const INFO_LOG_LENGTH: u32 = 0x8B84;
const TEXTURE0: u32 = 0x84C0;
const TRIANGLES: u32 = 4;
const BLEND: u32 = 0x0BE2;
const DEPTH_TEST: u32 = 0x0B71;
const SCISSOR_TEST: u32 = 0x0C11;
const MAX_TEXTURE_SIZE: u32 = 0x0D33;
const VERSION: u32 = 0x1F02;

macro_rules! gl_functions {
    ($($field:ident = $name:literal : fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        /// The GL entry points the pass uses.
        struct Fns {
            $($field: unsafe extern "system" fn($($arg),*) $(-> $ret)?,)*
        }

        impl Fns {
            fn load(loader: &GlLoader) -> Option<Fns> {
                Some(Fns { $($field: loader.function($name)?,)* })
            }
        }
    };
}

gl_functions! {
    get_integerv = "glGetIntegerv": fn(u32, *mut i32);
    get_string = "glGetString": fn(u32) -> *const u8;
    viewport = "glViewport": fn(i32, i32, i32, i32);
    disable = "glDisable": fn(u32);
    create_shader = "glCreateShader": fn(u32) -> u32;
    shader_source = "glShaderSource": fn(u32, i32, *const *const std::ffi::c_char, *const i32);
    compile_shader = "glCompileShader": fn(u32);
    get_shaderiv = "glGetShaderiv": fn(u32, u32, *mut i32);
    get_shader_info_log = "glGetShaderInfoLog": fn(u32, i32, *mut i32, *mut std::ffi::c_char);
    delete_shader = "glDeleteShader": fn(u32);
    create_program = "glCreateProgram": fn() -> u32;
    attach_shader = "glAttachShader": fn(u32, u32);
    link_program = "glLinkProgram": fn(u32);
    get_programiv = "glGetProgramiv": fn(u32, u32, *mut i32);
    get_program_info_log = "glGetProgramInfoLog": fn(u32, i32, *mut i32, *mut std::ffi::c_char);
    delete_program = "glDeleteProgram": fn(u32);
    use_program = "glUseProgram": fn(u32);
    get_uniform_location = "glGetUniformLocation": fn(u32, *const std::ffi::c_char) -> i32;
    uniform1f = "glUniform1f": fn(i32, f32);
    uniform1i = "glUniform1i": fn(i32, i32);
    uniform2f = "glUniform2f": fn(i32, f32, f32);
    uniform3f = "glUniform3f": fn(i32, f32, f32, f32);
    uniform4f = "glUniform4f": fn(i32, f32, f32, f32, f32);
    gen_textures = "glGenTextures": fn(i32, *mut u32);
    delete_textures = "glDeleteTextures": fn(i32, *const u32);
    bind_texture = "glBindTexture": fn(u32, u32);
    active_texture = "glActiveTexture": fn(u32);
    tex_image_2d = "glTexImage2D": fn(u32, i32, i32, i32, i32, i32, u32, u32, *const std::ffi::c_void);
    tex_parameteri = "glTexParameteri": fn(u32, u32, i32);
    gen_framebuffers = "glGenFramebuffers": fn(i32, *mut u32);
    delete_framebuffers = "glDeleteFramebuffers": fn(i32, *const u32);
    bind_framebuffer = "glBindFramebuffer": fn(u32, u32);
    framebuffer_texture_2d = "glFramebufferTexture2D": fn(u32, u32, u32, u32, i32);
    check_framebuffer_status = "glCheckFramebufferStatus": fn(u32) -> u32;
    gen_vertex_arrays = "glGenVertexArrays": fn(i32, *mut u32);
    delete_vertex_arrays = "glDeleteVertexArrays": fn(i32, *const u32);
    bind_vertex_array = "glBindVertexArray": fn(u32);
    draw_arrays = "glDrawArrays": fn(u32, i32, i32);
}

const UNIFORMS: [&std::ffi::CStr; 23] = [
    c"uTex", c"uSize", c"uTarget", c"uYaw", c"uPitch", c"uRoll", c"uFov", c"uCovH", c"uCovV",
    c"uStereo", c"uFlip", c"uMode", c"uL1Geo", c"uL1Rot", c"uL2Geo", c"uL2Rot", c"uLv0", c"uLv1",
    c"uLv2", c"uL1Ka", c"uL1K5", c"uL2Ka", c"uL2K5",
];

/// The view, the projection and the rotation that levels the picture (the identity when it is not
/// levelled) while the video is a sphere, `None` for a flat video.
pub fn active(player: &Player) -> Option<(ViewState, Projection, Rotation)> {
    // Read together, so a new file's lenses never meet the previous file's levelling.
    let (view, projection, level) = player.sphere_view();
    projection
        .is_360()
        .then(|| (view, projection, level.unwrap_or(IDENTITY)))
}

pub struct SpherePass {
    f: Fns,
    /// The context is OpenGL ES (GLSL ES 3.00 instead of GLSL 1.50).
    es: bool,
    program: u32,
    vao: u32,
    texture: u32,
    fbo: u32,
    uniforms: [i32; UNIFORMS.len()],
    /// Size of the offscreen texture (the video's size, capped at the GL limit).
    size: (i32, i32),
    /// The pass cannot work (shader or framebuffer failed): the picture is drawn flat.
    broken: bool,
    /// The file generation the pass last saw: a new file gets one more try after a failure.
    generation: u32,
}

/// Largest side of the offscreen picture: a sphere at this size already outresolves any window.
const MAX_SIDE: i32 = 8192;

impl SpherePass {
    /// Resolves the GL entry points (the context must be current); `None` when one is missing.
    pub fn new(loader: &GlLoader) -> Option<SpherePass> {
        let f = Fns::load(loader)?;
        // SAFETY: `glGetString(GL_VERSION)` returns a NUL-terminated string owned by the driver.
        let es = unsafe {
            let v = (f.get_string)(VERSION);
            !v.is_null()
                && std::ffi::CStr::from_ptr(v.cast())
                    .to_string_lossy()
                    .contains("OpenGL ES")
        };
        Some(SpherePass {
            f,
            es,
            program: 0,
            vao: 0,
            texture: 0,
            fbo: 0,
            uniforms: [-1; UNIFORMS.len()],
            size: (0, 0),
            broken: false,
            generation: 0,
        })
    }

    pub fn is_broken(&self) -> bool {
        self.broken
    }

    /// Tells the pass which file is open: after a failure it tries again once for each new file.
    pub fn sync_generation(&mut self, generation: u32) {
        if self.generation != generation {
            self.generation = generation;
            self.broken = false;
        }
    }

    /// Frees the offscreen picture (a flat video does not need it). The context must be current.
    pub fn release_target(&mut self) {
        let f = &self.f;
        // SAFETY: the context is current; the objects are ours (zero ones are skipped).
        unsafe {
            if self.fbo != 0 {
                (f.delete_framebuffers)(1, &self.fbo);
            }
            if self.texture != 0 {
                (f.delete_textures)(1, &self.texture);
            }
        }
        self.fbo = 0;
        self.texture = 0;
        self.size = (0, 0);
    }

    /// True while the offscreen picture exists.
    pub fn has_target(&self) -> bool {
        self.texture != 0
    }

    /// The texture size for a video of `video` pixels: its size, shrunk to fit `limit`.
    fn texture_size(video: (u32, u32), limit: i32) -> (i32, i32) {
        let (w, h) = (video.0.max(1) as i32, video.1.max(1) as i32);
        let cap = limit.max(1);
        if w <= cap && h <= cap {
            return (w, h);
        }
        let k = f64::from(cap) / f64::from(w.max(h));
        (
            ((f64::from(w) * k).round() as i32).max(1),
            ((f64::from(h) * k).round() as i32).max(1),
        )
    }

    /// Draws the current frame of `player` into framebuffer `target` (`width` x `height` pixels) as
    /// the perspective view. mpv draws the flat picture into the offscreen texture first. `flip` is
    /// true for a target whose first row is the top of the picture (a dmabuf). Returns whether mpv
    /// reported a new frame.
    pub fn render(
        &mut self,
        player: &Player,
        (view, projection, level): (ViewState, Projection, Rotation),
        video: (u32, u32),
        target: i32,
        (width, height): (i32, i32),
        flip: bool,
    ) -> Result<bool, String> {
        if self.broken {
            return Err("the 360 pass is not available".into());
        }
        if self.program == 0 && !self.build() {
            self.broken = true;
            return Err("the 360 shader does not build".into());
        }
        let mut limit = 4096;
        // SAFETY: the context is current; `limit` is a valid out-parameter.
        unsafe { (self.f.get_integerv)(MAX_TEXTURE_SIZE, &mut limit) };
        let limit = limit.min(MAX_SIDE);
        let video = if video.0 == 0 || video.1 == 0 {
            (width as u32, height as u32)
        } else {
            video
        };
        let wanted = Self::texture_size(video, limit);
        if wanted != self.size || self.texture == 0 {
            self.resize(wanted)?;
        }
        // mpv draws the flat picture, not flipped (its first row is the top of the picture, which
        // is v = 0 of the texture and of the shader's coordinates).
        let new_frame = player
            .render_frame(self.fbo as i32, self.size.0, self.size.1, false)
            .map_err(|e| format!("cannot draw the video: {e}"))?;
        self.draw(&view, &projection, level, target, (width, height), flip);
        Ok(new_frame)
    }

    fn draw(
        &self,
        view: &ViewState,
        projection: &Projection,
        level: Rotation,
        target: i32,
        (width, height): (i32, i32),
        flip: bool,
    ) {
        let f = &self.f;
        let u = |i: usize| self.uniforms[i];
        // A stereo file is cropped to its first eye by mpv, so the picture is already one eye.
        let stereo = 0;
        // The lenses are always set (the nominal ones for an equirectangular picture), as the core
        // does for its shader.
        let dual = projection.kind == ProjectionKind::DualFisheye;
        let lenses = projection
            .lenses
            .filter(|_| dual)
            .unwrap_or_else(|| DualFisheye::nominal(200.0));
        // SAFETY: the context is current; every object is ours and every pointer valid.
        unsafe {
            (f.bind_framebuffer)(FRAMEBUFFER, target as u32);
            (f.viewport)(0, 0, width, height);
            (f.disable)(BLEND);
            (f.disable)(DEPTH_TEST);
            (f.disable)(SCISSOR_TEST);
            (f.use_program)(self.program);
            (f.active_texture)(TEXTURE0);
            (f.bind_texture)(TEXTURE_2D, self.texture);
            (f.uniform1i)(u(0), 0);
            (f.uniform2f)(u(1), self.size.0 as f32, self.size.1 as f32);
            (f.uniform2f)(u(2), width as f32, height as f32);
            (f.uniform1f)(u(3), view.yaw as f32);
            (f.uniform1f)(u(4), view.pitch as f32);
            (f.uniform1f)(u(5), view.roll as f32);
            (f.uniform1f)(u(6), view.fov as f32);
            (f.uniform1f)(u(7), projection.coverage_h as f32);
            (f.uniform1f)(u(8), projection.coverage_v as f32);
            (f.uniform1i)(u(9), stereo);
            (f.uniform1i)(u(10), i32::from(flip));
            (f.uniform1i)(u(11), i32::from(dual));
            for (i, l) in lenses.lenses.iter().enumerate() {
                let (geo, rot) = (u(12 + 2 * i), u(13 + 2 * i));
                (f.uniform4f)(
                    geo,
                    l.u as f32,
                    l.v as f32,
                    l.radius as f32,
                    l.half_fov as f32,
                );
                (f.uniform3f)(rot, l.yaw as f32, l.pitch as f32, l.roll as f32);
                // The distortion polynomial, k1..k4 then k5 (all zero: equidistant).
                let (ka, k5) = (u(19 + 2 * i), u(20 + 2 * i));
                let k = l.k.map(|k| k as f32);
                (f.uniform4f)(ka, k[0], k[1], k[2], k[3]);
                (f.uniform1f)(k5, k[4]);
            }
            // The levelling rotation, row by row (the identity when it is off), as the core gives
            // its shader.
            for (i, row) in level.iter().enumerate() {
                let [x, y, z] = row.map(|v| v.clamp(-1.0, 1.0) as f32);
                (f.uniform3f)(u(16 + i), x, y, z);
            }
            (f.bind_vertex_array)(self.vao);
            (f.draw_arrays)(TRIANGLES, 0, 3);
            (f.bind_vertex_array)(0);
            (f.bind_texture)(TEXTURE_2D, 0);
            (f.use_program)(0);
        }
    }

    fn resize(&mut self, (w, h): (i32, i32)) -> Result<(), String> {
        let f = &self.f;
        let mut previous = 0;
        // SAFETY: the context is current; every object is ours and every pointer valid.
        let complete = unsafe {
            if self.fbo == 0 {
                (f.gen_framebuffers)(1, &mut self.fbo);
            }
            if self.texture == 0 {
                (f.gen_textures)(1, &mut self.texture);
            }
            (f.bind_texture)(TEXTURE_2D, self.texture);
            (f.tex_image_2d)(
                TEXTURE_2D,
                0,
                RGBA8,
                w,
                h,
                0,
                RGBA,
                UNSIGNED_BYTE,
                std::ptr::null(),
            );
            (f.tex_parameteri)(TEXTURE_2D, TEXTURE_MIN_FILTER, LINEAR);
            (f.tex_parameteri)(TEXTURE_2D, TEXTURE_MAG_FILTER, LINEAR);
            (f.tex_parameteri)(TEXTURE_2D, TEXTURE_WRAP_S, CLAMP_TO_EDGE);
            (f.tex_parameteri)(TEXTURE_2D, TEXTURE_WRAP_T, CLAMP_TO_EDGE);
            (f.bind_texture)(TEXTURE_2D, 0);
            (f.get_integerv)(0x8CA6, &mut previous);
            (f.bind_framebuffer)(FRAMEBUFFER, self.fbo);
            (f.framebuffer_texture_2d)(FRAMEBUFFER, COLOR_ATTACHMENT0, TEXTURE_2D, self.texture, 0);
            let complete = (f.check_framebuffer_status)(FRAMEBUFFER) == FRAMEBUFFER_COMPLETE;
            (f.bind_framebuffer)(FRAMEBUFFER, previous as u32);
            complete
        };
        self.size = (w, h);
        if complete {
            Ok(())
        } else {
            self.release_target();
            self.broken = true;
            Err("the 360 offscreen framebuffer is incomplete".into())
        }
    }

    fn build(&mut self) -> bool {
        let (vs, fs) = (
            self.compile(VERTEX_SHADER, VERTEX_SOURCE),
            self.compile(FRAGMENT_SHADER, FRAGMENT_SOURCE),
        );
        let f = &self.f;
        let (Some(vs), Some(fs)) = (vs, fs) else {
            // SAFETY: the context is current; the shader that did build is ours.
            unsafe {
                if let Some(shader) = vs.or(fs) {
                    (f.delete_shader)(shader);
                }
            }
            return false;
        };
        // SAFETY: the context is current; the shaders and the program are ours.
        unsafe {
            let program = (f.create_program)();
            (f.attach_shader)(program, vs);
            (f.attach_shader)(program, fs);
            (f.link_program)(program);
            (f.delete_shader)(vs);
            (f.delete_shader)(fs);
            let mut status = 0;
            (f.get_programiv)(program, LINK_STATUS, &mut status);
            if status == 0 {
                eprintln!(
                    "lanterna: 360: shader link failed: {}",
                    self.log(program, true)
                );
                (f.delete_program)(program);
                return false;
            }
            self.program = program;
            for (i, name) in UNIFORMS.iter().enumerate() {
                self.uniforms[i] = (f.get_uniform_location)(program, name.as_ptr());
            }
            (f.gen_vertex_arrays)(1, &mut self.vao);
        }
        true
    }

    fn compile(&self, kind: u32, body: &str) -> Option<u32> {
        let header = if self.es {
            "#version 300 es\nprecision highp float;\nprecision highp int;\nprecision highp sampler2D;\n"
        } else {
            "#version 150\n"
        };
        let source = std::ffi::CString::new(format!("{header}{body}")).ok()?;
        let f = &self.f;
        // SAFETY: the context is current; `source` outlives the calls.
        unsafe {
            let shader = (f.create_shader)(kind);
            let pointer = source.as_ptr();
            (f.shader_source)(shader, 1, &pointer, std::ptr::null());
            (f.compile_shader)(shader);
            let mut status = 0;
            (f.get_shaderiv)(shader, COMPILE_STATUS, &mut status);
            if status == 0 {
                eprintln!(
                    "lanterna: 360: shader compile failed: {}",
                    self.log(shader, false)
                );
                (f.delete_shader)(shader);
                return None;
            }
            Some(shader)
        }
    }

    fn log(&self, object: u32, program: bool) -> String {
        let f = &self.f;
        let mut length = 0;
        // SAFETY: the context is current; the buffer has the length the driver asked for.
        unsafe {
            if program {
                (f.get_programiv)(object, INFO_LOG_LENGTH, &mut length);
            } else {
                (f.get_shaderiv)(object, INFO_LOG_LENGTH, &mut length);
            }
            let mut buffer = vec![0u8; length.max(1) as usize];
            let ptr = buffer.as_mut_ptr().cast();
            if program {
                (f.get_program_info_log)(object, length, std::ptr::null_mut(), ptr);
            } else {
                (f.get_shader_info_log)(object, length, std::ptr::null_mut(), ptr);
            }
            String::from_utf8_lossy(&buffer)
                .trim_end_matches('\0')
                .trim()
                .to_owned()
        }
    }

    /// Frees the GL objects. The context must be current.
    pub fn free(&mut self) {
        let f = &self.f;
        // SAFETY: the context is current; the objects are ours (zero ones are skipped).
        unsafe {
            if self.fbo != 0 {
                (f.delete_framebuffers)(1, &self.fbo);
            }
            if self.texture != 0 {
                (f.delete_textures)(1, &self.texture);
            }
            if self.vao != 0 {
                (f.delete_vertex_arrays)(1, &self.vao);
            }
            if self.program != 0 {
                (f.delete_program)(self.program);
            }
        }
        self.fbo = 0;
        self.texture = 0;
        self.vao = 0;
        self.program = 0;
        self.size = (0, 0);
    }
}

const VERTEX_SOURCE: &str = "
void main() {
    vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
";

/// `core/shaders/equirect.glsl` for a GL 3.2 core or GLES 3.0 context. `pos` has its origin at the
/// top left of the output; with `uFlip` the target's first row is the top.
const FRAGMENT_SOURCE: &str = "
uniform sampler2D uTex;
uniform vec2 uSize;
uniform vec2 uTarget;
uniform float uYaw, uPitch, uRoll, uFov, uCovH, uCovV;
uniform int uStereo;
uniform int uFlip;
// Dual fisheye (uMode 1): per lens, centre u, v over the whole frame, radius at the half field of
// view as a fraction of the frame height, and that half field of view (degrees); then where it
// looks: yaw, pitch and its roll about its axis; and its distortion polynomial k1..k4 (Ka) and k5.
// Lens model: the image radius in pixels of a ray at angle theta from the axis is
//   r * uSize.y / radians(hfov) * theta_d,
//   theta_d = theta * (1 + k1 theta^2 + k2 theta^4 + ... + k5 theta^10)
// (theta in radians; the polynomial of the DJI Osmo 360 calibration). r is a scale: with all k
// zero the model is the plain equidistant one and r is the radius of the circle's edge (at hfov);
// with a polynomial the edge is no longer there. The blend weight follows theta, not theta_d.
uniform int uMode;
uniform vec4 uL1Geo, uL2Geo;
uniform vec3 uL1Rot, uL2Rot;
uniform vec4 uL1Ka, uL2Ka;
uniform float uL1K5, uL2K5;
// Levelling: the rows of the rotation from the levelled world to the camera (from its
// accelerometer), applied before looking up the lenses; the identity when off.
uniform vec3 uLv0, uLv1, uLv2;
out vec4 fragColor;

const float PI = 3.14159265358979;

vec2 eye_scale() { return vec2(uStereo == 2 ? 0.5 : 1.0, uStereo == 1 ? 0.5 : 1.0); }

vec3 ray(vec2 pos, float aspect) {
    float th = tan(radians(uFov) * 0.5);
    vec2 c = (pos - 0.5) * 2.0;
    vec3 d = vec3(c.x * th, -c.y * th / aspect, 1.0);
    float r = radians(uRoll), cr = cos(r), sr = sin(r);
    d.xy = vec2(cr * d.x + sr * d.y, -sr * d.x + cr * d.y);
    float p = radians(uPitch), cp = cos(p), sp = sin(p);
    d.yz = vec2(cp * d.y + sp * d.z, -sp * d.y + cp * d.z);
    float y = radians(uYaw), cy = cos(y), sy = sin(y);
    d.xz = vec2(cy * d.x + sy * d.z, -sy * d.x + cy * d.z);
    return normalize(d);
}

vec3 to_uv(vec3 d) {
    float lon = atan(d.x, d.z);
    float lat = asin(clamp(d.y, -1.0, 1.0));
    vec2 uv = vec2(0.5 + lon / radians(uCovH), 0.5 - lat / radians(uCovV));
    float inside = (uv.x >= 0.0 && uv.x <= 1.0 && uv.y >= 0.0 && uv.y <= 1.0) ? 1.0 : -1.0;
    return vec3(uv, inside);
}

// uv has its origin at the top left of the picture, which is also v = 0 of the offscreen texture
// (mpv renders into it without flipping).
vec4 tex(vec2 uv) { return texture(uTex, uv); }

vec4 fetch(vec2 uv) {
    vec2 es = eye_scale();
    uv.x = (uCovH >= 359.9) ? fract(uv.x) : clamp(uv.x, 0.0, 1.0);
    vec2 lo = 0.5 / uSize / es, hi = vec2(1.0) - lo;
    uv = clamp(uv, lo, hi) * es;
    return tex(uv);
}

vec4 fetch_cubic(vec2 uv) {
    vec2 es = eye_scale();
    vec2 size = uSize * es;
    vec2 sp = uv * size;
    vec2 t1 = floor(sp - 0.5) + 0.5;
    vec2 f = sp - t1;
    vec2 w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    vec2 w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    vec2 w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    vec2 w3 = f * f * (-0.5 + 0.5 * f);
    vec2 w12 = w1 + w2;
    vec2 t12 = t1 + w2 / w12;
    vec2 t0 = (t1 - 1.0) / size, t3 = (t1 + 2.0) / size;
    t12 /= size;
    vec4 c = fetch(vec2(t12.x, t0.y)) * (w12.x * w0.y)
           + fetch(vec2(t0.x, t12.y)) * (w0.x * w12.y)
           + fetch(vec2(t12.x, t12.y)) * (w12.x * w12.y)
           + fetch(vec2(t3.x, t12.y)) * (w3.x * w12.y)
           + fetch(vec2(t12.x, t3.y)) * (w12.x * w3.y);
    float wsum = w12.x * w0.y + w0.x * w12.y + w12.x * w12.y + w3.x * w12.y + w12.x * w3.y;
    return max(c / wsum, 0.0);
}

// ---- dual fisheye (uMode 1) ----

// World direction d in the camera frame: the levelling rotation, row by row.
vec3 level(vec3 d) {
    return vec3(dot(uLv0, d), dot(uLv1, d), dot(uLv2, d));
}

// World direction d in the frame of a lens looking at (yaw, pitch) and turned by roll about its axis.
vec3 to_lens(vec3 d, vec3 rot) {
    float y = radians(rot.x), cy = cos(y), sy = sin(y);
    d.xz = vec2(cy * d.x - sy * d.z, sy * d.x + cy * d.z);
    float p = radians(rot.y), cp = cos(p), sp = sin(p);
    d.yz = vec2(cp * d.y - sp * d.z, sp * d.y + cp * d.z);
    float r = radians(rot.z), cr = cos(r), sr = sin(r);
    d.xy = vec2(cr * d.x - sr * d.y, sr * d.x + cr * d.y);
    return d;
}

// Bilinear fetch kept half a texel inside the rectangle lo..hi (one lens's half of the frame).
vec4 fetch_rect(vec2 uv, vec2 lo, vec2 hi) {
    vec2 m = 0.5 / uSize;
    return tex(clamp(uv, lo + m, hi - m));
}

// Catmull-Rom with five bilinear taps inside lo..hi (as fetch_cubic).
vec4 fetch_cubic_rect(vec2 uv, vec2 lo, vec2 hi) {
    vec2 size = uSize;
    vec2 sp = uv * size;
    vec2 t1 = floor(sp - 0.5) + 0.5;
    vec2 f = sp - t1;
    vec2 w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    vec2 w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    vec2 w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    vec2 w3 = f * f * (-0.5 + 0.5 * f);
    vec2 w12 = w1 + w2;
    vec2 t12 = (t1 + w2 / w12) / size;
    vec2 t0 = (t1 - 1.0) / size, t3 = (t1 + 2.0) / size;
    vec4 c = fetch_rect(vec2(t12.x, t0.y), lo, hi) * (w12.x * w0.y)
           + fetch_rect(vec2(t0.x, t12.y), lo, hi) * (w0.x * w12.y)
           + fetch_rect(vec2(t12.x, t12.y), lo, hi) * (w12.x * w12.y)
           + fetch_rect(vec2(t3.x, t12.y), lo, hi) * (w3.x * w12.y)
           + fetch_rect(vec2(t12.x, t3.y), lo, hi) * (w12.x * w3.y);
    float wsum = w12.x * w0.y + w0.x * w12.y + w12.x * w12.y + w3.x * w12.y + w12.x * w3.y;
    return max(c / wsum, 0.0);
}

// What one lens sees in world direction d: xy = texture position, z = blend weight (0 = not seen),
// w = source texels per radian along the ray's worst direction (for the filter choice).
vec4 lens_uv(vec3 d, vec4 geo, vec3 rot, vec4 ka, float k5) {
    vec3 q = to_lens(d, rot);
    float l = length(q.xy);
    float th = atan(l, q.z);                              // angle off the axis, exact near both poles
    float hfov = geo.w;
    float hf = radians(hfov);
    if (th >= hf) return vec4(0.0);
    float t2 = th * th;
    float td = th * (1.0 + t2 * (ka.x + t2 * (ka.y + t2 * (ka.z + t2 * (ka.w + t2 * k5)))));
    float rho = geo.z * td / hf * uSize.y;                // pixels from the centre
    vec2 dir = l > 1e-7 ? vec2(q.x, -q.y) / l : vec2(0.0);
    vec2 uv = geo.xy + dir * rho / uSize;
    // Weight: 1 inside, falling to 0 at the edge over twice the overlap with the other lens.
    float ramp = max(2.0 * (hfov - 90.0), 1.0);
    float w = smoothstep(0.0, ramp, hfov - degrees(th));
    // Radial texels per radian, stretched around the axis by theta / sin(theta).
    float tpr = geo.z * uSize.y / hf * max(1.0, th / max(sin(th), 1e-3));
    return vec4(uv, w, tpr);
}

vec4 lens1_uv(vec3 d) { return lens_uv(d, uL1Geo, uL1Rot, uL1Ka, uL1K5); }

vec4 lens2_uv(vec3 d) { return lens_uv(d, uL2Geo, uL2Rot, uL2Ka, uL2K5); }

// Blended colour of what the two lenses see (a, b: their lens_uv results); cubic for magnified
// sources, bilinear otherwise.
vec4 dual_blend(vec4 a, vec4 b, bool cubic) {
    float wsum = a.z + b.z;
    if (wsum <= 0.0) return vec4(0.0, 0.0, 0.0, 1.0);
    vec4 c = vec4(0.0);
    if (a.z > 0.0) {
        vec2 lo = vec2(0.0), hi = vec2(0.5, 1.0);
        c += (cubic ? fetch_cubic_rect(a.xy, lo, hi) : fetch_rect(a.xy, lo, hi)) * a.z;
    }
    if (b.z > 0.0) {
        vec2 lo = vec2(0.5, 0.0), hi = vec2(1.0);
        c += (cubic ? fetch_cubic_rect(b.xy, lo, hi) : fetch_rect(b.xy, lo, hi)) * b.z;
    }
    return vec4(c.rgb / wsum, 1.0);
}

// Blended colour of world direction d.
vec4 dual_sample(vec3 d, bool cubic) {
    return dual_blend(lens1_uv(d), lens2_uv(d), cubic);
}

vec4 main_dual(vec2 pos, vec2 px, float aspect) {
    vec3 r0 = ray(pos, aspect);
    float ang = max(acos(clamp(dot(r0, ray(pos + vec2(px.x, 0.0), aspect)), -1.0, 1.0)),
                    acos(clamp(dot(r0, ray(pos + vec2(0.0, px.y), aspect)), -1.0, 1.0)));
    vec3 d0 = level(r0);
    vec4 a = lens1_uv(d0), b = lens2_uv(d0);
    float s = ang * max(a.z > 0.0 ? a.w : 0.0, b.z > 0.0 ? b.w : 0.0);
    if (s <= 1.0) return dual_blend(a, b, true);
    int n = int(clamp(ceil(s), 2.0, 4.0));
    vec4 sum = vec4(0.0);
    for (int j = 0; j < n; j++) {
        for (int i = 0; i < n; i++) {
            vec2 o = (vec2(float(i), float(j)) + 0.5) / float(n) - 0.5;
            sum += dual_sample(level(ray(pos + o * px, aspect)), false);
        }
    }
    return vec4(sum.rgb / float(n * n), 1.0);
}

void main() {
    vec2 ts = uTarget;
    float aspect = ts.x / ts.y;
    float py = uFlip == 1 ? gl_FragCoord.y / ts.y : 1.0 - gl_FragCoord.y / ts.y;
    vec2 pos = vec2(gl_FragCoord.x / ts.x, py);
    vec2 px = 1.0 / ts;
    if (uMode == 1) { fragColor = main_dual(pos, px, aspect); return; }

    vec3 d0 = ray(pos, aspect);
    float ang = max(acos(clamp(dot(d0, ray(pos + vec2(px.x, 0.0), aspect)), -1.0, 1.0)),
                    acos(clamp(dot(d0, ray(pos + vec2(0.0, px.y), aspect)), -1.0, 1.0)));
    vec2 es = eye_scale();
    vec2 texels = uSize * es;
    float su = ang * (texels.x / radians(uCovH)) / max(sqrt(1.0 - d0.y * d0.y), 0.05);
    float sv = ang * (texels.y / radians(uCovV));
    float s = max(su, sv);

    vec3 uvi = to_uv(d0);
    if (s <= 1.0) {
        if (uvi.z < 0.0) { fragColor = vec4(0.0, 0.0, 0.0, 1.0); return; }
        fragColor = vec4(fetch_cubic(uvi.xy).rgb, 1.0);
        return;
    }
    int n = int(clamp(ceil(s), 2.0, 4.0));
    vec4 sum = vec4(0.0);
    float cnt = 0.0;
    for (int j = 0; j < n; j++) {
        for (int i = 0; i < n; i++) {
            vec2 o = (vec2(float(i), float(j)) + 0.5) / float(n) - 0.5;
            vec3 uv = to_uv(ray(pos + o * px, aspect));
            if (uv.z > 0.0) sum += fetch(uv.xy);
            cnt += 1.0;
        }
    }
    fragColor = vec4(sum.rgb / cnt, 1.0);
}
";

#[cfg(test)]
pub(crate) mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use gtk::prelude::*;
    use gtk::{gdk, glib};
    use lanterna_core::{
        EndReason, MediaInfo, PlaybackState, PlayerConfig, PlayerListener, ProjectionKind,
        RenderHost,
    };

    use super::*;

    struct Quiet;

    impl PlayerListener for Quiet {
        fn on_state_changed(&self, _: PlaybackState) {}
        fn on_file_loaded(&self, _: MediaInfo) {}
        fn on_end_of_file(&self, _: EndReason) {}
        fn on_error(&self, _: String) {}
    }

    struct Host(Arc<GlLoader>);

    impl RenderHost for Host {
        fn get_proc_address(&self, name: String) -> u64 {
            self.0.address(&name) as u64
        }
        fn on_frame_ready(&self) {}
    }

    /// A host that counts the redraws it is asked for.
    struct Counting(Arc<GlLoader>, Arc<AtomicUsize>);

    impl RenderHost for Counting {
        fn get_proc_address(&self, name: String) -> u64 {
            self.0.address(&name) as u64
        }
        fn on_frame_ready(&self) {
            self.1.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Plays `file` (a dual fisheye without a fixed level), pauses it and hands the player a
    /// continuous level tilted by 20 degrees, as the camera's motion data would: the level the pass
    /// draws with is the track's, and the paused picture is drawn again.
    fn follow_continuous_level(loader: &Arc<GlLoader>, file: &Path) {
        let data = tempfile::tempdir().unwrap();
        let mut config = PlayerConfig::new(crate::startup::libmpv_path(), data.path().into());
        config.render_api = true;
        let player = Player::new(config, Arc::new(Quiet)).expect("libmpv");
        let redraws = Arc::new(AtomicUsize::new(0));
        player
            .attach_gl_renderer(Arc::new(Counting(loader.clone(), redraws.clone())))
            .unwrap();
        player.open(file).unwrap();
        let began = Instant::now();
        while player.projection().kind != ProjectionKind::DualFisheye {
            assert!(
                began.elapsed() < Duration::from_secs(20),
                "{}: not a dual fisheye",
                file.display()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        player.set_paused(true).unwrap();
        assert_eq!(
            player.sphere_view().2,
            None,
            "the sample has no fixed level"
        );
        let before = redraws.load(Ordering::SeqCst);
        let (s, c) = 20f64.to_radians().sin_cos();
        let up = [s, c, 0.0];
        let track = lanterna_core::horizon::UpTrack::new(0.0, 1.0, vec![up; 5]).expect("track");
        player.simulate_level_track(track);
        assert!(
            redraws.load(Ordering::SeqCst) > before,
            "the paused picture is not drawn again"
        );
        let want = lanterna_core::projection::level_rotation(up).expect("level");
        let got = player.sphere_view().2.expect("the track's level");
        let close = got
            .iter()
            .flatten()
            .zip(want.iter().flatten())
            .all(|(a, b)| (a - b).abs() < 1e-9);
        assert!(close, "{got:?} {want:?}");
        player.detach_renderer();
        player.shutdown();
    }

    type GenObjects = unsafe extern "system" fn(i32, *mut u32);
    type DeleteObjects = unsafe extern "system" fn(i32, *const u32);
    type Bind = unsafe extern "system" fn(u32, u32);
    type TexImage =
        unsafe extern "system" fn(u32, i32, i32, i32, i32, i32, u32, u32, *const std::ffi::c_void);
    type Attach = unsafe extern "system" fn(u32, u32, u32, u32, i32);
    type ReadPixels =
        unsafe extern "system" fn(i32, i32, i32, i32, u32, u32, *mut std::ffi::c_void);

    /// A colour framebuffer of `w` x `h` pixels for the pass to draw into: the framebuffer and its
    /// texture.
    fn target(loader: &GlLoader, (w, h): (i32, i32)) -> (u32, u32) {
        let gen_textures: GenObjects = loader.function("glGenTextures").unwrap();
        let bind_texture: Bind = loader.function("glBindTexture").unwrap();
        let tex_image: TexImage = loader.function("glTexImage2D").unwrap();
        let gen_framebuffers: GenObjects = loader.function("glGenFramebuffers").unwrap();
        let bind_framebuffer: Bind = loader.function("glBindFramebuffer").unwrap();
        let attach: Attach = loader.function("glFramebufferTexture2D").unwrap();
        let (mut texture, mut fbo) = (0, 0);
        // SAFETY: the context is current and every pointer is valid.
        unsafe {
            gen_textures(1, &mut texture);
            bind_texture(TEXTURE_2D, texture);
            tex_image(
                TEXTURE_2D,
                0,
                RGBA8,
                w,
                h,
                0,
                RGBA,
                UNSIGNED_BYTE,
                std::ptr::null(),
            );
            gen_framebuffers(1, &mut fbo);
            bind_framebuffer(FRAMEBUFFER, fbo);
            attach(FRAMEBUFFER, COLOR_ATTACHMENT0, TEXTURE_2D, texture, 0);
        }
        (fbo, texture)
    }

    const SIZE: (i32, i32) = (960, 540);

    /// Plays `file` with the GL render API and draws one of its first frames as the 360 view
    /// looking at `yaw`, into `out`, with `lenses` in place of the detected ones when given.
    /// Returns the picture, RGBA rows from the top.
    fn render_one(
        loader: &Arc<GlLoader>,
        file: &Path,
        yaw: f64,
        level: Rotation,
        lenses: Option<DualFisheye>,
        out: &Path,
    ) -> Vec<u8> {
        let data = tempfile::tempdir().unwrap();
        let mut config = PlayerConfig::new(crate::startup::libmpv_path(), data.path().into());
        config.render_api = true;
        let player = Player::new(config, Arc::new(Quiet)).expect("libmpv");
        player
            .attach_gl_renderer(Arc::new(Host(loader.clone())))
            .unwrap();
        player.open(file).unwrap();
        let mut pass = SpherePass::new(loader).expect("the GL functions of the pass");
        let (fbo, target_texture) = target(loader, SIZE);
        let began = Instant::now();
        let (mut frames, mut shown) = (0, false);
        // Ten draws once a decoded frame has come, so the view change has reached the picture.
        while !(shown && frames >= 10) {
            assert!(
                began.elapsed() < Duration::from_secs(20),
                "{}: no 360 picture",
                file.display()
            );
            std::thread::sleep(Duration::from_millis(20));
            let mut projection = player.projection();
            if projection.kind != ProjectionKind::DualFisheye {
                continue;
            }
            projection.lenses = lenses.or(projection.lenses);
            // Looked at again, and ten more draws, whenever the view is elsewhere: the player can
            // restart the view after the first draw (seen once with the two-track sample).
            let view = player.view();
            if ((view.yaw - yaw + 540.0).rem_euclid(360.0) - 180.0).abs() > 1e-6 {
                player.set_view(yaw, 0.0, view.fov).unwrap();
                frames = 0;
            }
            // Every sample plays as one 1920 x 960 picture (the pair merged, the missing half
            // padded with black).
            let video = (1920, 960);
            shown |= pass
                .render(
                    &player,
                    (player.view(), projection, level),
                    video,
                    fbo as i32,
                    SIZE,
                    true,
                )
                .unwrap();
            frames += 1;
        }
        let read: ReadPixels = loader.function("glReadPixels").unwrap();
        let mut pixels = vec![0u8; (SIZE.0 * SIZE.1 * 4) as usize];
        // SAFETY: the context is current, `fbo` is bound by the pass's draw and `pixels` holds
        // the whole picture.
        unsafe {
            read(
                0,
                0,
                SIZE.0,
                SIZE.1,
                RGBA,
                UNSIGNED_BYTE,
                pixels.as_mut_ptr().cast(),
            );
        }
        let delete_framebuffers: DeleteObjects = loader.function("glDeleteFramebuffers").unwrap();
        let delete_textures: DeleteObjects = loader.function("glDeleteTextures").unwrap();
        // SAFETY: the context is current and both objects are this test's.
        unsafe {
            delete_framebuffers(1, &fbo);
            delete_textures(1, &target_texture);
        }
        // Drawn flipped: the first row read back is the top of the view.
        let texture = gdk::MemoryTexture::new(
            SIZE.0,
            SIZE.1,
            gdk::MemoryFormat::R8g8b8a8,
            &glib::Bytes::from_owned(pixels.clone()),
            (SIZE.0 * 4) as usize,
        );
        texture.save_to_png(out).unwrap();
        pass.free();
        player.detach_renderer();
        player.shutdown();
        pixels
    }

    /// The strongest of red, green and blue at (`x`, `y`), or `'k'` for black.
    fn colour_at(pixels: &[u8], x: i32, y: i32) -> char {
        let i = ((y * SIZE.0 + x) * 4) as usize;
        let [r, g, b] = [pixels[i], pixels[i + 1], pixels[i + 2]];
        match r.max(g).max(b) {
            m if m < 24 => 'k',
            m if m == r => 'r',
            m if m == g => 'g',
            _ => 'b',
        }
    }

    /// Draws the synthetic Insta360 samples (`tools/make-samples.sh`) as 360 views into PNG files
    /// in `dir`: the pair of files, the file with two video tracks, the LRV preview and the pair
    /// whose second file is missing, each looking forward, backward and at the seam; then the
    /// DJI Osmo 360 style file with a real camera's lens calibration, forward and backward. Also
    /// checks that a continuous level reaches the pass and redraws a paused picture.
    /// Skipped without the samples.
    pub fn render_png(dir: &str) {
        let samples = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../samples/insta360");
        if !samples.is_dir() {
            eprintln!("SKIPPED: no samples/insta360 (run tools/make-samples.sh)");
            return;
        }
        // libmpv refuses to start with a locale whose decimal separator is not a dot, and
        // `gtk::init` took the system's (the app sets it before GTK starts, see `main`).
        // SAFETY: called on the test's only GTK thread while no other thread reads the locale.
        unsafe {
            libc::setlocale(libc::LC_NUMERIC, c"C".as_ptr());
        }
        let display = gdk::Display::default().expect("a display");
        let context = display.create_gl_context().expect("a GL context");
        context.realize().expect("a GL context");
        context.make_current();
        let loader = Arc::new(GlLoader::for_current_context());
        let files = [
            ("pair", "VID_20990101_000000_00_001.insv"),
            ("two-tracks", "VID_20990101_000001_00_002.insv"),
            ("lrv", "LRV_20990101_000000_11_001.insv"),
            ("missing-twin", "VID_20990101_000002_00_003.insv"),
        ];
        // The cube faces of the samples' pattern: N red ahead, S blue behind, E green on the
        // right, where the lenses meet. A cell of the grid, clear of lines and letters, on the left
        // and on the right of the view.
        for (name, file) in files {
            for (look, yaw, left, right) in [
                ("front", 0.0, 'r', 'r'),
                ("back", 180.0, 'b', 'b'),
                ("seam", 90.0, 'g', 'g'),
            ] {
                let out = Path::new(dir).join(format!("insv-{name}-{look}.png"));
                let pixels = render_one(&loader, &samples.join(file), yaw, IDENTITY, None, &out);
                // Without the second lens, what it sees is black.
                let (left, right) = match (name, look) {
                    ("missing-twin", "back") => ('k', 'k'),
                    ("missing-twin", "seam") => (left, 'k'),
                    _ => (left, right),
                };
                let got = (colour_at(&pixels, 60, 90), colour_at(&pixels, 900, 90));
                assert_eq!(got, (left, right), "{}", out.display());
            }
        }
        // A camera tilted by 20 degrees about the line of sight, levelled: the same view comes out
        // turned. What is straight ahead stays (red); the turn brings the green east face into the
        // bottom-right corner (not the top-right one), where the unlevelled view is all red.
        let (s, c) = 20f64.to_radians().sin_cos();
        let tilt = [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]];
        let pair = samples.join(files[0].1);
        let plain = render_one(
            &loader,
            &pair,
            0.0,
            IDENTITY,
            None,
            &Path::new(dir).join("insv-pair-front.png"),
        );
        let out = Path::new(dir).join("insv-pair-front-levelled.png");
        let levelled = render_one(&loader, &pair, 0.0, tilt, None, &out);
        let centre = (SIZE.0 / 2, SIZE.1 / 2);
        assert_eq!(
            colour_at(&levelled, centre.0, centre.1),
            'r',
            "{}",
            out.display()
        );
        let (bottom_right, top_right) = ((945, 480), (945, 60));
        assert_eq!(
            colour_at(&plain, bottom_right.0, bottom_right.1),
            'r',
            "insv-pair-front.png"
        );
        assert_eq!(
            (
                colour_at(&levelled, bottom_right.0, bottom_right.1),
                colour_at(&levelled, top_right.0, top_right.1),
            ),
            ('g', 'r'),
            "{}: the levelling turns the view the wrong way",
            out.display()
        );
        follow_continuous_level(&loader, &pair);
        // A DJI Osmo 360 file drawn with its own lens calibration: the real camera's (a theta
        // polynomial per lens, the front lens on the second track), scaled to the sample's
        // 960 x 960 tracks. The sample's first track looks at N (red), so the calibration puts it
        // behind and the second track (S, blue) ahead.
        let dji = DualFisheye::from_dji(&osmo_360_calibration(960.0));
        assert!(dji.lenses.iter().all(|l| l.k != [0.0; 5]), "{dji:?}");
        let osv = samples.join("CAM_20990101000000_0001_D.OSV");
        let mut front = Vec::new();
        for (look, yaw, colour) in [("front", 0.0, 'b'), ("back", 180.0, 'r')] {
            let out = Path::new(dir).join(format!("osv-dji-{look}.png"));
            let pixels = render_one(&loader, &osv, yaw, IDENTITY, Some(dji), &out);
            let got = (colour_at(&pixels, 60, 90), colour_at(&pixels, 900, 90));
            assert_eq!(got, (colour, colour), "{}", out.display());
            if yaw == 0.0 {
                front = pixels;
            }
        }
        // The polynomial is drawn: without it the grid towards the edges of the view moves.
        let mut flat = dji;
        for l in &mut flat.lenses {
            l.k = [0.0; 5];
        }
        let out = Path::new(dir).join("osv-dji-front-without-polynomial.png");
        let without = render_one(&loader, &osv, 0.0, IDENTITY, Some(flat), &out);
        let moved = front
            .as_chunks::<4>()
            .0
            .iter()
            .zip(without.as_chunks::<4>().0)
            .filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 64))
            .count();
        let share = moved as f64 / (SIZE.0 * SIZE.1) as f64;
        assert!(
            share > 0.01,
            "{}: {share:.4} of the pixels moved",
            out.display()
        );
        gdk::GLContext::clear_current();
    }

    /// The lens calibration of a real DJI Osmo 360 clip (3840 x 3840 per lens), for tracks of
    /// `side` x `side` pixels.
    fn osmo_360_calibration(side: f64) -> lanterna_core::dji::Calibration {
        let s = side / 3840.0;
        let lens = |fx: f64, cx: f64, cy: f64, k: [f64; 5], (yaw, pitch, roll): (f64, f64, f64)| {
            lanterna_core::dji::LensModel {
                fx: fx * s,
                fy: fx * s,
                cx: cx * s,
                cy: cy * s,
                k,
                width: side,
                height: side,
                yaw,
                pitch,
                roll,
            }
        };
        lanterna_core::dji::Calibration {
            lenses: [
                lens(
                    1046.38,
                    1920.85,
                    1916.73,
                    [0.068134, -0.013797, 0.0117944, -0.00733225, 0.00104408],
                    (179.546, 90.6169, -1.35563),
                ),
                lens(
                    1048.03,
                    1910.77,
                    1916.24,
                    [0.0644356, -0.00886799, 0.00849704, -0.00639127, 0.000955506],
                    (-0.522708, 90.5975, 0.403851),
                ),
            ],
        }
    }
}
