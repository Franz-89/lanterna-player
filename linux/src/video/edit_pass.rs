//! The live preview of the photo editor on the graphics card. While the core has an editing session
//! the host draws mpv's picture into an offscreen texture and one fragment pass (`edit_pass_glsl`)
//! draws that texture over the surface with the adjustments, the crop, the turn and the curves.
//! Without a session nothing here exists: no program, no framebuffer, no texture. Both video paths
//! (GtkGLArea and offload) use it; every method needs the GL context of the target current.

use std::sync::Arc;

use lanterna_core::Player;
use lanterna_core::image::edit::{CURVE_TABLE_SIZE, EditPass, edit_pass_glsl};

use crate::video::gl::GlLoader;

const TEXTURE_2D: u32 = 0x0DE1;
const RGBA: u32 = 0x1908;
const RGBA8: i32 = 0x8058;
const RGBA16: i32 = 0x805B;
const UNSIGNED_BYTE: u32 = 0x1401;
const UNSIGNED_SHORT: u32 = 0x1403;
const TEXTURE_MAG_FILTER: u32 = 0x2800;
const TEXTURE_MIN_FILTER: u32 = 0x2801;
const TEXTURE_WRAP_S: u32 = 0x2802;
const TEXTURE_WRAP_T: u32 = 0x2803;
const LINEAR: i32 = 0x2601;
const CLAMP_TO_EDGE: i32 = 0x812F;
const FRAMEBUFFER: u32 = 0x8D40;
const FRAMEBUFFER_BINDING: u32 = 0x8CA6;
const COLOR_ATTACHMENT0: u32 = 0x8CE0;
const FRAMEBUFFER_COMPLETE: u32 = 0x8CD5;
const VERTEX_SHADER: u32 = 0x8B31;
const FRAGMENT_SHADER: u32 = 0x8B30;
const COMPILE_STATUS: u32 = 0x8B81;
const LINK_STATUS: u32 = 0x8B82;
const INFO_LOG_LENGTH: u32 = 0x8B84;
const CURRENT_PROGRAM: u32 = 0x8B8D;
const TEXTURE0: u32 = 0x84C0;
const TEXTURE1: u32 = 0x84C1;
const ACTIVE_TEXTURE: u32 = 0x84E0;
const TEXTURE_BINDING_2D: u32 = 0x8069;
const VERTEX_ARRAY_BINDING: u32 = 0x85B5;
const VIEWPORT: u32 = 0x0BA2;
const TRIANGLES: u32 = 4;
const BLEND: u32 = 0x0BE2;
const DEPTH_TEST: u32 = 0x0B71;
const SCISSOR_TEST: u32 = 0x0C11;
const MAX_TEXTURE_SIZE: u32 = 0x0D33;
const VERSION: u32 = 0x1F02;
/// Pixels of the curve table (one row of RGBA), as the core makes it.
const CURVE_PIXELS: usize = CURVE_TABLE_SIZE;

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
    is_enabled = "glIsEnabled": fn(u32) -> u8;
    enable = "glEnable": fn(u32);
    disable = "glDisable": fn(u32);
    viewport = "glViewport": fn(i32, i32, i32, i32);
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

const VERTEX_BODY: &str = "
void main() {
    vec2 at = vec2(gl_VertexID == 1 ? 3.0 : -1.0, gl_VertexID == 2 ? 3.0 : -1.0);
    gl_Position = vec4(at, 0.0, 1.0);
}
";

/// The vertex shader: one triangle over the surface, for desktop GL 3.2 core or, with `es`, GLES 3.0.
fn vertex_source(es: bool) -> String {
    let version = if es {
        "#version 300 es\nprecision highp float;\nprecision highp int;\n"
    } else {
        "#version 150\n"
    };
    format!("{version}{VERTEX_BODY}")
}

/// The GL state the pass changes and gives back as GTK or mpv left it.
struct Saved {
    framebuffer: i32,
    viewport: [i32; 4],
    program: i32,
    active: i32,
    textures: [i32; 2],
    vao: i32,
    enabled: [bool; 3],
}

/// What the pass holds on the card, made for one size of picture.
#[derive(Default)]
struct Objects {
    program: u32,
    vao: u32,
    picture: u32,
    fbo: u32,
    curves: u32,
    /// The table the curve texture shows. Kept, so that the table of another session is never taken for this one.
    curves_for: Option<Arc<Vec<u16>>>,
    size: (i32, i32),
}

