//! The OpenGL render context: the render API function table, its raw parameter structs and the callbacks.

use super::*;

type RenderUpdateFn = unsafe extern "C" fn(*mut c_void);

type GetProcAddressFn = unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void;

pub(super) struct RenderFns {
    create: unsafe extern "C" fn(*mut *mut c_void, Handle, *mut RawRenderParam) -> c_int,
    set_update_callback: unsafe extern "C" fn(*mut c_void, Option<RenderUpdateFn>, *mut c_void),
    update: unsafe extern "C" fn(*mut c_void) -> u64,
    render: unsafe extern "C" fn(*mut c_void, *mut RawRenderParam) -> c_int,
    report_swap: unsafe extern "C" fn(*mut c_void),
    free: unsafe extern "C" fn(*mut c_void),
}

/// `mpv_render_param`.
#[repr(C)]
struct RawRenderParam {
    kind: c_int,
    data: *mut c_void,
}

/// `mpv_opengl_init_params`.
#[repr(C)]
struct RawGlInitParams {
    get_proc_address: GetProcAddressFn,
    get_proc_address_ctx: *mut c_void,
}

/// `mpv_opengl_fbo`.
#[repr(C)]
struct RawGlFbo {
    fbo: c_int,
    w: c_int,
    h: c_int,
    internal_format: c_int,
}

const RENDER_PARAM_INVALID: c_int = 0;

const RENDER_PARAM_API_TYPE: c_int = 1;

const RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;

const RENDER_PARAM_OPENGL_FBO: c_int = 3;

const RENDER_PARAM_FLIP_Y: c_int = 4;
/// `MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME`
const RENDER_PARAM_BLOCK_FOR_TARGET_TIME: c_int = 12;
/// `MPV_RENDER_PARAM_SKIP_RENDERING`
const RENDER_PARAM_SKIP_RENDERING: c_int = 13;

const RENDER_UPDATE_FRAME: u64 = 1;

pub(super) fn load_render_fns(lib: &Library) -> Option<RenderFns> {
    macro_rules! opt_sym {
        ($name:literal) => {
            // SAFETY: the declared signature matches the one in mpv/render.h.
            *unsafe { lib.get(concat!($name, "\0").as_bytes()) }.ok()?
        };
    }
    Some(RenderFns {
        create: opt_sym!("mpv_render_context_create"),
        set_update_callback: opt_sym!("mpv_render_context_set_update_callback"),
        update: opt_sym!("mpv_render_context_update"),
        render: opt_sym!("mpv_render_context_render"),
        report_swap: opt_sym!("mpv_render_context_report_swap"),
        free: opt_sym!("mpv_render_context_free"),
    })
}

/// Callbacks a [`GlRenderContext`] needs from its host.
pub struct GlRenderCallbacks {
    /// Resolves an OpenGL function by name; returns its address, or 0 when unknown. Called while
    /// the render context is created and possibly again from `render`, always on the thread that
    /// calls into the context.
    pub get_proc_address: Box<dyn Fn(&str) -> usize + Send + Sync>,
    /// Called by libmpv from any thread when a new frame should be drawn. It must return quickly
    /// and must not call back into libmpv or into this context.
    pub on_update: Box<dyn Fn() + Send + Sync>,
}

pub(super) struct RenderShared {
    pub(super) callbacks: GlRenderCallbacks,
    /// `true` while callbacks may still be delivered. Cleared (under the lock) before the context
    /// is freed, so no host callback runs once [`GlRenderContext::free`] has returned.
    pub(super) active: Mutex<bool>,
}

/// `glFenceSync` as libmpv's render API sees it: creates no sync object and returns null.
///
/// libmpv 0.40 and 0.41 create a fence after every rendered frame and delete it only when they
/// swap buffers themselves, which never happens with the render API (the host presents), so one
/// fence leaks per frame (mpv issue #17217, fixed after 0.41). With Mesa drivers such as virgl
/// each fence holds a file descriptor, and the process stops at the descriptor limit after about
/// half a minute of video; elsewhere it leaks a little driver memory per frame. Every libmpv use
/// of the result checks for null, so mpv simply stops creating these fences, as fixed versions
/// do. The only other libmpv user is the reuse guard of persistently mapped upload buffers,
/// needed only by direct rendering, which the player turns off with the render API.
pub(super) unsafe extern "C" fn no_fence_sync(_condition: u32, _flags: u32) -> *mut c_void {
    std::ptr::null_mut()
}

