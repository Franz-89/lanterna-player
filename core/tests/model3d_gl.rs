//! The OpenGL model renderer on a real context: a pixel test that needs no files, and a render of
//! the models in `samples/models/` to PNGs for a human to look at.
//!
//! Windows only (a hidden window with a WGL 3.2 core context). With no GL context available every
//! test says so and passes, so it is safe on a machine without a GPU.
//!
//! - `cargo test -p lanterna-core --test model3d_gl -- --nocapture` runs the pixel tests.
//! - `LANTERNA_RENDER_OUT=samples/_render cargo test -p lanterna-core --release --test model3d_gl
//!   render_samples -- --ignored --nocapture` writes the PNGs and prints the times (`LANTERNA_MODELS`
//!   points at another model folder).
#![cfg(windows)]
#![allow(unsafe_code)]

mod common;

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::time::Instant;

use glow::HasContext;
use lanterna_core::model3d::gl::GlRenderer;
use lanterna_core::model3d::math::{Vec3, look_at, perspective};
use lanterna_core::model3d::{
    self, AlphaMode, BACKGROUND, Bounds, DecodedTexture, DepthRange, Material, ModelFormat,
    ModelFrame, ModelLayers, OrbitCamera, Part, Scene, UpAxis, Vertex,
};
use windows::Win32::Foundation::{HINSTANCE, HWND};
use windows::Win32::Graphics::Gdi::{GetDC, HDC};
use windows::Win32::Graphics::OpenGL::{
    ChoosePixelFormat, HGLRC, PFD_DOUBLEBUFFER, PFD_DRAW_TO_WINDOW, PFD_MAIN_PLANE,
    PFD_SUPPORT_OPENGL, PFD_TYPE_RGBA, PIXELFORMATDESCRIPTOR, SetPixelFormat, wglCreateContext,
    wglDeleteContext, wglGetProcAddress, wglMakeCurrent,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW,
};
use windows::core::{PCSTR, w};

/// A hidden window with an OpenGL 3.2 core context, current on the calling thread.
struct Context {
    window: HWND,
    rc: HGLRC,
    gl: glow::Context,
}

impl Context {
    fn new() -> Result<Self, String> {
        Self::with_profile(false)
    }

    /// An OpenGL ES 3.0 context (the driver must offer `WGL_EXT_create_context_es_profile`).
    fn new_es() -> Result<Self, String> {
        Self::with_profile(true)
    }

    fn with_profile(es: bool) -> Result<Self, String> {
        // SAFETY: plain Win32 and WGL calls on a window created here, on this thread.
        unsafe {
            let module = GetModuleHandleW(None).map_err(|e| e.to_string())?;
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("lanterna model3d gl test"),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                64,
                64,
                None,
                None,
                Some(HINSTANCE(module.0)),
                None,
            )
            .map_err(|e| format!("cannot create a window: {e}"))?;
            let dc: HDC = GetDC(Some(window));
            let pfd = PIXELFORMATDESCRIPTOR {
                nSize: size_of::<PIXELFORMATDESCRIPTOR>() as u16,
                nVersion: 1,
                dwFlags: PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER,
                iPixelType: PFD_TYPE_RGBA,
                cColorBits: 32,
                cDepthBits: 24,
                iLayerType: PFD_MAIN_PLANE.0 as u8,
                ..Default::default()
            };
            let format = ChoosePixelFormat(dc, &pfd);
            if format == 0 || SetPixelFormat(dc, format, &pfd).is_err() {
                let _ = DestroyWindow(window);
                return Err("no pixel format".into());
            }
            // A legacy context first: it is what gives access to `wglCreateContextAttribsARB`.
            let legacy = wglCreateContext(dc).map_err(|e| format!("no legacy context: {e}"))?;
            wglMakeCurrent(dc, legacy).map_err(|e| format!("cannot make it current: {e}"))?;
            let create = wglGetProcAddress(windows::core::s!("wglCreateContextAttribsARB"));
            let Some(create) = create else {
                let _ = wglMakeCurrent(dc, HGLRC::default());
                let _ = wglDeleteContext(legacy);
                let _ = DestroyWindow(window);
                return Err("wglCreateContextAttribsARB is missing".into());
            };
            type CreateAttribs = unsafe extern "system" fn(HDC, HGLRC, *const i32) -> HGLRC;
            let create: CreateAttribs = std::mem::transmute(create);
            // WGL_CONTEXT_MAJOR/MINOR_VERSION_ARB, PROFILE_MASK (core, or ES2 for any ES 2+), end.
            let attributes = if es {
                [0x2091, 3, 0x2092, 0, 0x9126, 0x0004, 0]
            } else {
                [0x2091, 3, 0x2092, 2, 0x9126, 0x0001, 0]
            };
            let rc = create(dc, HGLRC::default(), attributes.as_ptr());
            let _ = wglMakeCurrent(dc, HGLRC::default());
            let _ = wglDeleteContext(legacy);
            if rc.0.is_null() {
                let _ = DestroyWindow(window);
                return Err("the driver gives no such OpenGL context".into());
            }
            wglMakeCurrent(dc, rc).map_err(|e| format!("cannot make it current: {e}"))?;
            let opengl = LoadLibraryW(w!("opengl32.dll")).map_err(|e| e.to_string())?;
            let gl = glow::Context::from_loader_function_cstr(|name| loader(opengl, name));
            Ok(Self { window, rc, gl })
        }
    }

    fn proc(&self) -> impl FnMut(&str) -> *const c_void {
        // SAFETY: `opengl32.dll` stays loaded for the life of the process.
        let opengl = unsafe { LoadLibraryW(w!("opengl32.dll")) }.expect("opengl32");
        move |name: &str| {
            let name = std::ffi::CString::new(name).unwrap();
            loader(opengl, &name)
        }
    }
}

fn loader(opengl: windows::Win32::Foundation::HMODULE, name: &std::ffi::CStr) -> *const c_void {
    // SAFETY: `name` is NUL-terminated; both lookups tolerate unknown names.
    unsafe {
        let name = PCSTR(name.as_ptr().cast());
        match wglGetProcAddress(name) {
            // wglGetProcAddress answers 0, 1, 2, 3 or -1 for "not here".
            Some(p) if !matches!(p as usize, 0..=3) && p as usize != usize::MAX => {
                p as *const c_void
            }
            _ => GetProcAddress(opengl, name).map_or(std::ptr::null(), |p| p as *const c_void),
        }
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: the context and the window were made in `new`, on this thread.
        unsafe {
            let _ = wglMakeCurrent(HDC::default(), HGLRC::default());
            let _ = wglDeleteContext(self.rc);
            let _ = DestroyWindow(self.window);
        }
    }
}

/// An offscreen RGBA8 framebuffer the pictures are drawn into and read from.
struct Canvas {
    fbo: glow::Framebuffer,
    texture: glow::Texture,
    width: u32,
    height: u32,
}

impl Canvas {
    fn new(gl: &glow::Context, width: u32, height: u32) -> Self {
        Self::with_format(
            gl,
            width,
            height,
            glow::RGBA8,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
        )
    }

