//! OpenGL function lookup for libmpv. mpv asks for every GL function by name while the renderer is
//! attached; the answer must come from the same API that created GTK's context: GLX on X11 when
//! GTK uses it, EGL otherwise (Wayland, and X11 through EGL). Both are looked up at run time so the
//! binary links against neither.

use std::ffi::{CStr, CString, c_char, c_int, c_void};

type GetProcAddress = unsafe extern "C" fn(*const c_char) -> *mut c_void;
type GetCurrentContext = unsafe extern "C" fn() -> *mut c_void;

/// `GL_FRAMEBUFFER`.
pub const FRAMEBUFFER: u32 = 0x8D40;
/// `GL_FRAMEBUFFER_BINDING`.
pub const FRAMEBUFFER_BINDING: u32 = 0x8CA6;
/// `GL_VIEWPORT`.
pub const VIEWPORT: u32 = 0x0BA2;
/// `GL_COLOR_BUFFER_BIT`.
pub const COLOR_BUFFER_BIT: u32 = 0x4000;

pub type GetIntegerv = unsafe extern "system" fn(u32, *mut c_int);
pub type ClearColor = unsafe extern "system" fn(f32, f32, f32, f32);
pub type Clear = unsafe extern "system" fn(u32);
pub type BindFramebuffer = unsafe extern "system" fn(u32, u32);
pub type SetViewport = unsafe extern "system" fn(i32, i32, i32, i32);
pub type GetString = unsafe extern "system" fn(u32) -> *const u8;

/// `GL_RENDERER`.
const RENDERER: u32 = 0x1F01;

/// The driver's name for the renderer of the current context (`GL_RENDERER`). Call with the context
/// current.
pub fn renderer_name(loader: &GlLoader) -> Option<String> {
    let get_string = loader.function::<GetString>("glGetString")?;
    // SAFETY: the context is current; `glGetString` returns null or a NUL-terminated string that
    // stays valid while the context lives, and it is copied at once.
    let text = unsafe { get_string(RENDERER) };
    (!text.is_null()).then(|| {
        // SAFETY: `text` is non-null and NUL-terminated, see above.
        unsafe { CStr::from_ptr(text.cast()) }
            .to_string_lossy()
            .into_owned()
    })
}

/// Whether `renderer` (a `GL_RENDERER` string) is a CPU rasterizer: Mesa's llvmpipe or softpipe, or
/// a name that says "software" (`Software Rasterizer`, `SWR`).
pub fn is_software_renderer(renderer: &str) -> bool {
    let lower = renderer.to_ascii_lowercase();
    ["llvmpipe", "softpipe", "software", "swrast"]
        .iter()
        .any(|name| lower.contains(name))
}

/// Resolves GL function names to addresses for the context that is current when it is created.
pub struct GlLoader {
    get_proc_address: Option<GetProcAddress>,
}

impl GlLoader {
    /// Picks the lookup function that matches the current GL context. Call with the context current.
    pub fn for_current_context() -> GlLoader {
        if let Some(glx) = glx_lookup() {
            return GlLoader {
                get_proc_address: Some(glx),
            };
        }
        let egl = open(&[c"libEGL.so.1"]);
        GlLoader {
            get_proc_address: egl
                .and_then(|lib| symbol(lib, c"eglGetProcAddress"))
                .map(|p| {
                    // SAFETY: `eglGetProcAddress` has this signature in EGL 1.0 and later.
                    unsafe { std::mem::transmute::<*mut c_void, GetProcAddress>(p) }
                }),
        }
    }

    /// Address of the GL function `name`, or 0 when it does not exist.
    pub fn address(&self, name: &str) -> usize {
        let Ok(name) = CString::new(name) else {
            return 0;
        };
        if let Some(lookup) = self.get_proc_address {
            // SAFETY: `name` is a valid NUL-terminated string and the lookup function is a loader
            // entry point that tolerates unknown names.
            let found = unsafe { lookup(name.as_ptr()) };
            if !found.is_null() {
                return found as usize;
            }
        }
        // Functions already exported by a loaded GL library (plain GL 1.x names, for instance).
        symbol(libc::RTLD_DEFAULT, &name).map_or(0, |p| p as usize)
    }

    /// A GL function by name, typed as `F` (a function pointer type).
    pub fn function<F: Copy>(&self, name: &str) -> Option<F> {
        assert_eq!(size_of::<F>(), size_of::<usize>());
        match self.address(name) {
            0 => None,
            // SAFETY: `F` is a function pointer type of pointer size and the caller gives the
            // signature that the GL specification defines for `name`.
            address => Some(unsafe { std::mem::transmute_copy::<usize, F>(&address) }),
        }
    }
}

/// `glXGetProcAddressARB` when GTK's current context is a GLX one, `None` otherwise.
fn glx_lookup() -> Option<GetProcAddress> {
    let lib = open(&[c"libGLX.so.0", c"libGL.so.1"])?;
    let current = symbol(lib, c"glXGetCurrentContext")?;
    // SAFETY: `glXGetCurrentContext` takes no argument and returns a pointer.
    let current = unsafe { std::mem::transmute::<*mut c_void, GetCurrentContext>(current) };
    // SAFETY: reads the calling thread's current GLX context; null when there is none.
    if unsafe { current() }.is_null() {
        return None;
    }
    let lookup = symbol(lib, c"glXGetProcAddressARB")?;
    // SAFETY: `glXGetProcAddressARB` has this signature.
    Some(unsafe { std::mem::transmute::<*mut c_void, GetProcAddress>(lookup) })
}

/// The first of `names` that loads.
pub fn open(names: &[&CStr]) -> Option<*mut c_void> {
    names
        .iter()
        // SAFETY: `name` is NUL-terminated; the libraries are the system GL stack, already in use.
        .map(|name| unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) })
        .find(|handle| !handle.is_null())
}

/// `name` in the library `lib` (a `dlopen` handle or `RTLD_DEFAULT`).
pub fn symbol(lib: *mut c_void, name: &CStr) -> Option<*mut c_void> {
    // SAFETY: `lib` is a handle from `dlopen` or `RTLD_DEFAULT`; `name` is NUL-terminated.
    let found = unsafe { libc::dlsym(lib, name.as_ptr()) };
    (!found.is_null()).then_some(found)
}

#[cfg(test)]
mod tests {
    use super::is_software_renderer;

    #[test]
    fn cpu_rasterizers_are_recognised_and_gpus_are_not() {
        assert!(is_software_renderer("llvmpipe (LLVM 19.1.7, 256 bits)"));
        assert!(is_software_renderer("softpipe"));
        assert!(is_software_renderer("Software Rasterizer"));
        assert!(!is_software_renderer(
            "AMD Radeon RX 7800 XT (radeonsi, navi32)"
        ));
        assert!(!is_software_renderer(
            "Mesa Intel(R) UHD Graphics 630 (CFL GT2)"
        ));
        assert!(!is_software_renderer("NVIDIA GeForce RTX 4070/PCIe/SSE2"));
        assert!(!is_software_renderer(""));
    }
}
