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

use crate::video::gl as glfn;
use crate::video::gl::GlLoader;

mod egl;
mod gbm;
mod targets;

use egl::*;
pub(crate) use gbm::*;
pub(crate) use targets::*;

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
const EGL_SUCCESS: i32 = 0x3000;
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

#[cfg(test)]
mod tests;