    fn with_format(
        gl: &glow::Context,
        width: u32,
        height: u32,
        internal: u32,
        format: u32,
        ty: u32,
    ) -> Self {
        // SAFETY: the context is current.
        unsafe {
            let texture = gl.create_texture().unwrap();
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                internal as i32,
                width as i32,
                height as i32,
                0,
                format,
                ty,
                glow::PixelUnpackData::Slice(None),
            );
            let fbo = gl.create_framebuffer().unwrap();
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(texture),
                0,
            );
            assert_eq!(
                gl.check_framebuffer_status(glow::FRAMEBUFFER),
                glow::FRAMEBUFFER_COMPLETE
            );
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            Self {
                fbo,
                texture,
                width,
                height,
            }
        }
    }

    fn id(&self) -> u32 {
        self.fbo.0.get()
    }

    /// The pixels, first row at the bottom (OpenGL's order).
    fn read(&self, gl: &glow::Context) -> Vec<u8> {
        // SAFETY: the context is current; the buffer is the size `read_pixels` writes.
        unsafe {
            let mut pixels = vec![0u8; (self.width * self.height * 4) as usize];
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(self.fbo));
            gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
            gl.read_pixels(
                0,
                0,
                self.width as i32,
                self.height as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut pixels)),
            );
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, None);
            pixels
        }
    }

    fn delete(&self, gl: &glow::Context) {
        // SAFETY: the context is current; the objects are ours.
        unsafe {
            gl.delete_framebuffer(self.fbo);
            gl.delete_texture(self.texture);
        }
    }
}

fn pixel(pixels: &[u8], width: u32, x: u32, y_from_bottom: u32) -> [u8; 4] {
    let i = ((y_from_bottom * width + x) * 4) as usize;
    pixels[i..i + 4].try_into().unwrap()
}

fn near(a: [u8; 4], b: [u8; 3], tolerance: i32) -> bool {
    (0..3).all(|k| (i32::from(a[k]) - i32::from(b[k])).abs() <= tolerance)
}

fn background_bytes() -> [u8; 3] {
    BACKGROUND.map(|c| (c * 255.0 + 0.5) as u8)
}

fn vertex(position: [f32; 3], color: [u8; 4]) -> Vertex {
    Vertex {
        position,
        normal: [0.0, 0.0, 1.0],
        uv: [0.0, 0.0],
        color,
    }
}

fn scene_of(vertices: Vec<Vertex>, indices: Vec<u32>, materials: Vec<Material>) -> Scene {
    let bounds = Bounds::from_vertices(&vertices);
    Scene {
        format: ModelFormat::Stl,
        parts: vec![Part {
            first_index: 0,
            index_count: indices.len() as u32,
            material: if materials.is_empty() { None } else { Some(0) },
        }],
        vertices,
        indices,
        materials,
        textures: vec![],
        bounds,
        up: UpAxis::Y,
        warnings: vec![],
        vertex_colors: false,
    }
}

/// Looks down -Z from z = 3 at the origin, 60 degrees, GL depth range.
fn front_frame(aspect: f64, wireframe: bool) -> ModelFrame {
    let eye = [0.0, 0.0, 3.0];
    ModelFrame {
        view: look_at(Vec3::from_f32(eye), Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0)),
        projection: perspective(1.0, aspect, 0.1, 20.0, DepthRange::MinusOneToOne),
        eye,
        light: [0.0, 0.0, 1.0],
        wireframe,
        layers: ModelLayers::ALL,
    }
}

/// The unit vector from the model to the light for a camera, as the player computes it.
fn light_of(view: &[f32; 16]) -> [f32; 3] {
    let row = |r: usize| {
        [
            f64::from(view[r]),
            f64::from(view[4 + r]),
            f64::from(view[8 + r]),
        ]
    };
    let (right, up, back) = (row(0), row(1), row(2));
    let v: [f64; 3] = std::array::from_fn(|k| back[k] + 0.5 * up[k] - 0.4 * right[k]);
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    [
        (v[0] / len) as f32,
        (v[1] / len) as f32,
        (v[2] / len) as f32,
    ]
}

fn orbit_frame(scene: &Scene, aspect: f64, wireframe: bool) -> ModelFrame {
    let camera = OrbitCamera::new(&scene.bounds, scene.up, aspect);
    let view = camera.view_matrix();
    ModelFrame {
        view,
        projection: camera.projection_matrix(aspect, DepthRange::MinusOneToOne),
        eye: camera.eye_position(),
        light: light_of(&view),
        wireframe,
        layers: ModelLayers::ALL,
    }
}

macro_rules! context_or_skip {
    () => {
        match Context::new() {
            Ok(context) => context,
            Err(why) => {
                eprintln!("SKIPPED: no OpenGL 3.2 context here ({why})");
                return;
            }
        }
    };
}

#[test]
fn a_coloured_triangle_lands_where_it_should_and_the_state_is_put_back() {
    let context = context_or_skip!();
    check_triangle(&context, false);
}

#[test]
fn a_float_or_ten_bit_host_framebuffer_takes_the_picture() {
    let context = context_or_skip!();
    let gl = &context.gl;
    let (w, h) = (64u32, 48u32);
    // SAFETY: the context is current on this thread for the whole test.
    unsafe {
        let mut renderer = GlRenderer::new(context.proc()).expect("renderer");
        let scene = scene_of(
            vec![
                vertex([0.0, 1.2, 0.0], [255, 0, 0, 255]),
                vertex([-1.0, 0.1, 0.0], [255, 0, 0, 255]),
                vertex([1.0, 0.1, 0.0], [255, 0, 0, 255]),
            ],
            vec![0, 1, 2],
            vec![],
        );
        renderer.set_scene(&scene).unwrap();
        for (name, internal, ty) in [
            ("RGBA16F", glow::RGBA16F, glow::HALF_FLOAT),
            (
                "RGB10_A2",
                glow::RGB10_A2,
                glow::UNSIGNED_INT_2_10_10_10_REV,
            ),
            ("SRGB8_ALPHA8", glow::SRGB8_ALPHA8, glow::UNSIGNED_BYTE),
        ] {
            let canvas = Canvas::with_format(gl, w, h, internal, glow::RGBA, ty);
            renderer
                .draw(
                    &front_frame(f64::from(w) / f64::from(h), false),
                    canvas.id(),
                    w,
                    h,
                )
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(gl.get_error(), glow::NO_ERROR, "{name}");
            let pixels = canvas.read(gl);
            let upper = pixel(&pixels, w, w / 2, h * 2 / 3);
            let lower = pixel(&pixels, w, w / 2, h / 8);
            // The sRGB target decodes the bytes on read; only the unencoded ones are compared.
            if internal != glow::SRGB8_ALPHA8 {
                assert!(upper[0] > 100 && upper[1] < 90, "{name}: upper {upper:?}");
                assert!(
                    near(lower, background_bytes(), 3),
                    "{name}: lower {lower:?}"
                );
            } else {
                assert!(
                    upper[0] > lower[0],
                    "{name}: upper {upper:?} lower {lower:?}"
                );
            }
            canvas.delete(gl);
        }
        renderer.delete();
    }
}

#[test]
fn the_same_on_an_opengl_es_context() {
    let context = match Context::new_es() {
        Ok(context) => context,
        Err(why) => {
            eprintln!("SKIPPED: no OpenGL ES 3.0 context here ({why})");
            return;
        }
    };
    check_triangle(&context, true);
    check_wireframe(&context);
}

#[test]
fn wireframe_draws_edges_over_hidden_faces() {
    let context = context_or_skip!();
    check_wireframe(&context);
}

