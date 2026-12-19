//! The EGL and GL side: importing a dmabuf as an image and the framebuffers mpv renders into.

use super::*;

// --- EGL and GL --------------------------------------------------------------------------------

pub(super) type CreateImage =
    unsafe extern "C" fn(*mut c_void, *mut c_void, u32, *mut c_void, *const i32) -> *mut c_void;
pub(super) type DestroyImage = unsafe extern "C" fn(*mut c_void, *mut c_void) -> u32;
pub(super) type QueryModifiers =
    unsafe extern "C" fn(*mut c_void, i32, i32, *mut u64, *mut u32, *mut i32) -> u32;
pub(super) type CreateSync = unsafe extern "C" fn(*mut c_void, u32, *const i32) -> *mut c_void;
pub(super) type DestroySync = unsafe extern "C" fn(*mut c_void, *mut c_void) -> u32;
pub(super) type DupFenceFd = unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32;
pub(super) type WaitSync = unsafe extern "C" fn(*mut c_void, *mut c_void, i32) -> i32;
pub(super) type QueryDisplayAttrib = unsafe extern "C" fn(*mut c_void, i32, *mut isize) -> u32;
pub(super) type QueryDeviceString = unsafe extern "C" fn(*mut c_void, i32) -> *const c_char;
pub(super) type ProcAddress = unsafe extern "C" fn(*const c_char) -> *mut c_void;

/// EGL entry points for the display of the current context.
pub(super) struct Egl {
    pub(crate) display: *mut c_void,
    /// `eglGetError`: tells an already-signalled fence from a failed duplication.
    pub(crate) get_error: unsafe extern "C" fn() -> i32,
    pub(crate) create_image: CreateImage,
    pub(crate) destroy_image: DestroyImage,
    query_modifiers: QueryModifiers,
    /// `EGL_ANDROID_native_fence_sync`, when present.
    pub(crate) fence: Option<(CreateSync, DestroySync, DupFenceFd)>,
    /// `EGL_KHR_wait_sync` (the GPU waits for a fence), when present with native fences.
    pub(crate) wait_sync: Option<WaitSync>,
    /// The render node of the GPU the display runs on, when EGL says.
    pub(crate) render_node: Option<CString>,
}

impl Egl {
    pub(crate) fn for_current_context() -> Result<Egl, String> {
        let lib = glfn::open(&[c"libEGL.so.1"]).ok_or("libEGL.so.1 not found")?;
        // SAFETY: core EGL 1.4 prototypes.
        let (current_context, current_display, query_string, proc_address, get_error) = unsafe {
            (
                sym::<unsafe extern "C" fn() -> *mut c_void>(lib, c"eglGetCurrentContext")?,
                sym::<unsafe extern "C" fn() -> *mut c_void>(lib, c"eglGetCurrentDisplay")?,
                sym::<unsafe extern "C" fn(*mut c_void, i32) -> *const c_char>(
                    lib,
                    c"eglQueryString",
                )?,
                sym::<ProcAddress>(lib, c"eglGetProcAddress")?,
                sym::<unsafe extern "C" fn() -> i32>(lib, c"eglGetError")?,
            )
        };
        // SAFETY: plain queries of the calling thread's EGL state.
        let (context, display) = unsafe { (current_context(), current_display()) };
        if context.is_null() || display.is_null() {
            return Err("GTK does not draw with EGL".into());
        }
        let extensions = |display: *mut c_void| {
            // SAFETY: `display` is the current display or EGL_NO_DISPLAY (client extensions).
            let list = unsafe { query_string(display, EGL_EXTENSIONS) };
            // SAFETY: EGL returns a static NUL-terminated string or null.
            if list.is_null() {
                String::new()
            } else {
                unsafe { CStr::from_ptr(list) }
                    .to_string_lossy()
                    .into_owned()
            }
        };
        let display_extensions = extensions(display);
        for needed in [
            "EGL_EXT_image_dma_buf_import",
            "EGL_EXT_image_dma_buf_import_modifiers",
        ] {
            if !has_extension(&display_extensions, needed) {
                return Err(format!("EGL lacks {needed}"));
            }
        }
        let lookup = |name: &CStr| {
            // SAFETY: `name` is NUL-terminated; unknown names give null.
            let p = unsafe { proc_address(name.as_ptr()) };
            (!p.is_null()).then_some(p)
        };
        // SAFETY (all transmutes below): the pointers come from eglGetProcAddress for the named
        // extension functions, whose prototypes are the types they are cast to.
        let typed = |name: &CStr| {
            lookup(name).ok_or_else(|| format!("{} not found", name.to_string_lossy()))
        };
        let create_image = unsafe {
            std::mem::transmute::<*mut c_void, CreateImage>(typed(c"eglCreateImageKHR")?)
        };
        let destroy_image = unsafe {
            std::mem::transmute::<*mut c_void, DestroyImage>(typed(c"eglDestroyImageKHR")?)
        };
        let query_modifiers = unsafe {
            std::mem::transmute::<*mut c_void, QueryModifiers>(typed(
                c"eglQueryDmaBufModifiersEXT",
            )?)
        };
        let fence = if has_extension(&display_extensions, "EGL_ANDROID_native_fence_sync") {
            match (
                lookup(c"eglCreateSyncKHR"),
                lookup(c"eglDestroySyncKHR"),
                lookup(c"eglDupNativeFenceFDANDROID"),
            ) {
                (Some(c), Some(d), Some(f)) => Some(unsafe {
                    (
                        std::mem::transmute::<*mut c_void, CreateSync>(c),
                        std::mem::transmute::<*mut c_void, DestroySync>(d),
                        std::mem::transmute::<*mut c_void, DupFenceFd>(f),
                    )
                }),
                _ => None,
            }
        } else {
            None
        };
        let wait_sync = match lookup(c"eglWaitSyncKHR") {
            Some(f)
                if fence.is_some() && has_extension(&display_extensions, "EGL_KHR_wait_sync") =>
            {
                Some(unsafe { std::mem::transmute::<*mut c_void, WaitSync>(f) })
            }
            _ => None,
        };
        let render_node =
            if has_extension(&extensions(std::ptr::null_mut()), "EGL_EXT_device_query") {
                match (
                    lookup(c"eglQueryDisplayAttribEXT"),
                    lookup(c"eglQueryDeviceStringEXT"),
                ) {
                    (Some(attrib), Some(string)) => unsafe {
                        let attrib = std::mem::transmute::<*mut c_void, QueryDisplayAttrib>(attrib);
                        let string = std::mem::transmute::<*mut c_void, QueryDeviceString>(string);
                        let mut device: isize = 0;
                        if attrib(display, EGL_DEVICE_EXT, &mut device) != 0 && device != 0 {
                            let node = string(device as *mut c_void, EGL_DRM_RENDER_NODE_FILE_EXT);
                            (!node.is_null()).then(|| CStr::from_ptr(node).to_owned())
                        } else {
                            None
                        }
                    },
                    _ => None,
                }
            } else {
                None
            };
        Ok(Egl {
            display,
            get_error,
            create_image,
            destroy_image,
            query_modifiers,
            fence,
            wait_sync,
            render_node,
        })
    }

