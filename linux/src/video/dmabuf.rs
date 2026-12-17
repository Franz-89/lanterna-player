//! Render targets that can leave the process without a copy: GPU buffers allocated with GBM on the
//! render node, imported into the current EGL context as a GL texture behind a framebuffer that
//! mpv draws into, and shared with GTK (and through it the compositor) as dmabuf file descriptors.
//!
//! libgbm and every EGL extension are looked up at run time, so the binary still starts where they
//! are missing; the caller then uses the `GtkGLArea` path instead.
//!
//! Everything here lives on the main thread. GTK may let go of a texture on another thread; it
//! then only lowers the buffer's use count, and the buffer is freed on the main thread later.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd, RawFd};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicIsize, Ordering};

use gtk::glib;

use crate::gl::{self as glfn, GlLoader};

/// `DRM_FORMAT_XRGB8888` ('XR24'): opaque 8-bit RGB, which every compositor can scan out.
pub const FOURCC_XRGB8888: u32 = u32::from_le_bytes(*b"XR24");
/// `DRM_FORMAT_MOD_INVALID`: "the driver's implicit layout", which GTK cannot be told about.
pub const MOD_INVALID: u64 = 0x00ff_ffff_ffff_ffff;

/// At most this many buffers at once: one GTK shows, one the compositor may still be reading, one
/// for mpv, and one spare so a late release from the compositor does not make mpv wait.
const MAX_BUFFERS: usize = 4;
const MAX_PLANES: usize = 4;

// GBM usage flags.
const GBM_BO_USE_SCANOUT: u32 = 1 << 0;
const GBM_BO_USE_RENDERING: u32 = 1 << 2;

// EGL.
const EGL_NONE: i32 = 0x3038;
const EGL_EXTENSIONS: i32 = 0x3055;
const EGL_WIDTH: i32 = 0x3057;
const EGL_HEIGHT: i32 = 0x3056;
const EGL_LINUX_DMA_BUF_EXT: u32 = 0x3270;
const EGL_LINUX_DRM_FOURCC_EXT: i32 = 0x3271;
const EGL_SYNC_NATIVE_FENCE_ANDROID: u32 = 0x3144;
const EGL_SYNC_NATIVE_FENCE_FD_ANDROID: i32 = 0x3145;
const EGL_NO_NATIVE_FENCE_FD_ANDROID: i32 = -1;
const EGL_DEVICE_EXT: i32 = 0x322C;
const EGL_DRM_RENDER_NODE_FILE_EXT: i32 = 0x3377;
/// Per plane: fd, offset, pitch, modifier low and high bits.
const PLANE_ATTRIBUTES: [[i32; 5]; MAX_PLANES] = [
    [0x3272, 0x3273, 0x3274, 0x3443, 0x3444],
    [0x3275, 0x3276, 0x3277, 0x3445, 0x3446],
    [0x3278, 0x3279, 0x327A, 0x3447, 0x3448],
    [0x3440, 0x3441, 0x3442, 0x3449, 0x344A],
];

// GL.
const TEXTURE_2D: u32 = 0x0DE1;
const TEXTURE_MIN_FILTER: u32 = 0x2801;
const TEXTURE_MAG_FILTER: u32 = 0x2800;
const LINEAR: i32 = 0x2601;
const FRAMEBUFFER: u32 = 0x8D40;
const COLOR_ATTACHMENT0: u32 = 0x8CE0;
const FRAMEBUFFER_COMPLETE: u32 = 0x8CD5;

// dma-buf (linux/dma-buf.h).
const DMA_BUF_SYNC_WRITE: u32 = 2;
const DMA_BUF_IOCTL_EXPORT_SYNC_FILE: u64 = ioc(3, b'b', 2, size_of::<SyncFile>());
const DMA_BUF_IOCTL_IMPORT_SYNC_FILE: u64 = ioc(1, b'b', 3, size_of::<SyncFile>());
/// Longest wait for the compositor to finish reading a buffer when the GPU cannot wait for it.
const READ_WAIT_MS: c_int = 20;