fn check_wireframe(context: &Context) {
    let gl = &context.gl;
    let (w, h) = (64u32, 64u32);
    let canvas = Canvas::new(gl, w, h);
    // SAFETY: the context is current on this thread for the whole test.
    unsafe {
        let mut renderer = GlRenderer::new(context.proc()).expect("renderer");
        eprintln!(
            "wireframe on {} (embedded: {})",
            gl.get_parameter_string(glow::VERSION),
            renderer.is_embedded()
        );
        let scene = scene_of(
            vec![
                vertex([-1.0, -1.0, 0.0], [255; 4]),
                vertex([1.0, -1.0, 0.0], [255; 4]),
                vertex([0.0, 1.0, 0.0], [255; 4]),
            ],
            vec![0, 1, 2],
            vec![],
        );
        renderer.set_scene(&scene).unwrap();
        renderer
            .draw(&front_frame(1.0, true), canvas.id(), w, h)
            .unwrap();
        assert_eq!(gl.get_error(), glow::NO_ERROR);
        let pixels = canvas.read(gl);
        // The inside of the triangle is the background; the bottom edge is a light line.
        let inside = pixel(&pixels, w, w / 2, h / 2);
        assert!(near(inside, background_bytes(), 2), "inside {inside:?}");
        let lit = (0..h).any(|y| pixel(&pixels, w, w / 2, y)[0] > 120);
        assert!(lit, "no edge found in the middle column");
        renderer.delete();
    }
    canvas.delete(gl);
}