    /// The XRGB8888 modifiers EGL can import, with their "external only" flag.
    pub(crate) fn modifiers(&self) -> Vec<(u64, bool)> {
        let mut count = 0;
        // SAFETY: a size query (null arrays, max 0) on the current display.
        unsafe {
            let none = std::ptr::null_mut();
            (self.query_modifiers)(
                self.display,
                FOURCC_XRGB8888 as i32,
                0,
                none,
                none.cast(),
                &mut count,
            )
        };
        let mut modifiers = vec![0u64; count.max(0) as usize];
        let mut external = vec![0u32; modifiers.len()];
        // SAFETY: both arrays hold `count` entries.
        let ok = unsafe {
            let (list, flags) = (modifiers.as_mut_ptr(), external.as_mut_ptr());
            (self.query_modifiers)(
                self.display,
                FOURCC_XRGB8888 as i32,
                count,
                list,
                flags,
                &mut count,
            )
        };
        if ok == 0 {
            return Vec::new();
        }
        modifiers
            .into_iter()
            .zip(external)
            .take(count.max(0) as usize)
            .map(|(m, e)| (m, e != 0))
            .collect()
    }
}

pub(super) struct Gl {
    pub(crate) gen_textures: unsafe extern "system" fn(i32, *mut u32),
    pub(crate) delete_textures: unsafe extern "system" fn(i32, *const u32),
    pub(crate) bind_texture: unsafe extern "system" fn(u32, u32),
    pub(crate) tex_parameteri: unsafe extern "system" fn(u32, u32, i32),
    pub(crate) image_target_texture: unsafe extern "system" fn(u32, *mut c_void),
    pub(crate) gen_framebuffers: unsafe extern "system" fn(i32, *mut u32),
    pub(crate) delete_framebuffers: unsafe extern "system" fn(i32, *const u32),
    pub(crate) bind_framebuffer: unsafe extern "system" fn(u32, u32),
    pub(crate) framebuffer_texture: unsafe extern "system" fn(u32, u32, u32, u32, i32),
    pub(crate) framebuffer_status: unsafe extern "system" fn(u32) -> u32,
    pub(crate) viewport: unsafe extern "system" fn(i32, i32, i32, i32),
    pub(crate) clear_color: glfn::ClearColor,
    pub(crate) clear: glfn::Clear,
    pub(crate) flush: unsafe extern "system" fn(),
    pub(crate) finish: unsafe extern "system" fn(),
}

impl Gl {
    pub(crate) fn load(loader: &GlLoader) -> Result<Gl, String> {
        fn get<F: Copy>(loader: &GlLoader, name: &str) -> Result<F, String> {
            loader
                .function::<F>(name)
                .ok_or_else(|| format!("{name} not found"))
        }
        Ok(Gl {
            gen_textures: get(loader, "glGenTextures")?,
            delete_textures: get(loader, "glDeleteTextures")?,
            bind_texture: get(loader, "glBindTexture")?,
            tex_parameteri: get(loader, "glTexParameteri")?,
            image_target_texture: get(loader, "glEGLImageTargetTexture2DOES")?,
            gen_framebuffers: get(loader, "glGenFramebuffers")?,
            delete_framebuffers: get(loader, "glDeleteFramebuffers")?,
            bind_framebuffer: get(loader, "glBindFramebuffer")?,
            framebuffer_texture: get(loader, "glFramebufferTexture2D")?,
            framebuffer_status: get(loader, "glCheckFramebufferStatus")?,
            viewport: get(loader, "glViewport")?,
            clear_color: get(loader, "glClearColor")?,
            clear: get(loader, "glClear")?,
            flush: get(loader, "glFlush")?,
            finish: get(loader, "glFinish")?,
        })
    }
}