pub(super) unsafe extern "C" fn gl_proc_trampoline(
    ctx: *mut c_void,
    name: *const c_char,
) -> *mut c_void {
    if ctx.is_null() || name.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: `ctx` is the `RenderShared` kept alive by `GlRenderContext` for as long as libmpv
    // can call this function; `name` is a NUL-terminated string owned by libmpv.
    let (shared, name) = unsafe { (&*(ctx as *const RenderShared), CStr::from_ptr(name)) };
    let Ok(name) = name.to_str() else {
        return std::ptr::null_mut();
    };
    if name == "glFenceSync" {
        return no_fence_sync as *mut c_void;
    }
    // A panic must not unwind into C.
    catch_unwind(AssertUnwindSafe(|| {
        (shared.callbacks.get_proc_address)(name)
    }))
    .unwrap_or(0) as *mut c_void
}

unsafe extern "C" fn render_update_trampoline(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: `ctx` is the `RenderShared` kept alive by `GlRenderContext`; the update callback is
    // unregistered (which waits for a running callback) before it is dropped.
    let shared = unsafe { &*(ctx as *const RenderShared) };
    let active = lock(&shared.active);
    if *active {
        // A panic must not unwind into C.
        let _ = catch_unwind(AssertUnwindSafe(|| (shared.callbacks.on_update)()));
    }
}

/// An OpenGL `mpv_render_context`: lets libmpv draw video into a framebuffer owned by the host
/// (needed on macOS, where mpv ignores `wid`). Requires the mpv instance to use `vo=libmpv`.
///
/// libmpv's rules, which the caller must follow: create, `render`, `update`, `report_swap` and
/// `free` with the OpenGL context that was current at creation made current on the calling thread,
/// and free this context before the [`Mpv`] it was created from is destroyed.
pub struct GlRenderContext {
    lib: Arc<MpvLib>,
    ctx: *mut c_void,
    shared: Box<RenderShared>,
}

// SAFETY: libmpv allows the render context to be used from any thread as long as calls are not
// concurrent; callers serialise access (the player keeps it behind a mutex).
unsafe impl Send for GlRenderContext {}

impl std::fmt::Debug for GlRenderContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GlRenderContext").finish_non_exhaustive()
    }
}

impl GlRenderContext {
    /// Creates the context on `mpv`, which must have been created with `vo=libmpv`. The OpenGL
    /// context must be current on this thread.
    pub fn new(mpv: &Mpv, callbacks: GlRenderCallbacks) -> Result<GlRenderContext> {
        let lib = Arc::clone(&mpv.lib);
        let Some(r) = lib.f.render.as_ref() else {
            return Err(CoreError::Unsupported(
                "this libmpv build has no render API".into(),
            ));
        };
        let shared = Box::new(RenderShared {
            callbacks,
            active: Mutex::new(true),
        });
        let shared_ptr = (&*shared as *const RenderShared)
            .cast_mut()
            .cast::<c_void>();
        let mut init = RawGlInitParams {
            get_proc_address: gl_proc_trampoline,
            get_proc_address_ctx: shared_ptr,
        };
        let mut api = *b"opengl\0";
        let mut params = [
            RawRenderParam {
                kind: RENDER_PARAM_API_TYPE,
                data: api.as_mut_ptr().cast(),
            },
            RawRenderParam {
                kind: RENDER_PARAM_OPENGL_INIT_PARAMS,
                data: (&raw mut init).cast(),
            },
            RawRenderParam {
                kind: RENDER_PARAM_INVALID,
                data: std::ptr::null_mut(),
            },
        ];
        let mut ctx: *mut c_void = std::ptr::null_mut();
        // SAFETY: `params` is a valid INVALID-terminated array whose data pointers outlive the
        // call; `mpv.handle` is a live handle; `shared_ptr` stays valid for the context's life.
        let code = unsafe { (r.create)(&raw mut ctx, mpv.handle, params.as_mut_ptr()) };
        lib.check(code)?;
        if ctx.is_null() {
            return Err(CoreError::Unsupported(
                "mpv returned no render context".into(),
            ));
        }
        // SAFETY: `ctx` is the context just created; `shared_ptr` outlives the registration
        // (it is unregistered in `free`, before `shared` is dropped).
        unsafe { (r.set_update_callback)(ctx, Some(render_update_trampoline), shared_ptr) };
        Ok(GlRenderContext { lib, ctx, shared })
    }