fn check_triangle(context: &Context, es: bool) {
    let gl = &context.gl;
    let (w, h) = (64u32, 48u32);
    let canvas = Canvas::new(gl, w, h);
    // SAFETY: the context is current on this thread for the whole test.
    unsafe {
        let mut renderer = GlRenderer::new(context.proc()).expect("renderer");
        // A triangle in the upper half: red top corner, green bottom corners (vertex colours multiply
        // the white default material). Counter-clockwise from the front.
        let scene = scene_of(
            vec![
                vertex([0.0, 1.2, 0.0], [255, 0, 0, 255]),
                vertex([-1.0, 0.1, 0.0], [255, 0, 0, 255]),
                vertex([1.0, 0.1, 0.0], [255, 0, 0, 255]),
            ],
            vec![0, 1, 2],
            vec![],
        );
        renderer.set_scene(&scene).expect("upload");

        // Put the state the host might have into the context, then check it comes back.
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.viewport(3, 5, 7, 9);
        gl.enable(glow::SCISSOR_TEST);
        gl.scissor(1, 2, 3, 4);
        gl.enable(glow::CULL_FACE);
        gl.disable(glow::DEPTH_TEST);
        gl.enable(glow::BLEND);
        gl.blend_func_separate(glow::ONE, glow::ZERO, glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
        gl.clear_color(0.25, 0.5, 0.75, 1.0);
        gl.color_mask(true, false, true, true);
        gl.use_program(None);
        // Switches a draw must not trip over, and must put back.
        gl.enable(glow::RASTERIZER_DISCARD);
        gl.enable(glow::SAMPLE_ALPHA_TO_COVERAGE);
        gl.enable(glow::SAMPLE_COVERAGE);
        gl.blend_equation_separate(glow::FUNC_REVERSE_SUBTRACT, glow::FUNC_SUBTRACT);
        gl.depth_range_f32(0.3, 0.4);
        if !es {
            gl.enable(glow::COLOR_LOGIC_OP);
            gl.enable(glow::PRIMITIVE_RESTART);
            gl.enable(glow::FRAMEBUFFER_SRGB);
            gl.polygon_mode(glow::FRONT_AND_BACK, glow::LINE);
        }
        let before = snapshot(gl, es);

        renderer
            .draw(
                &front_frame(f64::from(w) / f64::from(h), false),
                canvas.id(),
                w,
                h,
            )
            .expect("draw");
        assert_eq!(snapshot(gl, es), before, "the draw changed the GL state");
        assert_eq!(gl.get_error(), glow::NO_ERROR);

        let pixels = canvas.read(gl);
        // Orientation: the triangle is in the upper half of the picture, so in the rows far from
        // the bottom of the buffer. Its apex pixel is red, the corner below the base is background.
        let upper = pixel(&pixels, w, w / 2, h * 2 / 3);
        let lower = pixel(&pixels, w, w / 2, h / 8);
        assert!(
            upper[0] > 100 && upper[1] < 90 && upper[2] < 90,
            "upper {upper:?}: the triangle is red"
        );
        assert!(
            near(lower, background_bytes(), 2),
            "lower {lower:?}: background"
        );
        assert_eq!(pixel(&pixels, w, 1, h - 2)[3], 255);

        // The same picture for a top-row-first target is the mirror image.
        renderer
            .draw_flipped(
                &front_frame(f64::from(w) / f64::from(h), false),
                canvas.id(),
                w,
                h,
            )
            .expect("draw flipped");
        let flipped = canvas.read(gl);
        let upper = pixel(&flipped, w, w / 2, h * 2 / 3);
        let lower = pixel(&flipped, w, w / 2, h / 3);
        assert!(
            near(upper, background_bytes(), 2),
            "flipped upper {upper:?}"
        );
        assert!(lower[0] > 100 && lower[1] < 90, "flipped lower {lower:?}");

        renderer.delete();
    }
    canvas.delete(gl);
}

/// The values a draw must leave alone.
fn snapshot(gl: &glow::Context, es: bool) -> Vec<i32> {
    // SAFETY: the context is current.
    unsafe {
        let mut v = Vec::new();
        for p in [
            glow::DRAW_FRAMEBUFFER_BINDING,
            glow::READ_FRAMEBUFFER_BINDING,
            glow::CURRENT_PROGRAM,
            glow::VERTEX_ARRAY_BINDING,
            glow::ARRAY_BUFFER_BINDING,
            glow::UNIFORM_BUFFER_BINDING,
            glow::TEXTURE_BINDING_2D,
            glow::ACTIVE_TEXTURE,
            glow::DEPTH_FUNC,
            glow::BLEND_SRC_RGB,
            glow::BLEND_DST_RGB,
            glow::BLEND_SRC_ALPHA,
            glow::BLEND_DST_ALPHA,
            glow::RENDERBUFFER_BINDING,
            glow::UNPACK_ALIGNMENT,
        ] {
            v.push(gl.get_parameter_i32(p));
        }
        for cap in [
            glow::SCISSOR_TEST,
            glow::CULL_FACE,
            glow::DEPTH_TEST,
            glow::BLEND,
            glow::STENCIL_TEST,
            glow::POLYGON_OFFSET_FILL,
        ] {
            v.push(i32::from(gl.is_enabled(cap)));
        }
        let mut four = [0; 4];
        gl.get_parameter_i32_slice(glow::VIEWPORT, &mut four);
        v.extend(four);
        gl.get_parameter_i32_slice(glow::SCISSOR_BOX, &mut four);
        v.extend(four);
        v.extend(
            gl.get_parameter_bool_array::<4>(glow::COLOR_WRITEMASK)
                .map(i32::from),
        );
        let mut c = [0.0f32; 4];
        gl.get_parameter_f32_slice(glow::COLOR_CLEAR_VALUE, &mut c);
        v.extend(c.map(|x| (x * 1000.0) as i32));
        v.push(i32::from(gl.get_parameter_bool(glow::DEPTH_WRITEMASK)));
        if !es {
            let mut mode = [0; 2];
            gl.get_parameter_i32_slice(glow::POLYGON_MODE, &mut mode);
            v.extend(mode);
            for cap in [
                glow::COLOR_LOGIC_OP,
                glow::PRIMITIVE_RESTART,
                glow::FRAMEBUFFER_SRGB,
            ] {
                v.push(i32::from(gl.is_enabled(cap)));
            }
        }
        for cap in [
            glow::RASTERIZER_DISCARD,
            glow::SAMPLE_ALPHA_TO_COVERAGE,
            glow::SAMPLE_COVERAGE,
        ] {
            v.push(i32::from(gl.is_enabled(cap)));
        }
        v.push(gl.get_parameter_i32(glow::BLEND_EQUATION_RGB));
        v.push(gl.get_parameter_i32(glow::BLEND_EQUATION_ALPHA));
        let mut range = [0.0f32; 2];
        gl.get_parameter_f32_slice(glow::DEPTH_RANGE, &mut range);
        v.extend(range.map(|x| (x * 1000.0) as i32));
        for i in 0..2 {
            v.push(gl.get_parameter_indexed_i32(glow::UNIFORM_BUFFER_BINDING, i));
        }
        v
    }
}

#[test]
fn a_back_facing_triangle_is_not_black_and_blending_mixes_with_the_background() {
    let context = context_or_skip!();
    let gl = &context.gl;
    let (w, h) = (48u32, 48u32);
    let canvas = Canvas::new(gl, w, h);
    // SAFETY: the context is current on this thread for the whole test.
    unsafe {
        let mut renderer = GlRenderer::new(context.proc()).expect("renderer");
        // Clockwise from the front, with a normal that points away from the eye: an inside-out file.
        let back = |color| Vertex {
            normal: [0.0, 0.0, -1.0],
            ..vertex([0.0; 3], color)
        };
        let mut vertices = vec![back([255; 4]), back([255; 4]), back([255; 4])];
        vertices[0].position = [-1.0, -1.0, 0.0];
        vertices[1].position = [0.0, 1.0, 0.0];
        vertices[2].position = [1.0, -1.0, 0.0];
        let scene = scene_of(vertices, vec![0, 1, 2], vec![]);
        renderer.set_scene(&scene).unwrap();
        renderer
            .draw(&front_frame(1.0, false), canvas.id(), w, h)
            .unwrap();
        let p = pixel(&canvas.read(gl), w, w / 2, h / 2);
        assert!(
            p[0] > 100 && p[1] > 100 && p[2] > 100,
            "an inside-out triangle shows lit, got {p:?}"
        );

        // A half transparent white triangle over the background is between the two.
        let glass = Material {
            base_color: [1.0, 1.0, 1.0, 0.5],
            alpha: AlphaMode::Blend,
            ..Material::default()
        };
        let scene = scene_of(scene.vertices.clone(), vec![0, 1, 2], vec![glass]);
        renderer.set_scene(&scene).unwrap();
        renderer
            .draw(&front_frame(1.0, false), canvas.id(), w, h)
            .unwrap();
        let mixed = pixel(&canvas.read(gl), w, w / 2, h / 2);
        let bg = background_bytes();
        assert!(
            mixed[0] > bg[0] + 20 && mixed[0] < p[0],
            "mixed {mixed:?} between {bg:?} and {p:?}"
        );
        renderer.delete();
    }
    canvas.delete(gl);
}

/// The CPU still picture (`model3d::render_frame`, what the recent list shows for a model) copies the
/// shader's lighting: two spheres, a rough one and a metal one, must look like the GPU's picture.
#[test]
fn the_cpu_still_looks_like_the_gpu_picture() {
    let context = context_or_skip!();
    let gl = &context.gl;
    let (w, h) = (160u32, 90u32);
    let canvas = Canvas::new(gl, w, h);
    let (rings, segments) = (40usize, 64usize);
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut parts = Vec::new();
    for (k, centre) in [-1.3f32, 1.3].into_iter().enumerate() {
        let base = vertices.len() as u32;
        let first_index = indices.len() as u32;
        for r in 0..=rings {
            let phi = std::f32::consts::PI * r as f32 / rings as f32;
            for sg in 0..=segments {
                let theta = std::f32::consts::TAU * sg as f32 / segments as f32;
                let n = [phi.sin() * theta.cos(), phi.cos(), phi.sin() * theta.sin()];
                vertices.push(Vertex {
                    position: [centre + n[0], n[1], n[2]],
                    normal: n,
                    uv: [0.0; 2],
                    color: [255; 4],
                });
            }
        }
        for r in 0..rings as u32 {
            for sg in 0..segments as u32 {
                let a = base + r * (segments as u32 + 1) + sg;
                let b = a + segments as u32 + 1;
                indices.extend([a, b, a + 1, a + 1, b, b + 1]);
            }
        }
        parts.push(Part {
            first_index,
            index_count: indices.len() as u32 - first_index,
            material: Some(k as u32),
        });
    }
    let materials = vec![
        Material::default(),
        Material {
            base_color: [0.9, 0.55, 0.2, 1.0],
            metallic: 1.0,
            roughness: 0.3,
            ..Material::default()
        },
    ];
    let mut scene = scene_of(vertices, indices, materials);
    scene.parts = parts;
    let frame = orbit_frame(&scene, f64::from(w) / f64::from(h), false);

    // SAFETY: the context is current on this thread for the whole test.
    let gpu = unsafe {
        let mut renderer = GlRenderer::new(context.proc()).expect("renderer");
        renderer.set_scene(&scene).unwrap();
        renderer.draw(&frame, canvas.id(), w, h).unwrap();
        let pixels = canvas.read(gl);
        renderer.delete();
        pixels
    };
    canvas.delete(gl);
    let cpu = model3d::render_frame(&scene, &frame, w, h);

    let (mut total, mut far, mut lit) = (0u64, 0usize, 0usize);
    for y in 0..h {
        for x in 0..w {
            let g = pixel(&gpu, w, x, h - 1 - y);
            let c = &cpu.rgb[((y * w + x) * 3) as usize..][..3];
            let worst = (0..3)
                .map(|k| (i32::from(g[k]) - i32::from(c[k])).abs())
                .max()
                .unwrap();
            total += (0..3)
                .map(|k| (i32::from(g[k]) - i32::from(c[k])).unsigned_abs() as u64)
                .sum::<u64>();
            far += usize::from(worst > 40);
            lit += usize::from(!near(g, background_bytes(), 3));
        }
    }
    let mean = total as f64 / f64::from(w * h * 3);
    eprintln!(
        "cpu against gpu: mean difference {mean:.2}, {far} pixels off by more than 40, {lit} lit"
    );
    assert!(lit > 1500, "the spheres are on the picture");
    assert!(mean < 3.0, "mean difference {mean:.2}");
    assert!(far * 50 < lit, "{far} of {lit} lit pixels are far off");
}

#[test]
fn a_texture_bigger_than_the_gpu_takes_is_shrunk_not_refused() {
    let context = context_or_skip!();
    // SAFETY: the context is current on this thread for the whole test.
    unsafe {
        let mut renderer = GlRenderer::new(context.proc()).expect("renderer");
        let mut scene = scene_of(vec![vertex([0.0; 3], [255; 4])], vec![0, 0, 0], vec![]);
        scene.textures.push(model3d::Texture {
            source: model3d::TextureSource::Embedded {
                bytes: Vec::new().into(),
                mime: None,
            },
            wrap_s: model3d::Wrap::Repeat,
            wrap_t: model3d::Wrap::Repeat,
            role: model3d::TextureRole::Color,
        });
        renderer.set_scene(&scene).unwrap();
        let limit = context.gl.get_parameter_i32(glow::MAX_TEXTURE_SIZE) as u32;
        let wide = DecodedTexture {
            width: limit * 2,
            height: 2,
            rgba: vec![128; (limit * 2 * 2 * 4) as usize],
        };
        renderer.set_texture(0, &wide).expect("shrunk to fit");
        assert_eq!(context.gl.get_error(), glow::NO_ERROR);
        renderer.delete();
    }
}

#[test]
fn a_scene_too_big_or_empty_is_an_error_not_a_crash() {
    let context = context_or_skip!();
    // SAFETY: the context is current on this thread for the whole test.
    unsafe {
        let mut renderer = GlRenderer::new(context.proc()).expect("renderer");
        let empty = scene_of(vec![], vec![], vec![]);
        assert!(renderer.set_scene(&empty).is_err());
        let one = scene_of(vec![vertex([0.0; 3], [255; 4])], vec![0, 0, 0], vec![]);
        assert!(renderer.set_scene(&one).is_ok());
        let texture = DecodedTexture {
            width: 2,
            height: 2,
            rgba: vec![0; 3],
        };
        assert!(renderer.set_texture(0, &texture).is_err());
        renderer.delete();
    }
}

// ---------------------------------------------------------------------------------------------
// The models of `samples/models`, rendered for a human to look at.

/// What a layer test draws: a square facing the camera whose texture coordinates run 0..1 left to
/// right and top to bottom, with `textures` as the scene's textures (role and pixel).
struct Quad {
    material: Material,
    textures: Vec<(model3d::TextureRole, [u8; 4])>,
    /// Which of the textures have arrived (their pixels are set).
    arrived: Vec<bool>,
    /// The camera looks at the back of the square (its vertex normal points away from the eye).
    behind: bool,
}

impl Quad {
    fn new(material: Material) -> Self {
        Self {
            material,
            textures: Vec::new(),
            arrived: Vec::new(),
            behind: false,
        }
    }

    /// Adds a texture, arrived or not, and returns its index for the material to name.
    fn texture(&mut self, role: model3d::TextureRole, texel: [u8; 4], arrived: bool) -> u32 {
        self.textures.push((role, texel));
        self.arrived.push(arrived);
        (self.textures.len() - 1) as u32
    }

    /// The pixel at the middle of the square, lit from `light`, with `layers` on.
    fn draw(&self, context: &Context, light: [f32; 3], layers: ModelLayers) -> [u8; 4] {
        let gl = &context.gl;
        let (w, h) = (48u32, 48u32);
        let canvas = Canvas::new(gl, w, h);
        let corner = |x: f32, y: f32, u: f32, v: f32| Vertex {
            uv: [u, v],
            ..vertex([x, y, 0.0], [255; 4])
        };
        let vertices = vec![
            corner(-1.0, -1.0, 0.0, 1.0),
            corner(1.0, -1.0, 1.0, 1.0),
            corner(1.0, 1.0, 1.0, 0.0),
            corner(-1.0, 1.0, 0.0, 0.0),
        ];
        let mut scene = scene_of(
            vertices,
            vec![0, 1, 2, 0, 2, 3],
            vec![self.material.clone()],
        );
        for (role, _) in &self.textures {
            scene.textures.push(model3d::Texture {
                source: model3d::TextureSource::Embedded {
                    bytes: Vec::new().into(),
                    mime: None,
                },
                wrap_s: model3d::Wrap::Clamp,
                wrap_t: model3d::Wrap::Clamp,
                role: *role,
            });
        }
        // SAFETY: the context is current on this thread for the whole test.
        let p = unsafe {
            let mut renderer = GlRenderer::new(context.proc()).expect("renderer");
            renderer.set_scene(&scene).unwrap();
            for (i, ((_, texel), arrived)) in self.textures.iter().zip(&self.arrived).enumerate() {
                if *arrived {
                    let one = DecodedTexture {
                        width: 1,
                        height: 1,
                        rgba: texel.to_vec(),
                    };
                    renderer.set_texture(i, &one).unwrap();
                }
            }
            let base = if self.behind {
                let eye = [0.0, 0.0, -3.0];
                ModelFrame {
                    view: look_at(Vec3::from_f32(eye), Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0)),
                    eye,
                    ..front_frame(1.0, false)
                }
            } else {
                front_frame(1.0, false)
            };
            let frame = ModelFrame {
                light,
                layers,
                ..base
            };
            renderer.draw(&frame, canvas.id(), w, h).unwrap();
            assert_eq!(gl.get_error(), glow::NO_ERROR);
            let p = pixel(&canvas.read(gl), w, w / 2, h / 2);
            renderer.delete();
            p
        };
        canvas.delete(gl);
        p
    }

    fn lit(&self, context: &Context, light: [f32; 3]) -> [u8; 4] {
        self.draw(context, light, ModelLayers::ALL)
    }
}

