//! Safe wrapper over libmpv, loaded at runtime. This is the only module with `unsafe` code.
//!
//! Invariants relied on throughout:
//! - `MpvLib` owns the `Library`; every function pointer copied out of it is only used while
//!   the `MpvLib` is alive, and each `Mpv` keeps an `Arc<MpvLib>`.
//! - A `*mut mpv_handle` is created once, used only through `&self` (libmpv's client API is
//!   thread-safe) and destroyed exactly once in `Drop`.
//! - `mpv_wait_event` must not run concurrently with itself on one handle: callers use a
//!   single event thread. The returned event is copied into owned Rust data before the next call.
//! - Strings handed to libmpv are NUL-terminated `CString`s that outlive the call; strings
//!   from libmpv are copied immediately and freed with `mpv_free` where the API requires it.

#![allow(unsafe_code)]

use std::ffi::{CStr, CString, c_char, c_int, c_ulong, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use libloading::Library;

use crate::error::{CoreError, Result};

type Handle = *mut c_void;

const FORMAT_NONE: c_int = 0;
const FORMAT_STRING: c_int = 1;
const FORMAT_FLAG: c_int = 3;
const FORMAT_INT64: c_int = 4;
const FORMAT_DOUBLE: c_int = 5;
const FORMAT_NODE: c_int = 6;
const FORMAT_NODE_ARRAY: c_int = 7;
const FORMAT_NODE_MAP: c_int = 8;
const FORMAT_BYTE_ARRAY: c_int = 9;

const EV_NONE: c_int = 0;
const EV_SHUTDOWN: c_int = 1;
const EV_LOG_MESSAGE: c_int = 2;
const EV_COMMAND_REPLY: c_int = 5;
const EV_START_FILE: c_int = 6;
const EV_END_FILE: c_int = 7;
const EV_FILE_LOADED: c_int = 8;
const EV_HOOK: c_int = 25;
const EV_SEEK: c_int = 20;
const EV_PLAYBACK_RESTART: c_int = 21;
const EV_PROPERTY_CHANGE: c_int = 22;

const ERROR_OPTION_NOT_FOUND: c_int = -5;
/// Options that exist only when libmpv is built with the feature they configure: `osc` needs Lua, which the macOS
/// build of libmpv leaves out. Switching off a feature that is not there is not an error.
const OPTIONAL_OPTIONS: &[&str] = &["osc"];

/// True when setting `key` failed only because this libmpv lacks the feature behind it.
fn missing_optional_option(key: &str, code: c_int) -> bool {
    code == ERROR_OPTION_NOT_FOUND && OPTIONAL_OPTIONS.contains(&key)
}

#[repr(C)]
#[derive(Clone, Copy)]
union RawNodeData {
    string: *mut c_char,
    flag: c_int,
    int64: i64,
    double_: f64,
    list: *mut RawNodeList,
    ba: *mut RawByteArray,
}

#[repr(C)]
struct RawNode {
    u: RawNodeData,
    format: c_int,
}

#[repr(C)]
struct RawNodeList {
    num: c_int,
    values: *mut RawNode,
    keys: *mut *mut c_char,
}

#[repr(C)]
struct RawByteArray {
    data: *mut c_void,
    size: usize,
}

#[repr(C)]
struct RawEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct RawEventProperty {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct RawEventLog {
    prefix: *const c_char,
    level: *const c_char,
    text: *const c_char,
    log_level: c_int,
}

#[repr(C)]
struct RawEventEndFile {
    reason: c_int,
    error: c_int,
    playlist_entry_id: i64,
    playlist_insert_id: i64,
    playlist_insert_num_entries: c_int,
}

#[repr(C)]
struct RawEventHook {
    name: *const c_char,
    id: u64,
}

type WakeupFn = unsafe extern "C" fn(*mut c_void);

struct Fns {
    client_api_version: unsafe extern "C" fn() -> c_ulong,
    error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    free: unsafe extern "C" fn(*mut c_void),
    create: unsafe extern "C" fn() -> Handle,
    initialize: unsafe extern "C" fn(Handle) -> c_int,
    terminate_destroy: unsafe extern "C" fn(Handle),
    set_option_string: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    command: unsafe extern "C" fn(Handle, *const *const c_char) -> c_int,
    command_async: unsafe extern "C" fn(Handle, u64, *const *const c_char) -> c_int,
    set_property: unsafe extern "C" fn(Handle, *const c_char, c_int, *mut c_void) -> c_int,
    set_property_string: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    get_property: unsafe extern "C" fn(Handle, *const c_char, c_int, *mut c_void) -> c_int,
    get_property_string: unsafe extern "C" fn(Handle, *const c_char) -> *mut c_char,
    observe_property: unsafe extern "C" fn(Handle, u64, *const c_char, c_int) -> c_int,
    request_log_messages: unsafe extern "C" fn(Handle, *const c_char) -> c_int,
    wait_event: unsafe extern "C" fn(Handle, f64) -> *mut RawEvent,
    set_wakeup_callback: unsafe extern "C" fn(Handle, Option<WakeupFn>, *mut c_void),
    free_node_contents: unsafe extern "C" fn(*mut RawNode),
    hook_add: unsafe extern "C" fn(Handle, u64, *const c_char, c_int) -> c_int,
    hook_continue: unsafe extern "C" fn(Handle, u64) -> c_int,
    /// Render API (`mpv/render.h`). Optional: some libmpv builds are compiled without it.
    render: Option<RenderFns>,
}

type RenderUpdateFn = unsafe extern "C" fn(*mut c_void);
type GetProcAddressFn = unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void;

struct RenderFns {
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
const RENDER_UPDATE_FRAME: u64 = 1;

fn load_render_fns(lib: &Library) -> Option<RenderFns> {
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

/// A loaded libmpv DLL.
pub struct MpvLib {
    f: Fns,
    // Keeps the DLL mapped for as long as the function pointers in `f` exist.
    _lib: Library,
}

impl std::fmt::Debug for MpvLib {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MpvLib").field("api_version", &self.client_api_version()).finish()
    }
}

/// Opens libmpv. On Windows an absolute path is loaded with `LOAD_WITH_ALTERED_SEARCH_PATH`, so the DLLs libmpv
/// depends on (FFmpeg's `avcodec-N.dll`, ...) are found in its own folder, not only in the executable's: that is
/// what lets the tests and `LANTERNA_MPV_DLL` use a libmpv outside the application folder.
///
/// # Safety
/// Loading a library runs its initialisation code.
unsafe fn open_library(path: &Path) -> std::result::Result<Library, libloading::Error> {
    #[cfg(windows)]
    if path.is_absolute() {
        use libloading::os::windows::{LOAD_WITH_ALTERED_SEARCH_PATH, Library as WinLibrary};
        // SAFETY: as for `Library::new`.
        return unsafe { WinLibrary::load_with_flags(path, LOAD_WITH_ALTERED_SEARCH_PATH) }.map(Library::from);
    }
    // SAFETY: as for `Library::new`.
    unsafe { Library::new(path) }
}

impl MpvLib {
    /// Loads the DLL at `path` and resolves every needed symbol.
    pub fn load(path: &Path) -> Result<Arc<MpvLib>> {
        // SAFETY: loading a DLL runs its initialisation code; the caller chooses the path.
        let lib = unsafe { open_library(path) }
            .map_err(|e| CoreError::LibraryLoad(format!("{}: {e}", path.display())))?;
        macro_rules! sym {
            ($name:literal) => {
                // SAFETY: the declared signature matches the one in mpv/client.h.
                *unsafe { lib.get(concat!($name, "\0").as_bytes()) }
                    .map_err(|e| CoreError::LibraryLoad(format!("missing symbol {}: {e}", $name)))?
            };
        }
        let f = Fns {
            client_api_version: sym!("mpv_client_api_version"),
            error_string: sym!("mpv_error_string"),
            free: sym!("mpv_free"),
            create: sym!("mpv_create"),
            initialize: sym!("mpv_initialize"),
            terminate_destroy: sym!("mpv_terminate_destroy"),
            set_option_string: sym!("mpv_set_option_string"),
            command: sym!("mpv_command"),
            command_async: sym!("mpv_command_async"),
            set_property: sym!("mpv_set_property"),
            set_property_string: sym!("mpv_set_property_string"),
            get_property: sym!("mpv_get_property"),
            get_property_string: sym!("mpv_get_property_string"),
            observe_property: sym!("mpv_observe_property"),
            request_log_messages: sym!("mpv_request_log_messages"),
            wait_event: sym!("mpv_wait_event"),
            set_wakeup_callback: sym!("mpv_set_wakeup_callback"),
            free_node_contents: sym!("mpv_free_node_contents"),
            hook_add: sym!("mpv_hook_add"),
            hook_continue: sym!("mpv_hook_continue"),
            render: load_render_fns(&lib),
        };
        Ok(Arc::new(MpvLib { f, _lib: lib }))
    }

    /// `mpv_client_api_version()`: major in the high 16 bits.
    pub fn client_api_version(&self) -> u32 {
        // SAFETY: no arguments, returns a plain integer.
        #[allow(clippy::unnecessary_cast)] // c_ulong is 32-bit on Windows, 64-bit elsewhere
        let v = unsafe { (self.f.client_api_version)() } as u32;
        v
    }

    /// Text for a libmpv error code.
    pub fn error_string(&self, code: i32) -> String {
        // SAFETY: returns a static NUL-terminated string (or null).
        let p = unsafe { (self.f.error_string)(code) };
        cstr_to_string(p)
    }

    fn check(&self, code: c_int) -> Result<()> {
        if code < 0 {
            Err(CoreError::Mpv { code, message: self.error_string(code) })
        } else {
            Ok(())
        }
    }
}

fn cstr_to_string(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        // SAFETY: callers pass NUL-terminated strings owned by libmpv, valid for this call.
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }
}

fn cstring(s: &str) -> Result<CString> {
    CString::new(s).map_err(|_| CoreError::InvalidArgument(format!("string contains NUL: {s:?}")))
}

/// Format used when observing a property.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MpvFormat {
    None,
    String,
    Flag,
    Int64,
    Double,
    Node,
}

impl MpvFormat {
    fn raw(self) -> c_int {
        match self {
            MpvFormat::None => FORMAT_NONE,
            MpvFormat::String => FORMAT_STRING,
            MpvFormat::Flag => FORMAT_FLAG,
            MpvFormat::Int64 => FORMAT_INT64,
            MpvFormat::Double => FORMAT_DOUBLE,
            MpvFormat::Node => FORMAT_NODE,
        }
    }
}

/// An owned copy of an `mpv_node` tree.
#[derive(Debug, Clone, PartialEq)]
pub enum MpvNode {
    None,
    String(String),
    Flag(bool),
    Int(i64),
    Double(f64),
    Array(Vec<MpvNode>),
    Map(Vec<(String, MpvNode)>),
    Bytes(Vec<u8>),
}

impl MpvNode {
    /// Value for `key` when this is a map.
    pub fn get(&self, key: &str) -> Option<&MpvNode> {
        match self {
            MpvNode::Map(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            MpvNode::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            MpvNode::Flag(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            MpvNode::Int(i) => Some(*i),
            MpvNode::Double(d) => Some(*d as i64),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            MpvNode::Double(d) => Some(*d),
            MpvNode::Int(i) => Some(*i as f64),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[MpvNode]> {
        match self {
            MpvNode::Array(a) => Some(a),
            _ => None,
        }
    }
}

/// Why a file stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndFileReason {
    Eof,
    Stop,
    Quit,
    Error,
    Redirect,
    Unknown(i32),
}

/// An owned libmpv event.
#[derive(Debug, Clone, PartialEq)]
pub enum MpvEvent {
    None,
    Shutdown,
    StartFile,
    FileLoaded,
    EndFile { reason: EndFileReason, error: Option<String> },
    PlaybackRestart,
    Seek,
    PropertyChange { name: String, value: MpvNode, reply_id: u64 },
    LogMessage { prefix: String, level: String, text: String },
    CommandReply { reply_id: u64, error: Option<String> },
    /// A registered hook fired; the player is blocked until [`Mpv::hook_continue`] is called with `id`.
    Hook { name: String, id: u64 },
    Other(i32),
}

type WakeCallback = Box<dyn Fn() + Send + Sync>;

unsafe extern "C" fn wakeup_trampoline(data: *mut c_void) {
    // SAFETY: `data` is the address of the `WakeCallback` kept alive in `Mpv::wakeup`; it is
    // unregistered before the box is dropped.
    let cb = unsafe { &*(data as *const WakeCallback) };
    // A panic must not unwind into C.
    let _ = catch_unwind(AssertUnwindSafe(cb));
}

/// A libmpv instance.
pub struct Mpv {
    lib: Arc<MpvLib>,
    handle: Handle,
    wakeup: Mutex<Option<Box<WakeCallback>>>,
}

// SAFETY: libmpv's client API may be used from any thread (except `mpv_wait_event`, which the
// callers serialise), and the handle is only destroyed in `Drop`.
unsafe impl Send for Mpv {}
// SAFETY: see above.
unsafe impl Sync for Mpv {}

impl std::fmt::Debug for Mpv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mpv").finish_non_exhaustive()
    }
}

impl Mpv {
    /// Creates and initialises an instance; `options` are set before initialisation.
    pub fn new(lib: Arc<MpvLib>, options: &[(String, String)]) -> Result<Mpv> {
        // SAFETY: plain constructor.
        let handle = unsafe { (lib.f.create)() };
        if handle.is_null() {
            return Err(CoreError::Mpv { code: -2, message: "mpv_create returned null".into() });
        }
        let mpv = Mpv { lib, handle, wakeup: Mutex::new(None) };
        for (k, v) in options {
            let (ck, cv) = (cstring(k)?, cstring(v)?);
            // SAFETY: valid handle and C strings.
            let code = unsafe { (mpv.lib.f.set_option_string)(mpv.handle, ck.as_ptr(), cv.as_ptr()) };
            if missing_optional_option(k, code) {
                continue;
            }
            mpv.lib.check(code).map_err(|e| match e {
                CoreError::Mpv { code, message } => {
                    CoreError::Mpv { code, message: format!("option {k}={v}: {message}") }
                }
                other => other,
            })?;
        }
        // SAFETY: valid, not yet initialised handle.
        let code = unsafe { (mpv.lib.f.initialize)(mpv.handle) };
        mpv.lib.check(code)?;
        Ok(mpv)
    }

    pub fn lib(&self) -> &Arc<MpvLib> {
        &self.lib
    }

    /// Runs a command synchronously, e.g. `["loadfile", path, "replace"]`.
    pub fn command(&self, args: &[&str]) -> Result<()> {
        let owned = args.iter().map(|a| cstring(a)).collect::<Result<Vec<_>>>()?;
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        // SAFETY: NULL-terminated array of valid C strings, alive during the call.
        let code = unsafe { (self.lib.f.command)(self.handle, ptrs.as_ptr()) };
        self.lib.check(code)
    }

    /// Queues a command; the result arrives as `MpvEvent::CommandReply { reply_id }`.
    pub fn command_async(&self, reply_id: u64, args: &[&str]) -> Result<()> {
        let owned = args.iter().map(|a| cstring(a)).collect::<Result<Vec<_>>>()?;
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        // SAFETY: libmpv copies the arguments before returning.
        let code = unsafe { (self.lib.f.command_async)(self.handle, reply_id, ptrs.as_ptr()) };
        self.lib.check(code)
    }

    pub fn set_property_string(&self, name: &str, value: &str) -> Result<()> {
        let (n, v) = (cstring(name)?, cstring(value)?);
        // SAFETY: valid handle and C strings.
        let code = unsafe { (self.lib.f.set_property_string)(self.handle, n.as_ptr(), v.as_ptr()) };
        self.lib.check(code)
    }

    pub fn set_property_bool(&self, name: &str, value: bool) -> Result<()> {
        let n = cstring(name)?;
        let mut v: c_int = c_int::from(value);
        // SAFETY: FORMAT_FLAG expects a pointer to an int.
        let code = unsafe {
            (self.lib.f.set_property)(self.handle, n.as_ptr(), FORMAT_FLAG, (&raw mut v).cast())
        };
        self.lib.check(code)
    }

    pub fn set_property_i64(&self, name: &str, value: i64) -> Result<()> {
        let n = cstring(name)?;
        let mut v = value;
        // SAFETY: FORMAT_INT64 expects a pointer to an int64_t.
        let code = unsafe {
            (self.lib.f.set_property)(self.handle, n.as_ptr(), FORMAT_INT64, (&raw mut v).cast())
        };
        self.lib.check(code)
    }

    pub fn set_property_f64(&self, name: &str, value: f64) -> Result<()> {
        let n = cstring(name)?;
        let mut v = value;
        // SAFETY: FORMAT_DOUBLE expects a pointer to a double.
        let code = unsafe {
            (self.lib.f.set_property)(self.handle, n.as_ptr(), FORMAT_DOUBLE, (&raw mut v).cast())
        };
        self.lib.check(code)
    }

    pub fn get_property_string(&self, name: &str) -> Result<String> {
        let n = cstring(name)?;
        // SAFETY: valid handle and C string.
        let p = unsafe { (self.lib.f.get_property_string)(self.handle, n.as_ptr()) };
        if p.is_null() {
            return Err(CoreError::Mpv { code: -10, message: format!("property {name} unavailable") });
        }
        let s = cstr_to_string(p);
        // SAFETY: `p` was returned by mpv_get_property_string and is freed exactly once.
        unsafe { (self.lib.f.free)(p.cast()) };
        Ok(s)
    }

    pub fn get_property_f64(&self, name: &str) -> Result<f64> {
        let n = cstring(name)?;
        let mut v = 0f64;
        // SAFETY: FORMAT_DOUBLE writes a double through the pointer.
        let code = unsafe {
            (self.lib.f.get_property)(self.handle, n.as_ptr(), FORMAT_DOUBLE, (&raw mut v).cast())
        };
        self.lib.check(code)?;
        Ok(v)
    }

    pub fn get_property_i64(&self, name: &str) -> Result<i64> {
        let n = cstring(name)?;
        let mut v = 0i64;
        // SAFETY: FORMAT_INT64 writes an int64_t through the pointer.
        let code = unsafe {
            (self.lib.f.get_property)(self.handle, n.as_ptr(), FORMAT_INT64, (&raw mut v).cast())
        };
        self.lib.check(code)?;
        Ok(v)
    }

    pub fn get_property_bool(&self, name: &str) -> Result<bool> {
        let n = cstring(name)?;
        let mut v: c_int = 0;
        // SAFETY: FORMAT_FLAG writes an int through the pointer.
        let code = unsafe {
            (self.lib.f.get_property)(self.handle, n.as_ptr(), FORMAT_FLAG, (&raw mut v).cast())
        };
        self.lib.check(code)?;
        Ok(v != 0)
    }

    /// Reads a property as a node tree (`track-list`, `chapter-list`, ...).
    pub fn get_property_node(&self, name: &str) -> Result<MpvNode> {
        let n = cstring(name)?;
        let mut raw = RawNode { u: RawNodeData { int64: 0 }, format: FORMAT_NONE };
        // SAFETY: FORMAT_NODE fills `raw`; its contents are released with free_node_contents.
        let code = unsafe {
            (self.lib.f.get_property)(self.handle, n.as_ptr(), FORMAT_NODE, (&raw mut raw).cast())
        };
        self.lib.check(code)?;
        // SAFETY: `raw` was just filled by libmpv and is still unfreed.
        let node = unsafe { convert_node(&raw) };
        // SAFETY: frees what libmpv allocated for `raw`, once.
        unsafe { (self.lib.f.free_node_contents)(&raw mut raw) };
        Ok(node)
    }

    /// Starts observing a property; changes arrive as `MpvEvent::PropertyChange`.
    pub fn observe(&self, name: &str, format: MpvFormat, reply_id: u64) -> Result<()> {
        let n = cstring(name)?;
        // SAFETY: valid handle and C string.
        let code = unsafe { (self.lib.f.observe_property)(self.handle, reply_id, n.as_ptr(), format.raw()) };
        self.lib.check(code)
    }

    /// Registers a hook (`on_preloaded`, ...). Its invocations arrive as `MpvEvent::Hook` and
    /// each one must be answered with [`Mpv::hook_continue`].
    pub fn hook_add(&self, name: &str, reply_id: u64) -> Result<()> {
        let n = cstring(name)?;
        // SAFETY: valid handle and C string.
        let code = unsafe { (self.lib.f.hook_add)(self.handle, reply_id, n.as_ptr(), 0) };
        self.lib.check(code)
    }

    /// Lets mpv continue after a `MpvEvent::Hook`.
    pub fn hook_continue(&self, id: u64) -> Result<()> {
        // SAFETY: valid handle; `id` comes from a hook event of this handle.
        let code = unsafe { (self.lib.f.hook_continue)(self.handle, id) };
        self.lib.check(code)
    }

    /// Enables log message events at `min_level` (`"warn"`, `"error"`, ...).
    pub fn request_log_messages(&self, min_level: &str) -> Result<()> {
        let l = cstring(min_level)?;
        // SAFETY: valid handle and C string.
        let code = unsafe { (self.lib.f.request_log_messages)(self.handle, l.as_ptr()) };
        self.lib.check(code)
    }

    /// Waits up to `timeout` for the next event. Call from one thread at a time.
    pub fn wait_event(&self, timeout: Duration) -> MpvEvent {
        // SAFETY: returns a pointer valid until the next wait_event call, copied below.
        let ev = unsafe { (self.lib.f.wait_event)(self.handle, timeout.as_secs_f64()) };
        if ev.is_null() {
            return MpvEvent::None;
        }
        // SAFETY: non-null event owned by libmpv until the next wait_event call.
        unsafe { self.convert_event(&*ev) }
    }

    /// Installs (or replaces) the callback libmpv invokes from an arbitrary thread when events
    /// are waiting. It must be quick and must not call back into libmpv.
    pub fn set_wakeup_callback(&self, cb: Box<dyn Fn() + Send + Sync>) {
        let boxed: Box<WakeCallback> = Box::new(cb);
        let ptr = (&*boxed as *const WakeCallback).cast_mut().cast::<c_void>();
        let mut slot = self.wakeup.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: the box stays alive in `slot` until the callback is unregistered or replaced.
        unsafe { (self.lib.f.set_wakeup_callback)(self.handle, Some(wakeup_trampoline), ptr) };
        *slot = Some(boxed);
    }

    unsafe fn convert_event(&self, ev: &RawEvent) -> MpvEvent {
        let err = |code: c_int| (code < 0).then(|| self.lib.error_string(code));
        match ev.event_id {
            EV_NONE => MpvEvent::None,
            EV_SHUTDOWN => MpvEvent::Shutdown,
            EV_START_FILE => MpvEvent::StartFile,
            EV_FILE_LOADED => MpvEvent::FileLoaded,
            EV_PLAYBACK_RESTART => MpvEvent::PlaybackRestart,
            EV_SEEK => MpvEvent::Seek,
            EV_HOOK => {
                if ev.data.is_null() {
                    return MpvEvent::Other(ev.event_id);
                }
                // SAFETY: HOOK events carry an mpv_event_hook.
                let d = unsafe { &*(ev.data as *const RawEventHook) };
                MpvEvent::Hook { name: cstr_to_string(d.name), id: d.id }
            }
            EV_COMMAND_REPLY => MpvEvent::CommandReply { reply_id: ev.reply_userdata, error: err(ev.error) },
            EV_END_FILE => {
                if ev.data.is_null() {
                    return MpvEvent::EndFile { reason: EndFileReason::Unknown(-1), error: err(ev.error) };
                }
                // SAFETY: END_FILE events carry an mpv_event_end_file.
                let d = unsafe { &*(ev.data as *const RawEventEndFile) };
                let reason = match d.reason {
                    0 => EndFileReason::Eof,
                    2 => EndFileReason::Stop,
                    3 => EndFileReason::Quit,
                    4 => EndFileReason::Error,
                    5 => EndFileReason::Redirect,
                    other => EndFileReason::Unknown(other),
                };
                MpvEvent::EndFile { reason, error: err(d.error) }
            }
            EV_LOG_MESSAGE => {
                if ev.data.is_null() {
                    return MpvEvent::Other(ev.event_id);
                }
                // SAFETY: LOG_MESSAGE events carry an mpv_event_log_message.
                let d = unsafe { &*(ev.data as *const RawEventLog) };
                MpvEvent::LogMessage {
                    prefix: cstr_to_string(d.prefix),
                    level: cstr_to_string(d.level),
                    text: cstr_to_string(d.text),
                }
            }
            EV_PROPERTY_CHANGE => {
                if ev.data.is_null() {
                    return MpvEvent::Other(ev.event_id);
                }
                // SAFETY: PROPERTY_CHANGE events carry an mpv_event_property; `data` matches `format`.
                let d = unsafe { &*(ev.data as *const RawEventProperty) };
                let value = if d.data.is_null() {
                    MpvNode::None
                } else {
                    // SAFETY: see above; each branch reads the type libmpv documents for the format.
                    unsafe {
                        match d.format {
                            FORMAT_STRING => MpvNode::String(cstr_to_string(*(d.data as *const *const c_char))),
                            FORMAT_FLAG => MpvNode::Flag(*(d.data as *const c_int) != 0),
                            FORMAT_INT64 => MpvNode::Int(*(d.data as *const i64)),
                            FORMAT_DOUBLE => MpvNode::Double(*(d.data as *const f64)),
                            FORMAT_NODE => convert_node(&*(d.data as *const RawNode)),
                            _ => MpvNode::None,
                        }
                    }
                };
                MpvEvent::PropertyChange { name: cstr_to_string(d.name), value, reply_id: ev.reply_userdata }
            }
            other => MpvEvent::Other(other),
        }
    }
}

/// Deep-copies a node tree.
///
/// # Safety
/// `node` must be a valid, initialised `mpv_node` whose children stay alive during the call.
unsafe fn convert_node(node: &RawNode) -> MpvNode {
    // SAFETY: the union member read always matches `node.format`, as documented in client.h.
    unsafe {
        match node.format {
            FORMAT_STRING => MpvNode::String(cstr_to_string(node.u.string)),
            FORMAT_FLAG => MpvNode::Flag(node.u.flag != 0),
            FORMAT_INT64 => MpvNode::Int(node.u.int64),
            FORMAT_DOUBLE => MpvNode::Double(node.u.double_),
            FORMAT_NODE_ARRAY | FORMAT_NODE_MAP => {
                let list = node.u.list;
                if list.is_null() {
                    return if node.format == FORMAT_NODE_MAP { MpvNode::Map(vec![]) } else { MpvNode::Array(vec![]) };
                }
                let num = usize::try_from((*list).num).unwrap_or(0);
                let values: &[RawNode] = if num == 0 || (*list).values.is_null() {
                    &[]
                } else {
                    std::slice::from_raw_parts((*list).values, num)
                };
                if node.format == FORMAT_NODE_ARRAY {
                    MpvNode::Array(values.iter().map(|v| convert_node(v)).collect())
                } else {
                    let keys = (*list).keys;
                    let items = values
                        .iter()
                        .enumerate()
                        .map(|(i, v)| {
                            let key = if keys.is_null() { String::new() } else { cstr_to_string(*keys.add(i)) };
                            (key, convert_node(v))
                        })
                        .collect();
                    MpvNode::Map(items)
                }
            }
            FORMAT_BYTE_ARRAY => {
                let ba = node.u.ba;
                if ba.is_null() || (*ba).data.is_null() {
                    MpvNode::Bytes(vec![])
                } else {
                    MpvNode::Bytes(std::slice::from_raw_parts((*ba).data.cast::<u8>(), (*ba).size).to_vec())
                }
            }
            _ => MpvNode::None,
        }
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        // SAFETY: unregister the wakeup callback first so libmpv can no longer touch the box,
        // then destroy the handle exactly once. `terminate_destroy` may block until playback
        // threads exit.
        unsafe {
            (self.lib.f.set_wakeup_callback)(self.handle, None, std::ptr::null_mut());
            (self.lib.f.terminate_destroy)(self.handle);
        }
    }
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

struct RenderShared {
    callbacks: GlRenderCallbacks,
    /// `true` while callbacks may still be delivered. Cleared (under the lock) before the context
    /// is freed, so no host callback runs once [`GlRenderContext::free`] has returned.
    active: Mutex<bool>,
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
unsafe extern "C" fn no_fence_sync(_condition: u32, _flags: u32) -> *mut c_void {
    std::ptr::null_mut()
}

unsafe extern "C" fn gl_proc_trampoline(ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    if ctx.is_null() || name.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: `ctx` is the `RenderShared` kept alive by `GlRenderContext` for as long as libmpv
    // can call this function; `name` is a NUL-terminated string owned by libmpv.
    let (shared, name) = unsafe { (&*(ctx as *const RenderShared), CStr::from_ptr(name)) };
    let Ok(name) = name.to_str() else { return std::ptr::null_mut() };
    if name == "glFenceSync" {
        return no_fence_sync as *mut c_void;
    }
    // A panic must not unwind into C.
    catch_unwind(AssertUnwindSafe(|| (shared.callbacks.get_proc_address)(name))).unwrap_or(0) as *mut c_void
}

unsafe extern "C" fn render_update_trampoline(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: `ctx` is the `RenderShared` kept alive by `GlRenderContext`; the update callback is
    // unregistered (which waits for a running callback) before it is dropped.
    let shared = unsafe { &*(ctx as *const RenderShared) };
    let active = shared.active.lock().unwrap_or_else(|e| e.into_inner());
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
            return Err(CoreError::Unsupported("this libmpv build has no render API".into()));
        };
        let shared = Box::new(RenderShared { callbacks, active: Mutex::new(true) });
        let shared_ptr = (&*shared as *const RenderShared).cast_mut().cast::<c_void>();
        let mut init = RawGlInitParams { get_proc_address: gl_proc_trampoline, get_proc_address_ctx: shared_ptr };
        let mut api = *b"opengl\0";
        let mut params = [
            RawRenderParam { kind: RENDER_PARAM_API_TYPE, data: api.as_mut_ptr().cast() },
            RawRenderParam { kind: RENDER_PARAM_OPENGL_INIT_PARAMS, data: (&raw mut init).cast() },
            RawRenderParam { kind: RENDER_PARAM_INVALID, data: std::ptr::null_mut() },
        ];
        let mut ctx: *mut c_void = std::ptr::null_mut();
        // SAFETY: `params` is a valid INVALID-terminated array whose data pointers outlive the
        // call; `mpv.handle` is a live handle; `shared_ptr` stays valid for the context's life.
        let code = unsafe { (r.create)(&raw mut ctx, mpv.handle, params.as_mut_ptr()) };
        lib.check(code)?;
        if ctx.is_null() {
            return Err(CoreError::Unsupported("mpv returned no render context".into()));
        }
        // SAFETY: `ctx` is the context just created; `shared_ptr` outlives the registration
        // (it is unregistered in `free`, before `shared` is dropped).
        unsafe { (r.set_update_callback)(ctx, Some(render_update_trampoline), shared_ptr) };
        Ok(GlRenderContext { lib, ctx, shared })
    }

    fn fns(&self) -> &RenderFns {
        // Present: a context can only be created when the symbols were resolved.
        self.lib.f.render.as_ref().expect("render symbols resolved at creation")
    }

    /// `true` when libmpv has a new frame that should be drawn with [`render`](Self::render).
    pub fn update(&self) -> bool {
        // SAFETY: `self.ctx` is a live render context.
        let flags = unsafe { (self.fns().update)(self.ctx) };
        flags & RENDER_UPDATE_FRAME != 0
    }

    /// Draws the current frame into framebuffer `fbo` of the given pixel size.
    pub fn render(&self, fbo: i32, width: i32, height: i32, flip_y: bool) -> Result<()> {
        let mut target = RawGlFbo { fbo, w: width, h: height, internal_format: 0 };
        let mut flip: c_int = c_int::from(flip_y);
        let mut params = [
            RawRenderParam { kind: RENDER_PARAM_OPENGL_FBO, data: (&raw mut target).cast() },
            RawRenderParam { kind: RENDER_PARAM_FLIP_Y, data: (&raw mut flip).cast() },
            RawRenderParam { kind: RENDER_PARAM_INVALID, data: std::ptr::null_mut() },
        ];
        // SAFETY: `self.ctx` is live; `params` is INVALID-terminated and its pointees outlive the
        // call.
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
        *self.shared.active.lock().unwrap_or_else(|e| e.into_inner()) = false;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_listed_options_may_be_missing() {
        assert!(missing_optional_option("osc", ERROR_OPTION_NOT_FOUND));
        assert!(!missing_optional_option("osc", -7));
        assert!(!missing_optional_option("hwdec", ERROR_OPTION_NOT_FOUND));
    }

    #[test]
    fn render_api_hides_fence_sync_and_passes_other_names_through() {
        let shared = RenderShared {
            callbacks: GlRenderCallbacks {
                get_proc_address: Box::new(|name| if name == "glClear" { 0x1234 } else { 0x5678 }),
                on_update: Box::new(|| {}),
            },
            active: Mutex::new(true),
        };
        let ctx = (&shared as *const RenderShared).cast_mut().cast::<c_void>();
        // SAFETY: `ctx` points to `shared`, alive for the whole test; names are NUL-terminated.
        let lookup = |name: &CStr| unsafe { gl_proc_trampoline(ctx, name.as_ptr()) } as usize;
        assert_eq!(lookup(c"glClear"), 0x1234);
        assert_eq!(lookup(c"glFenceSync"), no_fence_sync as *const () as usize);
        // SAFETY: the stub takes plain values and touches nothing.
        assert!(unsafe { no_fence_sync(0x9117, 0) }.is_null());
    }
}
