//! Test support: a surfaceless EGL context (Mesa's llvmpipe in CI), the few GL calls the checks
//! need, and the pictures the checks of the passes draw and compare.

use std::ffi::{CStr, c_void};
use std::path::PathBuf;

use lanterna_core::gl_pass::CHECK_CELLS;

use super::gl::{GlLoader, open, symbol};

const EGL_NONE: i32 = 0x3038;
const EGL_RENDERABLE_TYPE: i32 = 0x3040;
const EGL_SURFACE_TYPE: i32 = 0x3033;
const EGL_PBUFFER_BIT: i32 = 1;
const EGL_OPENGL_BIT: i32 = 8;
const EGL_OPENGL_ES3_BIT: i32 = 0x40;
const EGL_OPENGL_API: u32 = 0x30A2;
const EGL_OPENGL_ES_API: u32 = 0x30A0;
const EGL_PLATFORM_SURFACELESS_MESA: u32 = 0x31DD;
const EGL_CONTEXT_MAJOR_VERSION: i32 = 0x3098;
const EGL_CONTEXT_MINOR_VERSION: i32 = 0x30FB;
const EGL_CONTEXT_PROFILE_MASK: i32 = 0x30FD;
const EGL_CORE_PROFILE_BIT: i32 = 1;

/// The kind of context a check runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Flavour {
    /// Desktop OpenGL 3.2 core.
    Core32,
    /// OpenGL ES 3.0.
    Es30,
}

impl Flavour {
    pub(crate) const ALL: [Flavour; 2] = [Flavour::Core32, Flavour::Es30];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Flavour::Core32 => "gl32",
            Flavour::Es30 => "es30",
        }
    }
}

type GetPlatformDisplay = unsafe extern "C" fn(u32, *mut c_void, *const isize) -> *mut c_void;
type Initialize = unsafe extern "C" fn(*mut c_void, *mut i32, *mut i32) -> u32;
type BindApi = unsafe extern "C" fn(u32) -> u32;
type ChooseConfig =
    unsafe extern "C" fn(*mut c_void, *const i32, *mut *mut c_void, i32, *mut i32) -> u32;
type CreateContext =
    unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *const i32) -> *mut c_void;
type MakeCurrent = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *mut c_void) -> u32;
type DestroyContext = unsafe extern "C" fn(*mut c_void, *mut c_void) -> u32;
type Terminate = unsafe extern "C" fn(*mut c_void) -> u32;
type GetError = unsafe extern "C" fn() -> i32;

fn egl_function<F: Copy>(lib: *mut c_void, name: &CStr) -> Result<F, String> {
    assert_eq!(size_of::<F>(), size_of::<usize>());
    let address = symbol(lib, name).ok_or_else(|| format!("libEGL has no {name:?}"))?;
    // SAFETY: `F` is the function pointer type of the EGL prototype named.
    Ok(unsafe { std::mem::transmute_copy::<*mut c_void, F>(&address) })
}

/// A current context on a surfaceless display, gone when dropped.
pub(crate) struct TestContext {
    display: *mut c_void,
    context: *mut c_void,
    make_current: MakeCurrent,
    destroy_context: DestroyContext,
    terminate: Terminate,
    pub(crate) loader: GlLoader,
    pub(crate) gl: Gl,
}