fn texture_ref(texture: u32) -> model3d::TextureRef {
    model3d::TextureRef {
        texture,
        transform: None,
    }
}

fn brightness(p: [u8; 4]) -> i32 {
    i32::from(p[0]) + i32::from(p[1]) + i32::from(p[2])
}

const FROM_THE_RIGHT: [f32; 3] = [0.8, 0.0, 0.6];
const FROM_ABOVE: [f32; 3] = [0.0, 0.8, 0.6];

/// A material dark enough that the light does not saturate the picture.
fn dim() -> Material {
    Material {
        base_color: [0.25, 0.25, 0.25, 1.0],
        ..Material::default()
    }
}

fn relief_quad(texel: [u8; 4], arrived: bool) -> Quad {
    let mut quad = Quad::new(dim());
    let t = quad.texture(model3d::TextureRole::Normal, texel, arrived);
    quad.material.relief = Some(model3d::Relief {
        texture: texture_ref(t),
        scale: 1.0,
    });
    quad
}

#[test]
fn a_normal_map_leaning_along_u_or_up_the_image_lights_the_side_it_leans_to() {
    let context = context_or_skip!();
    let plain = Quad::new(dim());
    let flat_right = brightness(plain.lit(&context, FROM_THE_RIGHT));
    let flat_above = brightness(plain.lit(&context, FROM_ABOVE));
    // Red above 128 leans to +U: the right of the picture. With the light on the right it is brighter,
    // and the opposite lean is darker.
    let right = brightness(relief_quad([220, 128, 200, 255], true).lit(&context, FROM_THE_RIGHT));
    let left = brightness(relief_quad([36, 128, 200, 255], true).lit(&context, FROM_THE_RIGHT));
    assert!(right > flat_right + 20, "{right} against flat {flat_right}");
    assert!(left < flat_right - 20, "{left} against flat {flat_right}");
    // Green above 128 leans up the image (glTF green is up): lit from above it is brighter.
    let up = brightness(relief_quad([128, 220, 200, 255], true).lit(&context, FROM_ABOVE));
    let down = brightness(relief_quad([128, 36, 200, 255], true).lit(&context, FROM_ABOVE));
    assert!(up > flat_above + 20, "{up} against flat {flat_above}");
    assert!(down < flat_above - 20, "{down} against flat {flat_above}");
}