/// `struct dma_buf_export_sync_file` and `struct dma_buf_import_sync_file` (same layout).
#[repr(C)]
struct SyncFile {
    flags: u32,
    fd: i32,
}

/// `_IOC(dir, ty, nr, size)` of the Linux ioctl encoding (dir 1 = write, 3 = read and write).
const fn ioc(dir: u64, ty: u8, nr: u8, size: usize) -> u64 {
    (dir << 30) | ((size as u64) << 16) | ((ty as u64) << 8) | nr as u64
}

/// `name` from the `dlopen` handle `lib`, typed as the function pointer type `F`.
///
/// # Safety
/// `F` must be the C signature of `name`.
unsafe fn sym<F: Copy>(lib: *mut c_void, name: &CStr) -> Result<F, String> {
    let found =
        glfn::symbol(lib, name).ok_or_else(|| format!("{} not found", name.to_string_lossy()))?;
    assert_eq!(size_of::<F>(), size_of::<*mut c_void>());
    // SAFETY: the caller guarantees `F` is the function's signature; sizes match.
    Ok(unsafe { std::mem::transmute_copy::<*mut c_void, F>(&found) })
}

/// Whether the space-separated extension list `list` names `name`.
pub fn has_extension(list: &str, name: &str) -> bool {
    list.split_ascii_whitespace().any(|e| e == name)
}

/// Modifiers to offer the allocator: those GTK accepts for XRGB8888, minus the ones this EGL can
/// only sample from (`egl`: modifier and "external only", when the driver lists them).
pub fn choose_modifiers(gdk: &[(u32, u64)], egl: &[(u64, bool)]) -> Vec<u64> {
    let mut chosen: Vec<u64> = gdk
        .iter()
        .filter(|&&(fourcc, modifier)| fourcc == FOURCC_XRGB8888 && modifier != MOD_INVALID)
        .map(|&(_, modifier)| modifier)
        .filter(|m| {
            egl.is_empty()
                || egl
                    .iter()
                    .any(|&(e, external_only)| e == *m && !external_only)
        })
        .collect();
    chosen.sort_unstable();
    chosen.dedup();
    chosen
}

/// The `eglCreateImageKHR` attributes that import `memory`.
fn import_attributes(memory: &Memory) -> Vec<i32> {
    let mut attributes = vec![
        EGL_WIDTH,
        memory.width as i32,
        EGL_HEIGHT,
        memory.height as i32,
        EGL_LINUX_DRM_FOURCC_EXT,
        FOURCC_XRGB8888 as i32,
    ];
    for (plane, names) in memory.planes.iter().zip(PLANE_ATTRIBUTES) {
        attributes.extend([
            names[0],
            plane.fd.as_raw_fd(),
            names[1],
            plane.offset as i32,
            names[2],
            plane.stride as i32,
        ]);
        attributes.extend([
            names[3],
            memory.modifier as u32 as i32,
            names[4],
            (memory.modifier >> 32) as u32 as i32,
        ]);
    }
    attributes.push(EGL_NONE);
    attributes
}

// --- GBM ---------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Gbm {
    create_device: unsafe extern "C" fn(c_int) -> *mut c_void,
    device_destroy: unsafe extern "C" fn(*mut c_void),
    bo_create:
        unsafe extern "C" fn(*mut c_void, u32, u32, u32, *const u64, u32, u32) -> *mut c_void,
    plane_count: unsafe extern "C" fn(*mut c_void) -> c_int,
    fd_for_plane: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    stride_for_plane: unsafe extern "C" fn(*mut c_void, c_int) -> u32,
    offset: unsafe extern "C" fn(*mut c_void, c_int) -> u32,
    modifier: unsafe extern "C" fn(*mut c_void) -> u64,
    bo_destroy: unsafe extern "C" fn(*mut c_void),
}

