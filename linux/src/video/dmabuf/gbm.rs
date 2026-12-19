//! The GBM side: the buffer objects that mpv draws into and the dmabuf descriptors GTK receives.

use super::*;

// --- GBM ---------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub(super) struct Gbm {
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
    pub(crate) fn load() -> Result<Gbm, String> {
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
pub(super) struct Device {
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
    pub(crate) fn open(gbm: Gbm, path: &CStr) -> Result<Rc<Device>, String> {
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
    pub(crate) fn allocate(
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