    fn fns(&self) -> &RenderFns {
        // Present: a context can only be created when the symbols were resolved.
        self.lib
            .f
            .render
            .as_ref()
            .expect("render symbols resolved at creation")
    }

    /// `true` when libmpv has a new frame that should be drawn with [`render`](Self::render).
    pub fn update(&self) -> bool {
        // SAFETY: `self.ctx` is a live render context.
        let flags = unsafe { (self.fns().update)(self.ctx) };
        flags & RENDER_UPDATE_FRAME != 0
    }

    /// Draws the current frame into framebuffer `fbo` of the given pixel size.
    pub fn render(&self, fbo: i32, width: i32, height: i32, flip_y: bool) -> Result<()> {
        let mut target = RawGlFbo {
            fbo,
            w: width,
            h: height,
            internal_format: 0,
        };
        let mut flip: c_int = c_int::from(flip_y);
        let mut params = [
            RawRenderParam {
                kind: RENDER_PARAM_OPENGL_FBO,
                data: (&raw mut target).cast(),
            },
            RawRenderParam {
                kind: RENDER_PARAM_FLIP_Y,
                data: (&raw mut flip).cast(),
            },
            RawRenderParam {
                kind: RENDER_PARAM_INVALID,
                data: std::ptr::null_mut(),
            },
        ];
        // SAFETY: `self.ctx` is live; `params` is INVALID-terminated and its pointees outlive the
        // call.
        let code = unsafe { (self.fns().render)(self.ctx, params.as_mut_ptr()) };
        self.lib.check(code)
    }

    /// Takes the frame mpv waits to have drawn, without drawing it and without waiting for its time: it is
    /// what the next [`render`](Self::render) draws.
    pub fn take_frame(&self) -> Result<()> {
        let (mut block, mut skip): (c_int, c_int) = (0, 1);
        let mut params = [
            RawRenderParam {
                kind: RENDER_PARAM_BLOCK_FOR_TARGET_TIME,
                data: (&raw mut block).cast(),
            },
            RawRenderParam {
                kind: RENDER_PARAM_SKIP_RENDERING,
                data: (&raw mut skip).cast(),
            },
            RawRenderParam {
                kind: RENDER_PARAM_INVALID,
                data: std::ptr::null_mut(),
            },
        ];
        // SAFETY: as in `render`; without a draw no target is needed.
        let code = unsafe { (self.fns().render)(self.ctx, params.as_mut_ptr()) };
        self.lib.check(code)
    }

    /// Tells libmpv the frame was presented (improves frame timing). Call after each swap.
    pub fn report_swap(&self) {
        // SAFETY: `self.ctx` is a live render context.
        unsafe { (self.fns().report_swap)(self.ctx) };
    }

    /// Frees the context. After this returns no callback reaches the host. Needs the OpenGL
    /// context current; must happen before the owning [`Mpv`] is destroyed.
    pub fn free(mut self) {
        self.release();
    }

    fn release(&mut self) {
        if self.ctx.is_null() {
            return;
        }
        let r = self.fns();
        // SAFETY: unregistering waits for a running update callback, so afterwards libmpv no
        // longer touches `shared`; the context is freed exactly once (pointer nulled below).
        unsafe { (r.set_update_callback)(self.ctx, None, std::ptr::null_mut()) };
        *lock(&self.shared.active) = false;
        // SAFETY: see above; no other call into this context can run (we own it by value / `&mut`).
        unsafe { (r.free)(self.ctx) };
        self.ctx = std::ptr::null_mut();
    }
}

impl Drop for GlRenderContext {
    fn drop(&mut self) {
        self.release();
    }
}