pub struct EditPassGl {
    f: Fns,
    es: bool,
    o: Objects,
    /// The uniform locations of the program, by the names of the pass.
    places: Vec<(&'static str, i32)>,
    fixed: [i32; 4],
    /// The program cannot be built or the framebuffer is incomplete: the picture is drawn as it is.
    broken: bool,
}

impl EditPassGl {
    /// Resolves the GL entry points (the context must be current); `None` when one is missing.
    pub fn new(loader: &GlLoader) -> Option<EditPassGl> {
        let f = Fns::load(loader)?;
        // SAFETY: `glGetString(GL_VERSION)` returns a NUL-terminated string owned by the driver.
        let es = unsafe {
            let v = (f.get_string)(VERSION);
            !v.is_null()
                && std::ffi::CStr::from_ptr(v.cast())
                    .to_string_lossy()
                    .contains("OpenGL ES")
        };
        Some(EditPassGl {
            f,
            es,
            o: Objects::default(),
            places: Vec::new(),
            fixed: [-1; 4],
            broken: false,
        })
    }

    /// Draws one frame into framebuffer `target` (`width` x `height` pixels) when the core has a pass
    /// for it and returns what `flat` returned, drawing mpv's picture (with `flip_y` off) into the
    /// framebuffer and size it is given. `None` when there is no pass to draw: the caller draws as
    /// always (and what the pass held is freed). `flip` is true for a target whose first row is the
    /// top of the picture (a dmabuf), false for GTK's own framebuffer.
    pub fn render<T>(
        &mut self,
        player: &Player,
        target: i32,
        (width, height): (i32, i32),
        flip: bool,
        flat: impl FnOnce(i32, i32, i32) -> lanterna_core::Result<T>,
    ) -> Option<Result<T, String>> {
        let pass = player.edit_pass(width.max(0) as u32, height.max(0) as u32);
        let Some(pass) = pass else {
            self.free();
            self.broken = false;
            return None;
        };
        if self.broken {
            return None;
        }
        if self.o.program == 0 && !self.build() {
            self.broken = true;
            self.free();
            return None;
        }
        let saved = self.save();
        let result = self.draw(&pass, target, (width, height), flip, flat);
        self.restore(&saved);
        if result.is_none() {
            self.broken = true;
            self.free();
        }
        result
    }

    pub(super) fn draw<T>(
        &mut self,
        pass: &EditPass,
        target: i32,
        (width, height): (i32, i32),
        flip: bool,
        flat: impl FnOnce(i32, i32, i32) -> lanterna_core::Result<T>,
    ) -> Option<Result<T, String>> {
        let mut limit = 4096;
        // SAFETY: the context is current; `limit` is a valid out-parameter.
        unsafe { (self.f.get_integerv)(MAX_TEXTURE_SIZE, &mut limit) };
        let side = |v: u32| i32::try_from(v).unwrap_or(i32::MAX).clamp(1, limit.max(1));
        let wanted = (side(pass.picture.0), side(pass.picture.1));
        if (wanted != self.o.size || self.o.picture == 0) && !self.resize(wanted) {
            return None;
        }
        let shown = self.o.curves_for.as_ref();
        if !shown.is_some_and(|old| Arc::ptr_eq(old, &pass.curves)) && !self.upload_curves(pass) {
            return None;
        }
        let drawn = flat(self.o.fbo as i32, self.o.size.0, self.o.size.1)
            .map_err(|e| format!("cannot draw the video: {e}"));
        if drawn.is_err() {
            return Some(drawn);
        }
        self.locate(pass);
        let f = &self.f;
        // SAFETY: the context is current; every object is ours and every pointer valid.
        unsafe {
            (f.bind_framebuffer)(FRAMEBUFFER, target as u32);
            (f.viewport)(0, 0, width, height);
            (f.disable)(BLEND);
            (f.disable)(DEPTH_TEST);
            (f.disable)(SCISSOR_TEST);
            (f.use_program)(self.o.program);
            (f.active_texture)(TEXTURE0);
            (f.bind_texture)(TEXTURE_2D, self.o.picture);
            (f.active_texture)(TEXTURE1);
            (f.bind_texture)(TEXTURE_2D, self.o.curves);
            (f.uniform1i)(self.fixed[0], 0);
            (f.uniform1i)(self.fixed[1], 1);
            (f.uniform2f)(self.fixed[2], width as f32, height as f32);
            (f.uniform1f)(self.fixed[3], if flip { 1.0 } else { 0.0 });
            for (name, value) in &pass.uniforms {
                if let Some((_, at)) = self.places.iter().find(|(n, _)| n == name) {
                    (f.uniform1f)(*at, *value);
                }
            }
            (f.bind_vertex_array)(self.o.vao);
            (f.draw_arrays)(TRIANGLES, 0, 3);
        }
        Some(drawn)
    }