/// The back of a surface is the front mirrored (glTF turns the whole frame of a back face): seen from
/// behind, a bump that leans to +U on the front leans to the opposite side of the world, and the light
/// that shows it comes from there.
#[test]
fn the_relief_of_a_back_face_bends_the_way_the_surface_does() {
    let context = context_or_skip!();
    // Behind the square, the world's -X is on the right of the picture: light from there.
    let from_minus_x = [-0.8, 0.0, -0.6];
    let behind = |texel| {
        let mut quad = relief_quad(texel, true);
        quad.behind = true;
        quad
    };
    let mut plain = Quad::new(dim());
    plain.behind = true;
    let flat = brightness(plain.lit(&context, from_minus_x));
    let toward = brightness(behind([220, 128, 200, 255]).lit(&context, from_minus_x));
    let away = brightness(behind([36, 128, 200, 255]).lit(&context, from_minus_x));
    assert!(toward > flat + 20, "{toward} against flat {flat}");
    assert!(away < flat - 20, "{away} against flat {flat}");
}

#[test]
fn relief_off_or_not_arrived_is_the_surface_without_relief() {
    let context = context_or_skip!();
    let none = Quad::new(dim()).lit(&context, FROM_THE_RIGHT);
    let leaning = relief_quad([220, 128, 200, 255], true);
    let off = ModelLayers::ALL.without(model3d::ModelLayer::Relief);
    assert_eq!(leaning.draw(&context, FROM_THE_RIGHT, off), none);
    assert_ne!(leaning.lit(&context, FROM_THE_RIGHT), none);
    let late = relief_quad([220, 128, 200, 255], false);
    let waiting = late.lit(&context, FROM_THE_RIGHT);
    // The flat texel is 128, a hair off the middle.
    assert!(
        near(waiting, [none[0], none[1], none[2]], 2),
        "{waiting:?} against {none:?}"
    );
}

#[test]
fn the_metal_switch_gives_back_a_plain_rough_surface() {
    let context = context_or_skip!();
    let shiny = Material {
        base_color: [0.9, 0.5, 0.2, 1.0],
        metallic: 1.0,
        roughness: 0.2,
        ..Material::default()
    };
    let quad = Quad::new(shiny.clone());
    let off = ModelLayers::ALL.without(model3d::ModelLayer::Metal);
    let plain = Material {
        metallic: 0.0,
        roughness: 0.7,
        ..shiny
    };
    let expected = Quad::new(plain).lit(&context, FROM_THE_RIGHT);
    assert_eq!(quad.draw(&context, FROM_THE_RIGHT, off), expected);
    assert_ne!(quad.lit(&context, FROM_THE_RIGHT), expected);
}

#[test]
fn glow_lights_the_surface_only_once_its_texture_is_there_and_the_layer_is_on() {
    let context = context_or_skip!();
    let dark = Material {
        base_color: [0.05, 0.05, 0.05, 1.0],
        emissive: [1.0, 1.0, 1.0],
        ..Material::default()
    };
    let glow = |arrived| {
        let mut quad = Quad::new(dark.clone());
        let t = quad.texture(model3d::TextureRole::Glow, [255, 0, 0, 255], arrived);
        quad.material.glow_texture = Some(texture_ref(t));
        quad
    };
    let unlit = Quad::new(Material {
        emissive: [0.0; 3],
        ..dark.clone()
    })
    .lit(&context, FROM_THE_RIGHT);
    let arrived = glow(true);
    let on = arrived.lit(&context, FROM_THE_RIGHT);
    assert!(
        on[0] > unlit[0] + 100 && on[1] <= unlit[1] + 2,
        "{on:?} {unlit:?}"
    );
    let off = ModelLayers::ALL.without(model3d::ModelLayer::Glow);
    assert_eq!(arrived.draw(&context, FROM_THE_RIGHT, off), unlit);
    // Not arrived: black, so the surface is not lit by the factor alone.
    assert_eq!(glow(false).lit(&context, FROM_THE_RIGHT), unlit);
}

#[test]
fn the_shadow_switch_removes_the_baked_darkness() {
    let context = context_or_skip!();
    let baked = |arrived| {
        let mut quad = Quad::new(Material::default());
        // Occlusion is the red channel: 0 is fully shut in.
        let t = quad.texture(model3d::TextureRole::Data, [0, 255, 0, 255], arrived);
        quad.material.shadow = Some(model3d::Shadow {
            texture: texture_ref(t),
            strength: 1.0,
        });
        quad
    };
    let none = Quad::new(Material::default()).lit(&context, FROM_THE_RIGHT);
    let on = baked(true).lit(&context, FROM_THE_RIGHT);
    assert!(
        brightness(on) < brightness(none) - 10,
        "{on:?} against {none:?}"
    );
    let off = ModelLayers::ALL.without(model3d::ModelLayer::Shadows);
    assert_eq!(baked(true).draw(&context, FROM_THE_RIGHT, off), none);
    assert_eq!(
        baked(false).lit(&context, FROM_THE_RIGHT),
        none,
        "open until it arrives"
    );
}

#[test]
fn colour_off_is_grey_clay_that_keeps_the_alpha_mask() {
    let context = context_or_skip!();
    let masked = |alpha| {
        let mut quad = Quad::new(Material {
            alpha: AlphaMode::Mask(0.5),
            ..Material::default()
        });
        let t = quad.texture(model3d::TextureRole::Color, [230, 40, 40, alpha], true);
        quad.material.base_color_texture = Some(texture_ref(t));
        quad
    };
    let off = ModelLayers::ALL.without(model3d::ModelLayer::Color);
    let coloured = masked(255).lit(&context, FROM_THE_RIGHT);
    assert!(coloured[0] > coloured[1] + 40, "{coloured:?}");
    let clay = masked(255).draw(&context, FROM_THE_RIGHT, off);
    assert!(
        (i32::from(clay[0]) - i32::from(clay[1])).abs() <= 2
            && (i32::from(clay[1]) - i32::from(clay[2])).abs() <= 2,
        "grey, got {clay:?}"
    );
    assert!(brightness(clay) > 150, "{clay:?}");
    // A texel under the cutoff is still cut away with the colour off.
    let hole = masked(10).draw(&context, FROM_THE_RIGHT, off);
    assert!(near(hole, background_bytes(), 2), "{hole:?}");
}

fn models_dir() -> PathBuf {
    std::env::var_os("LANTERNA_MODELS")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../samples/models"))
}

fn write_png(path: &Path, pixels: &[u8], width: u32, height: u32) {
    // OpenGL's first row is the bottom.
    let mut upright = Vec::with_capacity(pixels.len());
    for row in pixels.chunks_exact((width * 4) as usize).rev() {
        upright.extend_from_slice(row);
    }
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&upright)
        .unwrap();
}

struct Shot {
    name: &'static str,
    file: &'static str,
    wireframe: bool,
    /// An eye inside the model: (eye, target) as fractions of the bounding box.
    inside: Option<([f32; 3], [f32; 3])>,
}

