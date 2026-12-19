//! The render targets: the ring of buffers shared between mpv and GTK, with their sync files.

use super::*;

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
pub(super) struct Retired {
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
            // Cleared first, so that the error read after the call is this call's.
            (self.egl.get_error)();
            let fd = dup(self.egl.display, sync);
            let error = (self.egl.get_error)();
            destroy(self.egl.display, sync);
            match fence_fd_outcome(fd, error) {
                FenceFd::Fd(fd) => OwnedFd::from_raw_fd(fd),
                FenceFd::Signalled => return true,
                FenceFd::Failed => return false,
            }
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
pub(super) fn first_render_node() -> Option<CString> {
    (128..192)
        .map(|n| CString::new(format!("/dev/dri/renderD{n}")).expect("no NUL in the path"))
        // SAFETY: `path` is NUL-terminated.
        .find(|path| unsafe { libc::access(path.as_ptr(), libc::R_OK | libc::W_OK) } == 0)
}

/// What `eglDupNativeFenceFDANDROID` gave.
#[derive(Debug, PartialEq)]
pub(super) enum FenceFd {
    Fd(RawFd),
    /// -1 with no error: the fence had already signalled, so there is nothing to wait for.
    Signalled,
    /// -1 with an error: the descriptor could not be made.
    Failed,
}

/// Reads the result of the duplication and the `eglGetError` value right after it.
pub(super) fn fence_fd_outcome(fd: i32, egl_error: i32) -> FenceFd {
    if fd >= 0 {
        FenceFd::Fd(fd)
    } else if egl_error == EGL_SUCCESS {
        FenceFd::Signalled
    } else {
        FenceFd::Failed
    }
}