impl Gbm {
    fn load() -> Result<Gbm, String> {
        if std::env::var("LANTERNA_OFFLOAD_FAIL").is_ok_and(|v| v == "gbm") {
            return Err("libgbm not loaded (LANTERNA_OFFLOAD_FAIL=gbm)".into());
        }
        let lib = glfn::open(&[c"libgbm.so.1"]).ok_or("libgbm.so.1 not found")?;
        // SAFETY: each type below is the prototype of the named function in gbm.h (mesa 21.3+).
        unsafe {
            Ok(Gbm {
                create_device: sym(lib, c"gbm_create_device")?,
                device_destroy: sym(lib, c"gbm_device_destroy")?,
                bo_create: sym(lib, c"gbm_bo_create_with_modifiers2")?,
                plane_count: sym(lib, c"gbm_bo_get_plane_count")?,
                fd_for_plane: sym(lib, c"gbm_bo_get_fd_for_plane")?,
                stride_for_plane: sym(lib, c"gbm_bo_get_stride_for_plane")?,
                offset: sym(lib, c"gbm_bo_get_offset")?,
                modifier: sym(lib, c"gbm_bo_get_modifier")?,
                bo_destroy: sym(lib, c"gbm_bo_destroy")?,
            })
        }
    }
}

/// A GBM device on a DRM render node.
struct Device {
    gbm: Gbm,
    raw: *mut c_void,
    /// Closed after the device is destroyed (fields drop after `Drop::drop`).
    _fd: OwnedFd,
}

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: `raw` came from `gbm_create_device` and every buffer holds an `Arc` to this device.
        unsafe { (self.gbm.device_destroy)(self.raw) }
    }
}

