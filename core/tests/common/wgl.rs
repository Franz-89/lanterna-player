//! An OpenGL context in a hidden window and an offscreen target to draw into. Windows only.

use std::ffi::c_void;

use glow::HasContext;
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
pub struct Context {
    window: HWND,
    rc: HGLRC,
    pub gl: glow::Context,
}

impl Context {
    pub fn new() -> Result<Self, String> {
        Self::with_profile(false)
    }

    /// An OpenGL ES 3.0 context (the driver must offer `WGL_EXT_create_context_es_profile`).
    pub fn new_es() -> Result<Self, String> {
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

    pub fn proc(&self) -> impl FnMut(&str) -> *const c_void {
        proc_address
    }
}

/// The OpenGL function `name` of the context that is current on this thread.
fn proc_address(name: &str) -> *const c_void {
    // SAFETY: `opengl32.dll` stays loaded for the life of the process.
    let opengl = unsafe { LoadLibraryW(w!("opengl32.dll")) }.expect("opengl32");
    let name = std::ffi::CString::new(name).unwrap();
    loader(opengl, &name)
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
pub struct Canvas {
    pub fbo: glow::Framebuffer,
    pub texture: glow::Texture,
    pub width: u32,
    pub height: u32,
}

impl Canvas {
    pub fn new(gl: &glow::Context, width: u32, height: u32) -> Self {
        Self::with_format(
            gl,
            width,
            height,
            glow::RGBA8,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
        )
    }

    pub fn with_format(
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

    pub fn id(&self) -> u32 {
        self.fbo.0.get()
    }

    /// The pixels, first row at the bottom (OpenGL's order).
    pub fn read(&self, gl: &glow::Context) -> Vec<u8> {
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

    pub fn delete(&self, gl: &glow::Context) {
        // SAFETY: the context is current; the objects are ours.
        unsafe {
            gl.delete_framebuffer(self.fbo);
            gl.delete_texture(self.texture);
        }
    }
}