impl TestContext {
    /// Makes a context of `flavour` current on this thread. The error says why none could be made.
    pub(crate) fn new(flavour: Flavour) -> Result<TestContext, String> {
        let lib = open(&[c"libEGL.so.1"]).ok_or("libEGL.so.1 not found")?;
        let get_error: GetError = egl_function(lib, c"eglGetError")?;
        let fail = |what: &str| {
            // SAFETY: `eglGetError` takes no argument.
            format!("{what} failed (EGL error {:#x})", unsafe { get_error() })
        };
        let get_display: GetPlatformDisplay = egl_function(lib, c"eglGetPlatformDisplay")?;
        let initialize: Initialize = egl_function(lib, c"eglInitialize")?;
        let bind_api: BindApi = egl_function(lib, c"eglBindAPI")?;
        let choose_config: ChooseConfig = egl_function(lib, c"eglChooseConfig")?;
        let create_context: CreateContext = egl_function(lib, c"eglCreateContext")?;
        let make_current: MakeCurrent = egl_function(lib, c"eglMakeCurrent")?;
        let destroy_context: DestroyContext = egl_function(lib, c"eglDestroyContext")?;
        let terminate: Terminate = egl_function(lib, c"eglTerminate")?;
        // SAFETY: plain EGL calls with valid arguments; the display is ours until `drop`.
        unsafe {
            let display = get_display(
                EGL_PLATFORM_SURFACELESS_MESA,
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            if display.is_null() {
                return Err(fail("eglGetPlatformDisplay(surfaceless)"));
            }
            let (mut major, mut minor) = (0, 0);
            if initialize(display, &mut major, &mut minor) == 0 {
                return Err(fail("eglInitialize"));
            }
            let (api, bit) = match flavour {
                Flavour::Core32 => (EGL_OPENGL_API, EGL_OPENGL_BIT),
                Flavour::Es30 => (EGL_OPENGL_ES_API, EGL_OPENGL_ES3_BIT),
            };
            let made = (|| {
                if bind_api(api) == 0 {
                    return Err(fail("eglBindAPI"));
                }
                let wanted = [
                    EGL_SURFACE_TYPE,
                    EGL_PBUFFER_BIT,
                    EGL_RENDERABLE_TYPE,
                    bit,
                    EGL_NONE,
                ];
                let (mut config, mut count) = (std::ptr::null_mut(), 0);
                if choose_config(display, wanted.as_ptr(), &mut config, 1, &mut count) == 0
                    || count == 0
                {
                    return Err(fail("eglChooseConfig"));
                }
                let attributes: Vec<i32> = match flavour {
                    Flavour::Core32 => vec![
                        EGL_CONTEXT_MAJOR_VERSION,
                        3,
                        EGL_CONTEXT_MINOR_VERSION,
                        2,
                        EGL_CONTEXT_PROFILE_MASK,
                        EGL_CORE_PROFILE_BIT,
                        EGL_NONE,
                    ],
                    Flavour::Es30 => vec![EGL_CONTEXT_MAJOR_VERSION, 3, EGL_NONE],
                };
                let context =
                    create_context(display, config, std::ptr::null_mut(), attributes.as_ptr());
                if context.is_null() {
                    return Err(fail("eglCreateContext"));
                }
                if make_current(display, std::ptr::null_mut(), std::ptr::null_mut(), context) == 0 {
                    let error = fail("eglMakeCurrent");
                    destroy_context(display, context);
                    return Err(error);
                }
                Ok(context)
            })();
            let context = match made {
                Ok(context) => context,
                Err(e) => {
                    terminate(display);
                    return Err(e);
                }
            };
            let loader = GlLoader::for_current_context();
            let Some(gl) = Gl::load(&loader) else {
                make_current(
                    display,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                );
                destroy_context(display, context);
                terminate(display);
                return Err("the context lacks a GL function the checks use".into());
            };
            Ok(TestContext {
                display,
                context,
                make_current,
                destroy_context,
                terminate,
                loader,
                gl,
            })
        }
    }

    /// `GL_VERSION` and `GL_RENDERER` of the context, for the log.
    pub(crate) fn describe(&self) -> String {
        let text = |name| {
            // SAFETY: `glGetString` answers a NUL-terminated string or null.
            let s = unsafe { (self.gl.get_string)(name) };
            if s.is_null() {
                String::new()
            } else {
                // SAFETY: non-null and NUL-terminated.
                unsafe { CStr::from_ptr(s.cast()) }
                    .to_string_lossy()
                    .into_owned()
            }
        };
        format!("{} / {}", text(0x1F02), text(0x1F01))
    }
}

impl Drop for TestContext {
    fn drop(&mut self) {
        // SAFETY: the display and the context were made in `new` on this thread.
        unsafe {
            (self.make_current)(
                self.display,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            (self.destroy_context)(self.display, self.context);
            (self.terminate)(self.display);
        }
    }
}

/// Makes a context for a check. When none can be made it fails on CI (a check that quietly does
/// not run proves nothing) and says so and returns `None` elsewhere.
pub(crate) fn context_or_skip(flavour: Flavour) -> Option<TestContext> {
    match TestContext::new(flavour) {
        Ok(context) => {
            eprintln!("{}: {}", flavour.name(), context.describe());
            Some(context)
        }
        Err(e) if std::env::var_os("CI").is_some() => {
            panic!(
                "{}: no EGL context, and CI must have one: {e}",
                flavour.name()
            )
        }
        Err(e) => {
            eprintln!("SKIPPED {}: no EGL context here: {e}", flavour.name());
            None
        }
    }
}

macro_rules! gl_calls {
    ($($field:ident = $name:literal : fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        /// The GL entry points the checks call.
        pub(crate) struct Gl {
            $(pub(crate) $field: unsafe extern "system" fn($($arg),*) $(-> $ret)?,)*
        }

        impl Gl {
            fn load(loader: &GlLoader) -> Option<Gl> {
                Some(Gl { $($field: loader.function($name)?,)* })
            }
        }
    };
}

gl_calls! {
    get_integerv = "glGetIntegerv": fn(u32, *mut i32);
    get_string = "glGetString": fn(u32) -> *const u8;
    is_enabled = "glIsEnabled": fn(u32) -> u8;
    enable = "glEnable": fn(u32);
    disable = "glDisable": fn(u32);
    viewport = "glViewport": fn(i32, i32, i32, i32);
    scissor = "glScissor": fn(i32, i32, i32, i32);
    clear_color = "glClearColor": fn(f32, f32, f32, f32);
    clear = "glClear": fn(u32);
    gen_textures = "glGenTextures": fn(i32, *mut u32);
    delete_textures = "glDeleteTextures": fn(i32, *const u32);
    bind_texture = "glBindTexture": fn(u32, u32);
    active_texture = "glActiveTexture": fn(u32);
    tex_image_2d = "glTexImage2D": fn(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void);
    gen_framebuffers = "glGenFramebuffers": fn(i32, *mut u32);
    delete_framebuffers = "glDeleteFramebuffers": fn(i32, *const u32);
    bind_framebuffer = "glBindFramebuffer": fn(u32, u32);
    framebuffer_texture_2d = "glFramebufferTexture2D": fn(u32, u32, u32, u32, i32);
    read_pixels = "glReadPixels": fn(i32, i32, i32, i32, u32, u32, *mut c_void);
    pixel_storei = "glPixelStorei": fn(u32, i32);
    bind_vertex_array = "glBindVertexArray": fn(u32);
    gen_vertex_arrays = "glGenVertexArrays": fn(i32, *mut u32);
}

const FRAMEBUFFER: u32 = 0x8D40;
const TEXTURE_2D: u32 = 0x0DE1;

/// A colour framebuffer of RGBA8 the passes draw into, with its texture.
pub(crate) struct Canvas {
    pub(crate) fbo: u32,
    texture: u32,
    pub(crate) size: (i32, i32),
}

impl Canvas {
    pub(crate) fn new(gl: &Gl, size: (i32, i32)) -> Canvas {
        let (mut texture, mut fbo) = (0, 0);
        // SAFETY: the context is current; the pointers are valid.
        unsafe {
            (gl.gen_textures)(1, &mut texture);
            (gl.bind_texture)(TEXTURE_2D, texture);
            (gl.tex_image_2d)(
                TEXTURE_2D,
                0,
                0x8058,
                size.0,
                size.1,
                0,
                0x1908,
                0x1401,
                std::ptr::null(),
            );
            (gl.gen_framebuffers)(1, &mut fbo);
            (gl.bind_framebuffer)(FRAMEBUFFER, fbo);
            (gl.framebuffer_texture_2d)(FRAMEBUFFER, 0x8CE0, TEXTURE_2D, texture, 0);
            (gl.bind_texture)(TEXTURE_2D, 0);
            (gl.bind_framebuffer)(FRAMEBUFFER, 0);
        }
        Canvas { fbo, texture, size }
    }

    /// Fills the rectangle (x, y, width, height; y from the first row) with `colour`.
    pub(crate) fn paint(&self, gl: &Gl, rect: (i32, i32, i32, i32), colour: [u8; 3]) {
        let [r, g, b] = colour.map(|c| f32::from(c) / 255.0);
        // SAFETY: the context is current and the framebuffer is ours.
        unsafe {
            (gl.bind_framebuffer)(FRAMEBUFFER, self.fbo);
            (gl.enable)(0x0C11);
            (gl.scissor)(rect.0, rect.1, rect.2, rect.3);
            (gl.clear_color)(r, g, b, 1.0);
            (gl.clear)(0x4000);
            (gl.disable)(0x0C11);
            (gl.bind_framebuffer)(FRAMEBUFFER, 0);
        }
    }

    /// The pixels as RGBA rows, the first row at the bottom (as OpenGL has it).
    pub(crate) fn read(&self, gl: &Gl) -> Vec<u8> {
        let mut pixels = vec![0u8; (self.size.0 * self.size.1 * 4) as usize];
        // SAFETY: the context is current; `pixels` holds the whole picture.
        unsafe {
            (gl.bind_framebuffer)(FRAMEBUFFER, self.fbo);
            (gl.pixel_storei)(0x0D05, 1);
            (gl.read_pixels)(
                0,
                0,
                self.size.0,
                self.size.1,
                0x1908,
                0x1401,
                pixels.as_mut_ptr().cast(),
            );
            (gl.bind_framebuffer)(FRAMEBUFFER, 0);
        }
        pixels
    }

    pub(crate) fn delete(&self, gl: &Gl) {
        // SAFETY: the context is current; the objects are ours.
        unsafe {
            (gl.delete_framebuffers)(1, &self.fbo);
            (gl.delete_textures)(1, &self.texture);
        }
    }
}

/// Paints the synthetic picture into the framebuffer `canvas` a pass hands to mpv, the way mpv
/// draws it: its first row (y = 0) is the top of the picture.
pub(crate) fn paint_cells(gl: &Gl, canvas: &Canvas) {
    let (w, h) = canvas.size;
    for (row, colours) in CHECK_CELLS.iter().enumerate() {
        for (col, colour) in colours.iter().enumerate() {
            let (x0, x1) = (col as i32 * w / 4, (col as i32 + 1) * w / 4);
            let (y0, y1) = (row as i32 * h / 2, (row as i32 + 1) * h / 2);
            canvas.paint(gl, (x0, y0, x1 - x0, y1 - y0), *colour);
        }
    }
}

/// A framebuffer that is not a canvas of ours: wraps an id a pass handed out.
pub(crate) fn borrowed_canvas(fbo: u32, size: (i32, i32)) -> Canvas {
    Canvas {
        fbo,
        texture: 0,
        size,
    }
}

/// How two pictures differ.
#[derive(Debug)]
pub(crate) struct Difference {
    /// The largest difference of a channel value.
    pub(crate) most: u8,
    /// Channel values that are not equal, over all channel values.
    pub(crate) share: f64,
}

pub(crate) fn difference(a: &[u8], b: &[u8]) -> Difference {
    assert_eq!(a.len(), b.len());
    let (mut most, mut unequal) = (0u8, 0usize);
    for (x, y) in a.iter().zip(b) {
        let d = x.abs_diff(*y);
        most = most.max(d);
        unequal += usize::from(d != 0);
    }
    Difference {
        most,
        share: unequal as f64 / a.len().max(1) as f64,
    }
}

/// Where the checks write the old, the new and the difference picture: `LANTERNA_GL_PARITY_OUT`,
/// else a folder under the temporary one.
pub(crate) fn output_dir() -> PathBuf {
    let dir = std::env::var_os("LANTERNA_GL_PARITY_OUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("lanterna-gl-parity"));
    std::fs::create_dir_all(&dir).expect("an output folder");
    dir
}

/// Writes `pixels` (RGBA, first row at the bottom) as a PNG with the top row first.
fn write_png(path: &std::path::Path, size: (i32, i32), pixels: &[u8]) {
    let row = size.0 as usize * 4;
    let top_first: Vec<u8> = pixels.chunks(row).rev().flatten().copied().collect();
    let file = std::io::BufWriter::new(std::fs::File::create(path).expect("a PNG file"));
    let mut encoder = png::Encoder::new(file, size.0 as u32, size.1 as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut w| w.write_image_data(&top_first))
        .expect("a PNG");
}

/// Saves `name`-old, -new and -diff (the difference times 32, opaque) under [`output_dir`].
pub(crate) fn save_comparison(name: &str, size: (i32, i32), old: &[u8], new: &[u8]) {
    let dir = output_dir();
    write_png(&dir.join(format!("{name}-old.png")), size, old);
    write_png(&dir.join(format!("{name}-new.png")), size, new);
    let diff: Vec<u8> = old
        .chunks(4)
        .zip(new.chunks(4))
        .flat_map(|(a, b)| {
            let d = |i: usize| a[i].abs_diff(b[i]).saturating_mul(32);
            [d(0), d(1), d(2), 255]
        })
        .collect();
    write_png(&dir.join(format!("{name}-diff.png")), size, &diff);
}

/// The most that two draws of the same picture through the same driver may differ: the old and the
/// new pass compile the same text and set the same values, so the result is expected to be
/// identical; one step of a channel is allowed for a driver that rounds a uniform differently, and
/// no more than 0.1 percent of the values may differ at all.
pub(crate) const MOST: u8 = 1;
pub(crate) const SHARE: f64 = 0.001;

/// Fails unless `old` and `new` agree within [`MOST`] and [`SHARE`]; saves the pictures first, so
/// they are there to look at also when it fails.
#[track_caller]
pub(crate) fn assert_same(name: &str, size: (i32, i32), old: &[u8], new: &[u8]) {
    save_comparison(name, size, old, new);
    let d = difference(old, new);
    eprintln!("{name}: most {} share {:.5}", d.most, d.share);
    assert!(
        d.most <= MOST && d.share <= SHARE,
        "{name}: the new pass differs from the old one: {d:?}"
    );
}

/// The pixel at (`x`, `row`) of a picture `width` wide, first row at the bottom.
pub(crate) fn pixel(pixels: &[u8], width: i32, x: i32, row: i32) -> [u8; 3] {
    let i = ((row * width + x) * 4) as usize;
    [pixels[i], pixels[i + 1], pixels[i + 2]]
}

/// Whether the picture shows at least `kinds` different colours: a check that two blank pictures
/// are equal proves nothing.
pub(crate) fn colours_in(pixels: &[u8]) -> usize {
    let mut seen = std::collections::HashSet::new();
    for p in pixels.chunks(4) {
        seen.insert([p[0] >> 4, p[1] >> 4, p[2] >> 4]);
    }
    seen.len()
}