const SHOTS: &[Shot] = &[
    Shot {
        name: "duck",
        file: "gltf/Duck/glTF-Binary/Duck.glb",
        wireframe: false,
        inside: None,
    },
    Shot {
        name: "helmet",
        file: "gltf/DamagedHelmet/glTF-Binary/DamagedHelmet.glb",
        wireframe: false,
        inside: None,
    },
    Shot {
        name: "sponza_inside",
        file: "gltf/Sponza/glTF/Sponza.gltf",
        wireframe: false,
        inside: Some(([0.0, 0.15, 0.0], [0.5, 0.2, 0.0])),
    },
    Shot {
        name: "sponza_obj_inside",
        file: "casual-effects/crytek_sponza/sponza.obj",
        wireframe: false,
        inside: Some(([0.0, 0.15, 0.0], [0.5, 0.2, 0.0])),
    },
    Shot {
        name: "benchy",
        file: "stl/3DBenchy.stl",
        wireframe: false,
        inside: None,
    },
    Shot {
        name: "bunny",
        file: "obj/stanford-bunny.obj",
        wireframe: false,
        inside: None,
    },
    Shot {
        name: "cornell",
        file: "casual-effects/CornellBox/CornellBox-Original.obj",
        wireframe: false,
        inside: None,
    },
    Shot {
        name: "dragon",
        file: "stanford/dragon_recon/dragon_vrip.ply",
        wireframe: false,
        inside: None,
    },
    Shot {
        name: "teapot_wire",
        file: "obj/teapot.obj",
        wireframe: true,
        inside: None,
    },
    Shot {
        name: "benchy_wire",
        file: "stl/3DBenchy.stl",
        wireframe: true,
        inside: None,
    },
    Shot {
        name: "suzanne",
        file: "obj/suzanne.obj",
        wireframe: false,
        inside: None,
    },
    Shot {
        name: "avocado",
        file: "gltf/Avocado/glTF-Binary/Avocado.glb",
        wireframe: false,
        inside: None,
    },
    Shot {
        name: "lantern",
        file: "gltf/Lantern/glTF-Binary/Lantern.glb",
        wireframe: false,
        inside: None,
    },
];

fn inside_frame(scene: &Scene, aspect: f64, at: ([f32; 3], [f32; 3])) -> ModelFrame {
    let b = scene.bounds;
    let place = |f: [f32; 3]| -> Vec3 {
        Vec3::new(
            f64::from(b.min[0] + (b.max[0] - b.min[0]) * (0.5 + f[0] * 0.5)),
            f64::from(b.min[1] + (b.max[1] - b.min[1]) * (0.5 + f[1] * 0.5)),
            f64::from(b.min[2] + (b.max[2] - b.min[2]) * (0.5 + f[2] * 0.5)),
        )
    };
    let (eye, target) = (place(at.0), place(at.1));
    let view = look_at(eye, target, Vec3::new(0.0, 1.0, 0.0));
    let size = scene.bounds.radius();
    ModelFrame {
        view,
        projection: perspective(
            1.1,
            aspect,
            f64::from(size) * 0.002,
            f64::from(size) * 4.0,
            DepthRange::MinusOneToOne,
        ),
        eye: eye.to_f32(),
        light: light_of(&view),
        wireframe: false,
        layers: ModelLayers::ALL,
    }
}

/// Renders every sample to `$LANTERNA_RENDER_OUT` and prints upload and frame times.
#[test]
#[ignore = "writes pictures for a human to look at; needs samples/models and LANTERNA_RENDER_OUT"]
fn render_samples() {
    let Some(out) = std::env::var_os("LANTERNA_RENDER_OUT").map(PathBuf::from) else {
        eprintln!("SKIPPED: set LANTERNA_RENDER_OUT to a folder");
        return;
    };
    let dir = models_dir();
    if !dir.is_dir() {
        eprintln!("SKIPPED: no {}", dir.display());
        return;
    }
    let context = context_or_skip!();
    let gl = &context.gl;
    std::fs::create_dir_all(&out).unwrap();
    let (w, h) = (1280u32, 720u32);
    let canvas = Canvas::new(gl, w, h);
    let aspect = f64::from(w) / f64::from(h);
    // SAFETY: the context is current on this thread for the whole test.
    unsafe {
        let mut renderer = GlRenderer::new(context.proc()).expect("renderer");
        eprintln!(
            "GL: {} / {}",
            gl.get_parameter_string(glow::RENDERER),
            gl.get_parameter_string(glow::VERSION)
        );
        for shot in SHOTS {
            let path = dir.join(shot.file);
            if !path.is_file() {
                eprintln!("{:<18} skipped: {} is missing", shot.name, path.display());
                continue;
            }
            let t = Instant::now();
            let scene = match model3d::load(&path) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("{:<18} cannot load: {e}", shot.name);
                    continue;
                }
            };
            let load_ms = t.elapsed().as_secs_f64() * 1e3;
            let t = Instant::now();
            renderer.set_scene(&scene).expect("upload");
            gl.finish();
            let upload_ms = t.elapsed().as_secs_f64() * 1e3;
            let frame = match shot.inside {
                Some(at) => inside_frame(&scene, aspect, at),
                None => orbit_frame(&scene, aspect, shot.wireframe),
            };
            let frame = ModelFrame {
                wireframe: shot.wireframe,
                ..frame
            };
            // The first frame, then the textures arrive and it is drawn again.
            let t = Instant::now();
            renderer.draw(&frame, canvas.id(), w, h).expect("draw");
            gl.finish();
            let first_ms = t.elapsed().as_secs_f64() * 1e3;
            write_png(
                &out.join(format!("{}_mesh.png", shot.name)),
                &canvas.read(gl),
                w,
                h,
            );

            let t = Instant::now();
            let mut textures = 0;
            for (i, texture) in scene.textures.iter().enumerate() {
                if let Ok(decoded) = model3d::decode_scene_texture(texture) {
                    renderer.set_texture(i, &decoded).expect("texture");
                    textures += 1;
                }
            }
            gl.finish();
            let texture_ms = t.elapsed().as_secs_f64() * 1e3;
            renderer.draw(&frame, canvas.id(), w, h).expect("draw");
            let runs = 10;
            let t = Instant::now();
            for _ in 0..runs {
                renderer.draw(&frame, canvas.id(), w, h).expect("draw");
            }
            gl.finish();
            let frame_ms = t.elapsed().as_secs_f64() * 1e3 / f64::from(runs);
            write_png(
                &out.join(format!("{}.png", shot.name)),
                &canvas.read(gl),
                w,
                h,
            );
            // The same picture with each layer of the file off, one at a time.
            for layer in scene.layers().iter() {
                let without = ModelFrame {
                    layers: ModelLayers::ALL.without(layer),
                    ..frame
                };
                renderer.draw(&without, canvas.id(), w, h).expect("draw");
                write_png(
                    &out.join(format!("{}_no_{layer:?}.png", shot.name).to_lowercase()),
                    &canvas.read(gl),
                    w,
                    h,
                );
            }
            eprintln!(
                "{:<18} {:>8} tris  load {:>7.1} ms  upload {:>6.1} ms  first frame {:>6.1} ms  \
                 {} textures decode+upload {:>7.1} ms  frame {:>6.2} ms  (error {:#x})",
                shot.name,
                scene.triangle_count(),
                load_ms,
                upload_ms,
                first_ms,
                textures,
                texture_ms,
                frame_ms,
                gl.get_error()
            );
        }
        renderer.delete();
    }
    canvas.delete(gl);
}

