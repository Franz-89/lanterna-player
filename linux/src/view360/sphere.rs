//! The second pass of 360 video. The libmpv OpenGL render API uses mpv's old renderer, which cannot
//! run the core's equirect user shader, so the host projects: mpv renders the flat picture into an
//! offscreen texture at the video's size, and this pass draws it into the target framebuffer through
//! a GLSL port of `core/shaders/equirect.glsl` (same ray construction, coverage, stereo and
//! filtering: Catmull-Rom when magnified, an n x n ray grid when minified; only the first eye of a
//! stereo file is shown; a dual-fisheye picture, two lens circles side by side as Insta360 cameras
//! record them, is blended from both lenses). Both video paths (GtkGLArea and offload) use it while the projection is
//! 360; flat video keeps its single pass. Every method needs the GL context of the target current.

use lanterna_core::video360::offscreen::texture_size;
use lanterna_core::video360::projection::{IDENTITY, Rotation};
use lanterna_core::{DualFisheye, EacLayout, Player, Projection, ProjectionKind, ViewState};

use crate::video::gl::GlLoader;

mod shaders;

use shaders::*;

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

const UNIFORMS: [&std::ffi::CStr; 26] = [
    c"uTex", c"uSize", c"uTarget", c"uYaw", c"uPitch", c"uRoll", c"uFov", c"uCovH", c"uCovV",
    c"uStereo", c"uFlip", c"uMode", c"uL1Geo", c"uL1Rot", c"uL2Geo", c"uL2Rot", c"uLv0", c"uLv1",
    c"uLv2", c"uL1Ka", c"uL1K5", c"uL2Ka", c"uL2K5", c"uEac", c"uOffH", c"uOffV",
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

/// Where the middle of the picture lies on the sphere, (right, up) in degrees, as the core hands it
/// to its shader: only an equirectangular picture is placed (a dual fisheye or a cubemap covers the
/// sphere by itself), so every other kind, and a value that is not finite, gives 0.
fn picture_offset(p: &Projection) -> (f32, f32) {
    let place = |degrees: f64, limit: f64| {
        if p.kind == ProjectionKind::Equirectangular && degrees.is_finite() {
            degrees.clamp(-limit, limit) as f32
        } else {
            0.0
        }
    };
    (place(p.center_h, 180.0), place(p.center_v, 90.0))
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

    /// Draws the current frame into framebuffer `target` (`width` x `height` pixels) as the
    /// perspective view. `flat` has mpv draw the flat picture first, into the offscreen framebuffer it
    /// is given with its size. `flip` is true for a target whose first row is the top of the picture
    /// (a dmabuf). Returns what `flat` returned.
    pub fn render<T>(
        &mut self,
        (view, projection, level): (ViewState, Projection, Rotation),
        video: (u32, u32),
        target: i32,
        (width, height): (i32, i32),
        flip: bool,
        flat: impl FnOnce(i32, i32, i32) -> lanterna_core::Result<T>,
    ) -> Result<T, String> {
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
        let video = projection.eac.map(|e| e.frame_size()).unwrap_or_else(|| {
            if video.0 == 0 || video.1 == 0 {
                (width as u32, height as u32)
            } else {
                video
            }
        });
        let (w, h) = texture_size(video, limit.max(1) as u32);
        let wanted = (w as i32, h as i32);
        if wanted != self.size || self.texture == 0 {
            self.resize(wanted)?;
        }
        // mpv draws the flat picture, not flipped (its first row is the top of the picture, which
        // is v = 0 of the texture and of the shader's coordinates).
        let drawn = flat(self.fbo as i32, self.size.0, self.size.1)
            .map_err(|e| format!("cannot draw the video: {e}"))?;
        self.draw(&view, &projection, level, target, (width, height), flip);
        Ok(drawn)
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
        let mode = match projection.kind {
            ProjectionKind::DualFisheye => 1,
            ProjectionKind::Eac => 2,
            _ => 0,
        };
        let eac = projection.eac.unwrap_or_else(EacLayout::max_5k);
        let offset = picture_offset(projection);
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
            (f.uniform1f)(u(24), offset.0);
            (f.uniform1f)(u(25), offset.1);
            (f.uniform1i)(u(9), stereo);
            (f.uniform1i)(u(10), i32::from(flip));
            (f.uniform1i)(u(11), mode);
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
            (f.uniform4f)(
                u(23),
                eac.core as f32,
                eac.margin as f32,
                eac.overlap as f32,
                eac.height as f32,
            );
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

#[cfg(test)]
pub(crate) mod tests;