    fn save(&self) -> Saved {
        let f = &self.f;
        let mut s = Saved {
            framebuffer: 0,
            viewport: [0; 4],
            program: 0,
            active: TEXTURE0 as i32,
            textures: [0; 2],
            vao: 0,
            enabled: [false; 3],
        };
        // SAFETY: the context is current; every out-parameter holds what the query writes.
        unsafe {
            (f.get_integerv)(FRAMEBUFFER_BINDING, &mut s.framebuffer);
            (f.get_integerv)(VIEWPORT, s.viewport.as_mut_ptr());
            (f.get_integerv)(CURRENT_PROGRAM, &mut s.program);
            (f.get_integerv)(ACTIVE_TEXTURE, &mut s.active);
            (f.get_integerv)(VERTEX_ARRAY_BINDING, &mut s.vao);
            for (i, unit) in [TEXTURE0, TEXTURE1].into_iter().enumerate() {
                (f.active_texture)(unit);
                (f.get_integerv)(TEXTURE_BINDING_2D, &mut s.textures[i]);
            }
            (f.active_texture)(s.active as u32);
            for (i, cap) in [BLEND, DEPTH_TEST, SCISSOR_TEST].into_iter().enumerate() {
                s.enabled[i] = (f.is_enabled)(cap) != 0;
            }
        }
        s
    }

    fn restore(&self, s: &Saved) {
        let f = &self.f;
        // SAFETY: the context is current; the objects named were bound when `save` ran.
        unsafe {
            for (i, unit) in [TEXTURE0, TEXTURE1].into_iter().enumerate() {
                (f.active_texture)(unit);
                (f.bind_texture)(TEXTURE_2D, s.textures[i] as u32);
            }
            (f.active_texture)(s.active as u32);
            (f.bind_vertex_array)(s.vao as u32);
            (f.use_program)(s.program as u32);
            (f.bind_framebuffer)(FRAMEBUFFER, s.framebuffer as u32);
            let [x, y, w, h] = s.viewport;
            (f.viewport)(x, y, w, h);
            for (cap, was) in [BLEND, DEPTH_TEST, SCISSOR_TEST].into_iter().zip(s.enabled) {
                if was {
                    (f.enable)(cap);
                } else {
                    (f.disable)(cap);
                }
            }
        }
    }

    /// Makes the texture mpv draws into, and its framebuffer, `size` pixels. False when incomplete.
    fn resize(&mut self, (w, h): (i32, i32)) -> bool {
        let f = &self.f;
        let mut previous = 0;
        // SAFETY: the context is current; every object is ours and every pointer valid. The bindings
        // changed here are the ones `save` has recorded.
        let complete = unsafe {
            if self.o.fbo == 0 {
                (f.gen_framebuffers)(1, &mut self.o.fbo);
            }
            if self.o.picture == 0 {
                (f.gen_textures)(1, &mut self.o.picture);
            }
            (f.active_texture)(TEXTURE0);
            (f.bind_texture)(TEXTURE_2D, self.o.picture);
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
            self.set_sampling();
            (f.get_integerv)(FRAMEBUFFER_BINDING, &mut previous);
            (f.bind_framebuffer)(FRAMEBUFFER, self.o.fbo);
            (f.framebuffer_texture_2d)(
                FRAMEBUFFER,
                COLOR_ATTACHMENT0,
                TEXTURE_2D,
                self.o.picture,
                0,
            );
            let complete = (f.check_framebuffer_status)(FRAMEBUFFER) == FRAMEBUFFER_COMPLETE;
            (f.bind_framebuffer)(FRAMEBUFFER, previous as u32);
            complete
        };
        self.o.size = (w, h);
        if !complete {
            eprintln!("lanterna: edit preview: the offscreen framebuffer is incomplete");
        }
        complete
    }