/// Draws `scene` with every texture that decodes and returns the first-row-at-the-bottom pixels.
///
/// # Safety
/// The context of `renderer` is current on this thread.
unsafe fn picture(
    renderer: &mut GlRenderer,
    gl: &glow::Context,
    canvas: &Canvas,
    scene: &Scene,
    frame: &ModelFrame,
    (w, h): (u32, u32),
) -> Vec<u8> {
    // SAFETY: the caller keeps the context current.
    unsafe {
        renderer.set_scene(scene).expect("upload");
        for (i, texture) in scene.textures.iter().enumerate() {
            let decoded = model3d::decode_scene_texture(texture).expect("texture");
            renderer.set_texture(i, &decoded).expect("texture");
        }
        renderer.draw(frame, canvas.id(), w, h).expect("draw");
        gl.finish();
    }
    canvas.read(gl)
}

/// Renders every compressed sample and its plain variant from the same view, writes both pictures to
/// `$LANTERNA_FORMATS_OUT` and checks that they look alike (mean difference per channel).
#[test]
#[ignore = "writes pictures; needs samples/models/gltf and LANTERNA_FORMATS_OUT"]
fn compressed_samples_look_like_their_plain_variants() {
    let Some(out) = std::env::var_os("LANTERNA_FORMATS_OUT").map(PathBuf::from) else {
        eprintln!("SKIPPED: set LANTERNA_FORMATS_OUT to a folder");
        return;
    };
    let dir = models_dir();
    let context = context_or_skip!();
    let gl = &context.gl;
    std::fs::create_dir_all(&out).unwrap();
    let size = (960u32, 540u32);
    let canvas = Canvas::new(gl, size.0, size.1);
    let aspect = f64::from(size.0) / f64::from(size.1);
    // SAFETY: the context is current on this thread for the whole test.
    unsafe {
        let mut renderer = GlRenderer::new(context.proc()).expect("renderer");
        for &(model, variant, plain) in common::formats::PAIRS {
            let (Some(a), Some(b)) = (
                common::formats::file_of(&dir, model, variant),
                common::formats::file_of(&dir, model, plain),
            ) else {
                eprintln!("{model} / {variant}: SKIPPED (files missing)");
                continue;
            };
            let compressed = model3d::load(&a).unwrap_or_else(|e| panic!("{model}/{variant}: {e}"));
            let reference = model3d::load(&b).unwrap_or_else(|e| panic!("{model}/{plain}: {e}"));
            let frame = orbit_frame(&reference, aspect, false);
            let first = picture(&mut renderer, gl, &canvas, &compressed, &frame, size);
            let second = picture(&mut renderer, gl, &canvas, &reference, &frame, size);
            write_png(
                &out.join(format!("{model}_{variant}.png")),
                &first,
                size.0,
                size.1,
            );
            write_png(
                &out.join(format!("{model}_{plain}.png")),
                &second,
                size.0,
                size.1,
            );
            let diff: u64 = first
                .as_chunks::<4>()
                .0
                .iter()
                .zip(second.as_chunks::<4>().0)
                .flat_map(|(p, q)| (0..3).map(move |c| u64::from(p[c].abs_diff(q[c]))))
                .sum();
            let mean = diff as f64 / (first.len() / 4 * 3) as f64;
            eprintln!("{model:<18} {variant:<24} mean difference {mean:.3} of 255");
            assert!(mean < 1.0, "{model} / {variant} looks different: {mean}");
        }
        renderer.delete();
    }
    canvas.delete(gl);
}

/// Every FBX and 3MF sample drawn from the orbit view into `$LANTERNA_FORMATS_OUT`, with what the
/// loader found; a model that loads must not come out empty.
#[test]
#[ignore = "writes pictures; needs samples/models/fbx, samples/models/3mf and LANTERNA_FORMATS_OUT"]
fn fbx_and_3mf_samples_are_drawn() {
    fn files(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(read) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in read.flatten() {
            let path = entry.path();
            if path.is_dir() {
                files(&path, out);
            } else if path.extension().is_some_and(|e| e == "fbx" || e == "3mf") {
                out.push(path);
            }
        }
    }
    let Some(out) = std::env::var_os("LANTERNA_FORMATS_OUT").map(PathBuf::from) else {
        eprintln!("SKIPPED: set LANTERNA_FORMATS_OUT to a folder");
        return;
    };
    let mut samples = Vec::new();
    files(&models_dir().join("fbx"), &mut samples);
    files(&models_dir().join("3mf"), &mut samples);
    samples.sort();
    let context = context_or_skip!();
    let gl = &context.gl;
    std::fs::create_dir_all(&out).unwrap();
    let size = (640u32, 480u32);
    let canvas = Canvas::new(gl, size.0, size.1);
    let aspect = f64::from(size.0) / f64::from(size.1);
    // SAFETY: the context is current on this thread for the whole test.
    unsafe {
        let mut renderer = GlRenderer::new(context.proc()).expect("renderer");
        for path in samples {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let kind = path.extension().unwrap().to_string_lossy().into_owned();
            let scene = match model3d::load(&path) {
                Ok(scene) => scene,
                Err(e) => {
                    eprintln!("{kind} {name}: {e}");
                    continue;
                }
            };
            let frame = orbit_frame(&scene, aspect, false);
            let pixels = picture(&mut renderer, gl, &canvas, &scene, &frame, size);
            write_png(
                &out.join(format!("{kind}_{name}.png")),
                &pixels,
                size.0,
                size.1,
            );
            let corner = [pixels[0], pixels[1], pixels[2]];
            let drawn = pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| [p[0], p[1], p[2]] != corner)
                .count();
            eprintln!(
                "{kind} {name}: {} triangles, {} materials, {} textures, {drawn} pixels drawn",
                scene.triangle_count(),
                scene.materials.len(),
                scene.textures.len()
            );
            assert!(drawn > 100, "{name} came out empty");
        }
        renderer.delete();
    }
    canvas.delete(gl);
}

/// The time of one frame at 2560 x 1440 for the biggest samples (release build advised).
#[test]
#[ignore = "a measurement; needs samples/models"]
fn measure_big_frames() {
    let dir = models_dir();
    if !dir.is_dir() {
        eprintln!("SKIPPED: no {}", dir.display());
        return;
    }
    let context = context_or_skip!();
    let gl = &context.gl;
    let (w, h) = (2560u32, 1440u32);
    let canvas = Canvas::new(gl, w, h);
    let aspect = f64::from(w) / f64::from(h);
    // SAFETY: the context is current on this thread for the whole test.
    unsafe {
        let mut renderer = GlRenderer::new(context.proc()).expect("renderer");
        for file in ["stanford/dragon_recon/dragon_vrip.ply", "stl/3DBenchy.stl"] {
            let path = dir.join(file);
            let Ok(scene) = model3d::load(&path) else {
                eprintln!("SKIPPED {file}");
                continue;
            };
            let start = Instant::now();
            renderer.set_scene(&scene).expect("upload");
            gl.finish();
            let upload = start.elapsed().as_secs_f64() * 1e3;
            let frame = orbit_frame(&scene, aspect, false);
            let start = Instant::now();
            renderer.draw(&frame, canvas.id(), w, h).expect("draw");
            gl.finish();
            let first = start.elapsed().as_secs_f64() * 1e3;
            let start = Instant::now();
            for _ in 0..20 {
                renderer.draw(&frame, canvas.id(), w, h).expect("draw");
            }
            gl.finish();
            let each = start.elapsed().as_secs_f64() * 1e3 / 20.0;
            eprintln!(
                "{file}: {} triangles, upload {upload:.1} ms, first frame {first:.1} ms (target and \
                 pipelines included), then {each:.2} ms per frame at {w} x {h}",
                scene.triangle_count()
            );
        }
        renderer.delete();
    }
    canvas.delete(gl);
}