impl Device {
    fn open(gbm: Gbm, path: &CStr) -> Result<Rc<Device>, String> {
        // SAFETY: `path` is NUL-terminated; the result is checked.
        let fd = unsafe { libc::open(path.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
        if fd < 0 {
            return Err(format!("cannot open {}", path.to_string_lossy()));
        }
        // SAFETY: `fd` was just opened and nothing else owns it.
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        // SAFETY: `fd` is an open DRM node; the device does not take ownership of it.
        let raw = unsafe { (gbm.create_device)(fd.as_raw_fd()) };
        if raw.is_null() {
            return Err(format!("no GBM device on {}", path.to_string_lossy()));
        }
        Ok(Rc::new(Device { gbm, raw, _fd: fd }))
    }

    /// A `width` x `height` XRGB8888 buffer with one of `modifiers`.
    fn allocate(
        self: &Rc<Self>,
        width: u32,
        height: u32,
        modifiers: &[u64],
    ) -> Result<Memory, String> {
        let gbm = self.gbm;
        // Scan-out first, so the compositor can put the buffer straight on a display plane; some
        // drivers refuse that flag with explicit modifiers.
        let bo = [
            GBM_BO_USE_RENDERING | GBM_BO_USE_SCANOUT,
            GBM_BO_USE_RENDERING,
        ]
        .into_iter()
        // SAFETY: `modifiers` is a valid array of `len` entries; the result is checked.
        .map(|flags| unsafe {
            (gbm.bo_create)(
                self.raw,
                width,
                height,
                FOURCC_XRGB8888,
                modifiers.as_ptr(),
                modifiers.len() as u32,
                flags,
            )
        })
        .find(|bo| !bo.is_null())
        .ok_or_else(|| format!("GBM cannot allocate a {width}x{height} buffer"))?;
        // From here the buffer is freed by `Memory::drop`, also on the error paths.
        // SAFETY: `bo` is a live buffer object.
        let modifier = unsafe { (gbm.modifier)(bo) };
        let mut memory = Memory {
            device: self.clone(),
            bo,
            width,
            height,
            modifier,
            planes: Vec::new(),
        };
        // SAFETY: as above.
        let count = unsafe { (gbm.plane_count)(bo) };
        if !(1..=MAX_PLANES as c_int).contains(&count) {
            return Err(format!("unexpected plane count {count}"));
        }
        for plane in 0..count {
            // SAFETY: `plane` is below the plane count; each call returns a new descriptor.
            let fd = unsafe { (gbm.fd_for_plane)(bo, plane) };
            if fd < 0 {
                return Err("GBM cannot export the buffer".into());
            }
            // SAFETY: `fd` is a new descriptor that nothing else owns; `plane` is valid.
            let (fd, stride, offset) = unsafe {
                (
                    OwnedFd::from_raw_fd(fd),
                    (gbm.stride_for_plane)(bo, plane),
                    (gbm.offset)(bo, plane),
                )
            };
            memory.planes.push(Plane { fd, offset, stride });
        }
        Ok(memory)
    }
}

/// The plane descriptors of one buffer.
pub struct Plane {
    pub fd: OwnedFd,
    pub offset: u32,
    pub stride: u32,
}

/// One GPU buffer and its descriptors. Owned by the ring on the main thread; freed only once no
/// texture made from it is left (see [`Buffer::held`]).
pub struct Memory {
    device: Rc<Device>,
    bo: *mut c_void,
    pub width: u32,
    pub height: u32,
    pub modifier: u64,
    pub planes: Vec<Plane>,
}

impl Drop for Memory {
    fn drop(&mut self) {
        self.planes.clear();
        // SAFETY: `bo` came from this device, which is still alive, and is destroyed once.
        unsafe { (self.device.gbm.bo_destroy)(self.bo) }
    }
}

// --- EGL and GL --------------------------------------------------------------------------------

type CreateImage =
    unsafe extern "C" fn(*mut c_void, *mut c_void, u32, *mut c_void, *const i32) -> *mut c_void;
type DestroyImage = unsafe extern "C" fn(*mut c_void, *mut c_void) -> u32;
type QueryModifiers =
    unsafe extern "C" fn(*mut c_void, i32, i32, *mut u64, *mut u32, *mut i32) -> u32;
type CreateSync = unsafe extern "C" fn(*mut c_void, u32, *const i32) -> *mut c_void;
type DestroySync = unsafe extern "C" fn(*mut c_void, *mut c_void) -> u32;
type DupFenceFd = unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32;
type WaitSync = unsafe extern "C" fn(*mut c_void, *mut c_void, i32) -> i32;
type QueryDisplayAttrib = unsafe extern "C" fn(*mut c_void, i32, *mut isize) -> u32;
type QueryDeviceString = unsafe extern "C" fn(*mut c_void, i32) -> *const c_char;
type ProcAddress = unsafe extern "C" fn(*const c_char) -> *mut c_void;

/// EGL entry points for the display of the current context.
struct Egl {
    display: *mut c_void,
    create_image: CreateImage,
    destroy_image: DestroyImage,
    query_modifiers: QueryModifiers,
    /// `EGL_ANDROID_native_fence_sync`, when present.
    fence: Option<(CreateSync, DestroySync, DupFenceFd)>,
    /// `EGL_KHR_wait_sync` (the GPU waits for a fence), when present with native fences.
    wait_sync: Option<WaitSync>,
    /// The render node of the GPU the display runs on, when EGL says.
    render_node: Option<CString>,
}

impl Egl {
    fn for_current_context() -> Result<Egl, String> {
        let lib = glfn::open(&[c"libEGL.so.1"]).ok_or("libEGL.so.1 not found")?;
        // SAFETY: core EGL 1.4 prototypes.
        let (current_context, current_display, query_string, proc_address) = unsafe {
            (
                sym::<unsafe extern "C" fn() -> *mut c_void>(lib, c"eglGetCurrentContext")?,
                sym::<unsafe extern "C" fn() -> *mut c_void>(lib, c"eglGetCurrentDisplay")?,
                sym::<unsafe extern "C" fn(*mut c_void, i32) -> *const c_char>(
                    lib,
                    c"eglQueryString",
                )?,
                sym::<ProcAddress>(lib, c"eglGetProcAddress")?,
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
            create_image,
            destroy_image,
            query_modifiers,
            fence,
            wait_sync,
            render_node,
        })
    }

    /// The XRGB8888 modifiers EGL can import, with their "external only" flag.
    fn modifiers(&self) -> Vec<(u64, bool)> {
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

struct Gl {
    gen_textures: unsafe extern "system" fn(i32, *mut u32),
    delete_textures: unsafe extern "system" fn(i32, *const u32),
    bind_texture: unsafe extern "system" fn(u32, u32),
    tex_parameteri: unsafe extern "system" fn(u32, u32, i32),
    image_target_texture: unsafe extern "system" fn(u32, *mut c_void),
    gen_framebuffers: unsafe extern "system" fn(i32, *mut u32),
    delete_framebuffers: unsafe extern "system" fn(i32, *const u32),
    bind_framebuffer: unsafe extern "system" fn(u32, u32),
    framebuffer_texture: unsafe extern "system" fn(u32, u32, u32, u32, i32),
    framebuffer_status: unsafe extern "system" fn(u32) -> u32,
    viewport: unsafe extern "system" fn(i32, i32, i32, i32),
    clear_color: glfn::ClearColor,
    clear: glfn::Clear,
    flush: unsafe extern "system" fn(),
    finish: unsafe extern "system" fn(),
}

impl Gl {
    fn load(loader: &GlLoader) -> Result<Gl, String> {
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

// --- Render targets ----------------------------------------------------------------------------

/// A buffer with the GL objects that let mpv draw into it.
pub struct Buffer {
    pub memory: Memory,
    /// Textures made from this buffer that GTK has not released yet. GTK's release callback
    /// lowers it from whatever thread it runs on; zero (or less) means free.
    held: Arc<AtomicIsize>,
    image: *mut c_void,
    texture: u32,
    pub fbo: u32,
}

impl Buffer {
    /// GTK and the compositor are done with the buffer.
    fn is_free(&self) -> bool {
        self.held.load(Ordering::Acquire) <= 0
    }

    /// Counts one more texture made from this buffer. The caller lowers the returned count by one
    /// when GTK releases that texture, or at once if the texture could not be made.
    pub fn hold(&self) -> Arc<AtomicIsize> {
        self.held.fetch_add(1, Ordering::AcqRel);
        self.held.clone()
    }
}

/// Memory GTK still uses after its buffer left the ring (new size, or shutdown).
struct Retired {
    /// Kept only to be dropped (freed) once `held` reaches zero.
    _memory: Memory,
    held: Arc<AtomicIsize>,
}

impl Retired {
    fn in_use(&self) -> bool {
        self.held.load(Ordering::Acquire) > 0
    }
}

/// The render targets of the offload path, for the GL context that was current at creation. Every
/// method needs that context current.
pub struct Targets {
    device: Rc<Device>,
    egl: Egl,
    gl: Gl,
    modifiers: Vec<u64>,
    size: (u32, u32),
    buffers: Vec<Buffer>,
    /// Freed (on this thread) once GTK has released them.
    retired: Vec<Retired>,
    /// The GPU's end-of-frame fence is handed to the buffer; false after a failure (then glFinish).
    import_fence: bool,
    /// Before drawing into a buffer again the GPU waits for the compositor's reads; false after a
    /// failure (then the CPU waits, briefly).
    gpu_wait: bool,
}

impl Targets {
    /// Sets up GBM and EGL for the current context. `gdk_formats` are the dmabuf formats GTK accepts.
    pub fn new(loader: &GlLoader, gdk_formats: &[(u32, u64)]) -> Result<Targets, String> {
        let gl = Gl::load(loader)?;
        let egl = Egl::for_current_context()?;
        let gbm = Gbm::load()?;
        let node = egl
            .render_node
            .clone()
            .or_else(first_render_node)
            .ok_or("no DRM render node")?;
        let device = Device::open(gbm, &node)?;
        let modifiers = choose_modifiers(gdk_formats, &egl.modifiers());
        if modifiers.is_empty() {
            return Err("GTK and EGL share no XRGB8888 layout".into());
        }
        let import_fence = egl.fence.is_some();
        let gpu_wait = egl.wait_sync.is_some();
        let buffers = Vec::new();
        Ok(Targets {
            device,
            egl,
            gl,
            modifiers,
            size: (0, 0),
            buffers,
            retired: Vec::new(),
            import_fence,
            gpu_wait,
        })
    }

    /// Description for the log: node, layout and sync method.
    pub fn describe(&self) -> String {
        let modifier = self
            .buffers
            .first()
            .map_or(MOD_INVALID, |b| b.memory.modifier);
        let sync = if self.import_fence {
            "fence"
        } else {
            "glFinish"
        };
        let wait = if self.gpu_wait { "GPU" } else { "CPU" };
        format!("XR24 modifier {modifier:#x}, sync by {sync}, reads awaited by the {wait}")
    }

    /// A free buffer of `width` x `height`, allocating one if needed; `None` when GTK still holds
    /// all of them (a release will ask for the redraw again).
    pub fn acquire(&mut self, width: u32, height: u32) -> Result<Option<usize>, String> {
        self.retired.retain(Retired::in_use);
        if self.size != (width, height) {
            // Buffers GTK still shows wait in `retired`.
            self.retire_buffers();
            self.size = (width, height);
        }
        if let Some(i) = self.buffers.iter().position(Buffer::is_free) {
            self.wait_for_readers(i);
            return Ok(Some(i));
        }
        if self.buffers.len() >= MAX_BUFFERS {
            return Ok(None);
        }
        let buffer = self.create(width, height)?;
        self.buffers.push(buffer);
        Ok(Some(self.buffers.len() - 1))
    }

    /// The buffer `acquire` returned.
    pub fn buffer(&self, index: usize) -> &Buffer {
        &self.buffers[index]
    }

    fn create(&self, width: u32, height: u32) -> Result<Buffer, String> {
        let memory = self.device.allocate(width, height, &self.modifiers)?;
        let attributes = import_attributes(&memory);
        let (gl, egl) = (&self.gl, &self.egl);
        // SAFETY: the attribute list is EGL_NONE-terminated and its descriptors are open; the
        // context is current (caller's contract), so the GL calls act on it.
        unsafe {
            let image = (egl.create_image)(
                egl.display,
                std::ptr::null_mut(),
                EGL_LINUX_DMA_BUF_EXT,
                std::ptr::null_mut(),
                attributes.as_ptr(),
            );
            if image.is_null() {
                return Err("EGL cannot import the buffer".into());
            }
            let mut texture = 0;
            (gl.gen_textures)(1, &mut texture);
            (gl.bind_texture)(TEXTURE_2D, texture);
            (gl.tex_parameteri)(TEXTURE_2D, TEXTURE_MIN_FILTER, LINEAR);
            (gl.tex_parameteri)(TEXTURE_2D, TEXTURE_MAG_FILTER, LINEAR);
            (gl.image_target_texture)(TEXTURE_2D, image);
            (gl.bind_texture)(TEXTURE_2D, 0);
            let mut fbo = 0;
            (gl.gen_framebuffers)(1, &mut fbo);
            (gl.bind_framebuffer)(FRAMEBUFFER, fbo);
            (gl.framebuffer_texture)(FRAMEBUFFER, COLOR_ATTACHMENT0, TEXTURE_2D, texture, 0);
            let status = (gl.framebuffer_status)(FRAMEBUFFER);
            (gl.bind_framebuffer)(FRAMEBUFFER, 0);
            let buffer = Buffer {
                memory,
                held: Arc::new(AtomicIsize::new(0)),
                image,
                texture,
                fbo,
            };
            if status != FRAMEBUFFER_COMPLETE {
                self.delete_gl_objects(&buffer);
                return Err(format!(
                    "the buffer cannot be drawn into (framebuffer status {status:#x})"
                ));
            }
            Ok(buffer)
        }
    }

    /// Paints `buffer` black (used to check a buffer before any video is drawn).
    pub fn clear(&self, buffer: &Buffer) {
        let gl = &self.gl;
        // SAFETY: the context is current and `buffer.fbo` belongs to it.
        unsafe {
            (gl.bind_framebuffer)(FRAMEBUFFER, buffer.fbo);
            (gl.viewport)(
                0,
                0,
                buffer.memory.width as i32,
                buffer.memory.height as i32,
            );
            (gl.clear_color)(0.0, 0.0, 0.0, 1.0);
            (gl.clear)(glfn::COLOR_BUFFER_BIT);
            (gl.bind_framebuffer)(FRAMEBUFFER, 0);
        }
    }

    /// Makes whoever reads `buffer` next wait for the drawing just submitted: the GPU's fence goes
    /// into the dmabuf (as the compositor and GTK expect), or, without fences, the CPU waits here.
    pub fn finish(&mut self, index: usize) {
        if self.import_fence {
            let dmabuf = self.buffers[index].memory.planes[0].fd.as_raw_fd();
            if self.fence_into(dmabuf) {
                return;
            }
            eprintln!(
                "lanterna: cannot attach the GPU fence to the video buffer; waiting for the GPU instead"
            );
            self.import_fence = false;
        }
        // SAFETY: the context is current.
        unsafe { (self.gl.finish)() }
    }

    fn fence_into(&self, dmabuf: RawFd) -> bool {
        let Some((create, destroy, dup)) = self.egl.fence else {
            return false;
        };
        let attributes = [
            EGL_SYNC_NATIVE_FENCE_FD_ANDROID,
            EGL_NO_NATIVE_FENCE_FD_ANDROID,
            EGL_NONE,
        ];
        // SAFETY: the context is current; the sync object is destroyed here and the duplicated
        // descriptor is owned (closed) below.
        let fd = unsafe {
            let sync = create(
                self.egl.display,
                EGL_SYNC_NATIVE_FENCE_ANDROID,
                attributes.as_ptr(),
            );
            if sync.is_null() {
                return false;
            }
            // The fence only gets a descriptor once it is submitted.
            (self.gl.flush)();
            let fd = dup(self.egl.display, sync);
            destroy(self.egl.display, sync);
            if fd < 0 {
                return false;
            }
            OwnedFd::from_raw_fd(fd)
        };
        let request = SyncFile {
            flags: DMA_BUF_SYNC_WRITE,
            fd: fd.as_raw_fd(),
        };
        // SAFETY: `dmabuf` is an open dmabuf descriptor and `request` matches the ioctl's struct.
        unsafe { libc::ioctl(dmabuf, DMA_BUF_IOCTL_IMPORT_SYNC_FILE as _, &request) == 0 }
    }

    /// Before mpv draws into a buffer again, makes sure the compositor (or GTK) is done reading it.
    /// Drivers with implicit sync would wait anyway; others (NVIDIA) need it said.
    fn wait_for_readers(&mut self, index: usize) {
        let dmabuf = self.buffers[index].memory.planes[0].fd.as_raw_fd();
        if self.gpu_wait {
            if self.gpu_wait_for(dmabuf) {
                return;
            }
            eprintln!("lanterna: the GPU cannot wait for the compositor; the CPU waits instead");
            self.gpu_wait = false;
        }
        let mut poll = libc::pollfd {
            fd: dmabuf,
            events: libc::POLLOUT,
            revents: 0,
        };
        // SAFETY: one valid `pollfd`; a dmabuf is writable once every fence on it has signalled.
        unsafe { libc::poll(&mut poll, 1, READ_WAIT_MS) };
    }

    /// Makes the GPU wait, before the next commands, for every fence on `dmabuf` (readers too).
    fn gpu_wait_for(&self, dmabuf: RawFd) -> bool {
        let (Some((create, destroy, _)), Some(wait)) = (self.egl.fence, self.egl.wait_sync) else {
            return false;
        };
        // "About to write": the sync file waits for readers and writers.
        let mut request = SyncFile {
            flags: DMA_BUF_SYNC_WRITE,
            fd: -1,
        };
        // SAFETY: `dmabuf` is an open dmabuf and `request` matches the ioctl's struct.
        if unsafe { libc::ioctl(dmabuf, DMA_BUF_IOCTL_EXPORT_SYNC_FILE as _, &mut request) } != 0
            || request.fd < 0
        {
            return false;
        }
        // SAFETY: the ioctl returned a new descriptor that nothing else owns.
        let fence = unsafe { OwnedFd::from_raw_fd(request.fd) };
        let attributes = [
            EGL_SYNC_NATIVE_FENCE_FD_ANDROID,
            fence.as_raw_fd(),
            EGL_NONE,
        ];
        // SAFETY: the context is current. On success EGL owns the descriptor (and closes it with
        // the sync object); on failure it is still ours and closes when `fence` drops.
        unsafe {
            let sync = create(
                self.egl.display,
                EGL_SYNC_NATIVE_FENCE_ANDROID,
                attributes.as_ptr(),
            );
            if sync.is_null() {
                return false;
            }
            let _ = fence.into_raw_fd();
            let waited = wait(self.egl.display, sync, 0) == 1;
            destroy(self.egl.display, sync);
            waited
        }
    }

    fn delete_gl_objects(&self, buffer: &Buffer) {
        let gl = &self.gl;
        // SAFETY: the context is current and the objects belong to it; the image to its display.
        unsafe {
            (gl.delete_framebuffers)(1, &buffer.fbo);
            (gl.delete_textures)(1, &buffer.texture);
            (self.egl.destroy_image)(self.egl.display, buffer.image);
        }
    }

    /// Deletes the ring's GL objects; memory GTK still uses moves to `retired`, the rest is freed.
    fn retire_buffers(&mut self) {
        for buffer in std::mem::take(&mut self.buffers) {
            self.delete_gl_objects(&buffer);
            if !buffer.is_free() {
                self.retired.push(Retired {
                    _memory: buffer.memory,
                    held: buffer.held,
                });
            }
        }
    }

    /// Frees every GL object (context current). Memory GTK still uses is freed on this thread once
    /// GTK releases it.
    pub fn release(mut self) {
        self.retire_buffers();
        let mut retired = std::mem::take(&mut self.retired);
        retired.retain(Retired::in_use);
        if retired.is_empty() {
            return;
        }
        glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
            retired.retain(Retired::in_use);
            if retired.is_empty() {
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
    }
}

/// The first render node, for drivers whose EGL does not name its device.
fn first_render_node() -> Option<CString> {
    (128..192)
        .map(|n| CString::new(format!("/dev/dri/renderD{n}")).expect("no NUL in the path"))
        // SAFETY: `path` is NUL-terminated.
        .find(|path| unsafe { libc::access(path.as_ptr(), libc::R_OK | libc::W_OK) } == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `DRM_FORMAT_MOD_LINEAR`.
    const MOD_LINEAR: u64 = 0;

    #[test]
    fn ioctl_number_matches_the_kernel_header() {
        // _IOW('b', 3, struct dma_buf_import_sync_file) from linux/dma-buf.h.
        assert_eq!(DMA_BUF_IOCTL_IMPORT_SYNC_FILE, 0x4008_6203);
        // _IOWR('b', 2, struct dma_buf_export_sync_file).
        assert_eq!(DMA_BUF_IOCTL_EXPORT_SYNC_FILE, 0xC008_6202);
        assert_eq!(FOURCC_XRGB8888, 0x3432_5258);
    }

    #[test]
    fn extensions_match_whole_names() {
        let list = "EGL_EXT_image_dma_buf_import EGL_EXT_image_dma_buf_import_modifiers";
        assert!(has_extension(list, "EGL_EXT_image_dma_buf_import"));
        assert!(has_extension(
            list,
            "EGL_EXT_image_dma_buf_import_modifiers"
        ));
        assert!(!has_extension(list, "EGL_EXT_image_dma_buf"));
        assert!(!has_extension("", "EGL_EXT_image_dma_buf_import"));
    }

    #[test]
    fn modifiers_are_those_gtk_takes_and_egl_can_render_to() {
        let other = u32::from_le_bytes(*b"AR24");
        let xr24 = FOURCC_XRGB8888;
        let gdk = [
            (xr24, 7),
            (xr24, MOD_LINEAR),
            (xr24, MOD_INVALID),
            (other, 9),
            (xr24, 5),
        ];
        // 5 is sample-only for EGL, 9 is another format, the implicit layout cannot be described.
        let egl = [(MOD_LINEAR, false), (5, true), (7, false), (9, false)];
        assert_eq!(choose_modifiers(&gdk, &egl), vec![MOD_LINEAR, 7]);
        // A driver that lists nothing: trust GTK's list.
        assert_eq!(choose_modifiers(&gdk, &[]), vec![MOD_LINEAR, 5, 7]);
        assert!(choose_modifiers(&[(other, MOD_LINEAR)], &egl).is_empty());
    }
}