    /// Linear filtering and clamped edges for the texture bound to the active unit.
    fn set_sampling(&self) {
        let f = &self.f;
        // SAFETY: the context is current; a 2D texture is bound.
        unsafe {
            (f.tex_parameteri)(TEXTURE_2D, TEXTURE_MIN_FILTER, LINEAR);
            (f.tex_parameteri)(TEXTURE_2D, TEXTURE_MAG_FILTER, LINEAR);
            (f.tex_parameteri)(TEXTURE_2D, TEXTURE_WRAP_S, CLAMP_TO_EDGE);
            (f.tex_parameteri)(TEXTURE_2D, TEXTURE_WRAP_T, CLAMP_TO_EDGE);
        }
    }

    /// Uploads the curve table: 16 bits a channel on desktop GL, 8 bits on GLES (which has no
    /// filterable 16-bit format without an extension).
    fn upload_curves(&mut self, pass: &EditPass) -> bool {
        if pass.curves.len() != CURVE_PIXELS * 4 {
            eprintln!("lanterna: edit preview: the curve table has an unexpected size");
            return false;
        }
        let f = &self.f;
        let narrow: Vec<u8>;
        let (internal, kind, data): (i32, u32, *const std::ffi::c_void) = if self.es {
            let to_byte = |v: &u16| ((u32::from(*v) * 255 + 32767) / 65535) as u8;
            narrow = pass.curves.iter().map(to_byte).collect();
            (RGBA8, UNSIGNED_BYTE, narrow.as_ptr().cast())
        } else {
            (RGBA16, UNSIGNED_SHORT, pass.curves.as_ptr().cast())
        };
        // One row of whole pixels: right with every unpack alignment.
        // SAFETY: the context is current; `data` holds `CURVE_PIXELS` RGBA pixels of `kind`.
        unsafe {
            if self.o.curves == 0 {
                (f.gen_textures)(1, &mut self.o.curves);
            }
            (f.active_texture)(TEXTURE1);
            (f.bind_texture)(TEXTURE_2D, self.o.curves);
            (f.tex_image_2d)(
                TEXTURE_2D,
                0,
                internal,
                CURVE_PIXELS as i32,
                1,
                0,
                RGBA,
                kind,
                data,
            );
            self.set_sampling();
        }
        self.o.curves_for = Some(Arc::clone(&pass.curves));
        true
    }

    pub(super) fn build(&mut self) -> bool {
        let (vs, fs) = (
            self.compile(VERTEX_SHADER, &vertex_source(self.es)),
            self.compile(FRAGMENT_SHADER, &edit_pass_glsl(self.es)),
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
                    "lanterna: edit preview: shader link failed: {}",
                    self.log(program, true)
                );
                (f.delete_program)(program);
                return false;
            }
            self.o.program = program;
            let place = |name: &std::ffi::CStr| (f.get_uniform_location)(program, name.as_ptr());
            self.fixed = [
                place(c"uTex"),
                place(c"uCurves"),
                place(c"uTarget"),
                place(c"uFlip"),
            ];
            (f.gen_vertex_arrays)(1, &mut self.o.vao);
        }
        self.places.clear();
        true
    }

    /// The location of each named uniform of a pass, looked up once per name.
    fn locate(&mut self, pass: &EditPass) {
        for (name, _) in &pass.uniforms {
            if self.places.iter().any(|(n, _)| n == name) {
                continue;
            }
            if let Ok(c) = std::ffi::CString::new(*name) {
                // SAFETY: the context is current and the program is ours.
                let at = unsafe { (self.f.get_uniform_location)(self.o.program, c.as_ptr()) };
                self.places.push((name, at));
            }
        }
    }

    fn compile(&self, kind: u32, text: &str) -> Option<u32> {
        let source = std::ffi::CString::new(text).ok()?;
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
                    "lanterna: edit preview: shader compile failed: {}",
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

    /// Frees everything held on the card. The context must be current.
    pub fn free(&mut self) {
        let f = &self.f;
        // SAFETY: the context is current; the objects are ours (zero ones are skipped).
        unsafe {
            if self.o.fbo != 0 {
                (f.delete_framebuffers)(1, &self.o.fbo);
            }
            for texture in [self.o.picture, self.o.curves] {
                if texture != 0 {
                    (f.delete_textures)(1, &texture);
                }
            }
            if self.o.vao != 0 {
                (f.delete_vertex_arrays)(1, &self.o.vao);
            }
            if self.o.program != 0 {
                (f.delete_program)(self.o.program);
            }
        }
        self.o = Objects::default();
        self.places.clear();
    }
}
