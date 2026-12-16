#![windows_subsystem = "windows"]
// Lanterna Win32 + DirectComposition prototype (throwaway).
// Layout: timing helpers -> libmpv FFI -> mpv thread -> overlay (D2D/DComp) -> window proc -> main.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::OnceLock;
use std::time::Instant;

use windows::core::{w, Interface};
use windows_numerics::Vector2;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Console::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

// ---------------------------------------------------------------- timing

static T0: AtomicU64 = AtomicU64::new(0);

unsafe fn init_t0() {
    let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    let _ = GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u);
    T0.store(((c.dwHighDateTime as u64) << 32) | c.dwLowDateTime as u64, Ordering::Relaxed);
}

fn now_ms() -> i64 {
    unsafe {
        let f = GetSystemTimePreciseAsFileTime();
        let n = ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
        (n as i64 - T0.load(Ordering::Relaxed) as i64) / 10_000
    }
}

// ---------------------------------------------------------------- libmpv FFI (runtime loaded)

#[repr(C)]
struct MpvEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}
#[repr(C)]
struct MpvEventProperty {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}
#[repr(C)]
struct MpvEventEndFile {
    reason: c_int,
    error: c_int,
}

const EV_NONE: c_int = 0;
const EV_SHUTDOWN: c_int = 1;
const EV_START_FILE: c_int = 6;
const EV_END_FILE: c_int = 7;
const EV_FILE_LOADED: c_int = 8;
const EV_PLAYBACK_RESTART: c_int = 21;
const EV_PROPERTY_CHANGE: c_int = 22;
const FMT_FLAG: c_int = 3;
const FMT_DOUBLE: c_int = 5;

type FnCreate = unsafe extern "C" fn() -> *mut c_void;
type FnInit = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnSetOpt = unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int;
type FnCmd = unsafe extern "C" fn(*mut c_void, *mut *const c_char) -> c_int;
type FnCmdAsync = unsafe extern "C" fn(*mut c_void, u64, *mut *const c_char) -> c_int;
type FnSetProp = unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut c_void) -> c_int;
type FnObserve = unsafe extern "C" fn(*mut c_void, u64, *const c_char, c_int) -> c_int;
type FnWait = unsafe extern "C" fn(*mut c_void, f64) -> *mut MpvEvent;
type FnWakeup = unsafe extern "C" fn(*mut c_void, Option<unsafe extern "C" fn(*mut c_void)>, *mut c_void);
type FnDestroy = unsafe extern "C" fn(*mut c_void);
type FnErr = unsafe extern "C" fn(c_int) -> *const c_char;

struct Api {
    _lib: libloading::Library,
    create: FnCreate,
    initialize: FnInit,
    set_option_string: FnSetOpt,
    command: FnCmd,
    command_async: FnCmdAsync,
    set_property: FnSetProp,
    observe_property: FnObserve,
    wait_event: FnWait,
    set_wakeup_callback: FnWakeup,
    terminate_destroy: FnDestroy,
    error_string: FnErr,
}
static API: OnceLock<Api> = OnceLock::new();
fn api() -> &'static Api {
    API.get().expect("libmpv not loaded")
}

unsafe fn load_api() -> Result<Api, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dll = exe.parent().unwrap().join("libmpv-2.dll");
    let lib = libloading::Library::new(&dll).map_err(|e| format!("load {}: {e}", dll.display()))?;
    macro_rules! sym {
        ($n:literal) => {
            *lib.get($n).map_err(|e| format!("{}: {e}", String::from_utf8_lossy($n)))?
        };
    }
    Ok(Api {
        create: sym!(b"mpv_create\0"),
        initialize: sym!(b"mpv_initialize\0"),
        set_option_string: sym!(b"mpv_set_option_string\0"),
        command: sym!(b"mpv_command\0"),
        command_async: sym!(b"mpv_command_async\0"),
        set_property: sym!(b"mpv_set_property\0"),
        observe_property: sym!(b"mpv_observe_property\0"),
        wait_event: sym!(b"mpv_wait_event\0"),
        set_wakeup_callback: sym!(b"mpv_set_wakeup_callback\0"),
        terminate_destroy: sym!(b"mpv_terminate_destroy\0"),
        error_string: sym!(b"mpv_error_string\0"),
        _lib: lib,
    })
}

static MPV: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static WAKE_PENDING: AtomicBool = AtomicBool::new(false);

const WM_MPV_WAKE: u32 = WM_APP + 1;
const WM_MPV_READY: u32 = WM_APP + 2;

unsafe extern "C" fn wakeup_cb(d: *mut c_void) {
    if !WAKE_PENDING.swap(true, Ordering::AcqRel) {
        let _ = PostMessageW(Some(HWND(d)), WM_MPV_WAKE, WPARAM(0), LPARAM(0));
    }
}

fn mpv_cmd(args: &[&str]) {
    let ctx = MPV.load(Ordering::Acquire);
    if ctx.is_null() {
        return;
    }
    let cs: Vec<CString> = args.iter().map(|s| CString::new(*s).unwrap()).collect();
    let mut ptrs: Vec<*const c_char> = cs.iter().map(|c| c.as_ptr()).collect();
    ptrs.push(std::ptr::null());
    unsafe {
        (api().command_async)(ctx, 0, ptrs.as_mut_ptr());
    }
}

fn mpv_set_f64(name: &str, v: f64) {
    let ctx = MPV.load(Ordering::Acquire);
    if ctx.is_null() {
        return;
    }
    let n = CString::new(name).unwrap();
    let mut v = v;
    unsafe {
        (api().set_property)(ctx, n.as_ptr(), FMT_DOUBLE, &mut v as *mut f64 as *mut c_void);
    }
}

fn log_line(s: &str) {
    if let Ok(exe) = std::env::current_exe() {
        let p = exe.parent().unwrap().join("debug.log");
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
            let _ = writeln!(f, "[{:>5}ms] {}", now_ms(), s);
        }
    }
}

/// Runs on its own thread: loads the (large) DLL and creates the mpv context while the UI thread
/// builds the window, then waits for the container HWND, configures, initializes and loads the file.
fn mpv_thread(rx: Receiver<(isize, isize)>, file: Option<String>, extra: Vec<(String, String)>) {
    unsafe {
        match load_api() {
            Ok(a) => {
                let _ = API.set(a);
            }
            Err(e) => {
                log_line(&format!("load_api failed: {e}"));
                return;
            }
        }
        let a = api();
        let ctx = (a.create)();
        if ctx.is_null() {
            log_line("mpv_create failed");
            return;
        }
        let Ok((wid, main_hwnd)) = rx.recv() else { return };
        let opt = |k: &str, v: &str| {
            let (kc, vc) = (CString::new(k).unwrap(), CString::new(v).unwrap());
            let r = (a.set_option_string)(ctx, kc.as_ptr(), vc.as_ptr());
            if r < 0 {
                log_line(&format!("option {k}={v} -> {}", CStr::from_ptr((a.error_string)(r)).to_string_lossy()));
            }
        };
        opt("wid", &wid.to_string());
        opt("vo", "gpu-next");
        opt("gpu-api", "d3d11");
        opt("hwdec", "auto-safe");
        opt("osc", "no");
        opt("osd-level", "0");
        opt("input-default-bindings", "no");
        opt("input-vo-keyboard", "no");
        opt("keep-open", "yes");
        opt("idle", "yes");
        // Persistent shader cache: mpv does not create the directory itself, and without it every start
        // recompiles the gpu-next shaders (about 200 ms between FILE_LOADED and the first frame).
        if let Some(base) = std::env::var_os("LOCALAPPDATA") {
            let dir = std::path::Path::new(&base).join("Lanterna").join("shader-cache");
            if std::fs::create_dir_all(&dir).is_ok() {
                opt("gpu-shader-cache-dir", &dir.to_string_lossy());
            }
        }
        for (k, v) in &extra {
            opt(k, v); // --mpv-opt overrides, applied after the defaults
        }
        (a.set_wakeup_callback)(ctx, Some(wakeup_cb), main_hwnd as *mut c_void);
        let r = (a.initialize)(ctx);
        if r < 0 {
            log_line(&format!("mpv_initialize failed {r}"));
            return;
        }
        for (id, name, fmt) in [
            (1u64, "time-pos\0", FMT_DOUBLE),
            (2, "duration\0", FMT_DOUBLE),
            (3, "pause\0", FMT_FLAG),
            (4, "volume\0", FMT_DOUBLE),
        ] {
            (a.observe_property)(ctx, id, name.as_ptr() as *const c_char, fmt);
        }
        if let Some(f) = file {
            let (c0, c1) = (CString::new("loadfile").unwrap(), CString::new(f).unwrap());
            let mut args = [c0.as_ptr(), c1.as_ptr(), std::ptr::null()];
            let r = (a.command)(ctx, args.as_mut_ptr());
            if r < 0 {
                log_line(&format!("loadfile failed {r}"));
            }
        }
        MPV.store(ctx, Ordering::Release);
        let _ = PostMessageW(Some(HWND(main_hwnd as *mut c_void)), WM_MPV_READY, WPARAM(0), LPARAM(0));
    }
}

// ---------------------------------------------------------------- overlay (Direct2D on a DirectComposition surface)

const BAR_H: f32 = 80.0; // surface height in DIPs (pill + margins)

struct Overlay {
    _d3d: ID3D11Device,
    dc: ID2D1DeviceContext,
    dcomp: IDCompositionDevice,
    _target: IDCompositionTarget,
    visual: IDCompositionVisual,
    effect: IDCompositionEffectGroup,
    surface: Option<IDCompositionSurface>,
    dwrite: IDWriteFactory,
    fmt: Option<IDWriteTextFormat>,
    fmt_scale: f32,
    w: i32,
    h: i32,
}

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    None,
    Seek,
    Volume,
}

struct Layout {
    top: f32, // surface top in window coordinates
    pill: D2D_RECT_F,
    mid: f32,
    play_cx: f32,
    play_r: f32,
    cur: D2D_RECT_F,
    seek_x0: f32,
    seek_x1: f32,
    total: D2D_RECT_F,
    vol_icon_x: f32,
    vol_x0: f32,
    vol_x1: f32,
}

fn layout(w: f32, h: f32, s: f32) -> Layout {
    let bh = BAR_H * s;
    let top = h - bh;
    let mid = bh - 40.0 * s;
    let pill = D2D_RECT_F { left: 16.0 * s, top: bh - 68.0 * s, right: (w - 16.0 * s).max(40.0 * s), bottom: bh - 12.0 * s };
    let seek_x0 = 130.0 * s;
    let seek_x1 = (w - 290.0 * s).max(seek_x0 + 40.0 * s);
    let rect = |l: f32, wd: f32| D2D_RECT_F { left: l, top: pill.top, right: l + wd, bottom: pill.bottom };
    Layout {
        top,
        pill,
        mid,
        play_cx: 46.0 * s,
        play_r: 18.0 * s,
        cur: rect(76.0 * s, 52.0 * s),
        seek_x0,
        seek_x1,
        total: rect(seek_x1 + 12.0 * s, 56.0 * s),
        vol_icon_x: seek_x1 + 84.0 * s,
        vol_x0: seek_x1 + 118.0 * s,
        vol_x1: seek_x1 + 118.0 * s + 100.0 * s,
    }
}

fn fmt_time(t: f64) -> String {
    let t = if t.is_finite() && t > 0.0 { t as i64 } else { 0 };
    if t >= 3600 {
        format!("{}:{:02}:{:02}", t / 3600, (t / 60) % 60, t % 60)
    } else {
        format!("{:02}:{:02}", t / 60, t % 60)
    }
}

fn rgba(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

impl Overlay {
    unsafe fn new(hwnd: HWND) -> windows::core::Result<Overlay> {
        let mut dev: Option<ID3D11Device> = None;
        D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, None)?;
        let d3d = dev.unwrap();
        let dxgi: IDXGIDevice = d3d.cast()?;
        let d2d_dev = D2D1CreateDevice(&dxgi, None)?;
        let dc = d2d_dev.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
        let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
        let target = dcomp.CreateTargetForHwnd(hwnd, true)?;
        let visual = dcomp.CreateVisual()?;
        let effect = dcomp.CreateEffectGroup()?;
        effect.SetOpacity2(0.0)?;
        visual.SetEffect(&effect)?;
        target.SetRoot(&visual)?;
        let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        Ok(Overlay { _d3d: d3d, dc, dcomp, _target: target, visual, effect, surface: None, dwrite, fmt: None, fmt_scale: 0.0, w: 0, h: 0 })
    }

    unsafe fn resize(&mut self, w: i32, h: i32, s: f32) -> windows::core::Result<()> {
        if w <= 0 || h <= 0 {
            return Ok(());
        }
        let bh = (BAR_H * s).ceil() as i32;
        // The surface is allocated once, as wide as the virtual screen, and only clipped to the client width on
        // resize: re-creating a DComp surface while resizing/entering fullscreen produced a corrupt overlay.
        if self.surface.is_none() || self.h != bh {
            let sw = w.max(GetSystemMetrics(SM_CXVIRTUALSCREEN));
            let surf = self.dcomp.CreateSurface(sw as u32, bh as u32, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED)?;
            self.visual.SetContent(&surf)?;
            self.surface = Some(surf);
            self.w = sw;
            self.h = bh;
        }
        self.visual.SetClip2(&D2D_RECT_F { left: 0.0, top: 0.0, right: w as f32, bottom: bh as f32 })?;
        self.visual.SetOffsetX2(0.0)?;
        self.visual.SetOffsetY2((h - bh) as f32)?;
        if self.fmt.is_none() || self.fmt_scale != s {
            let f = self.dwrite.CreateTextFormat(w!("Segoe UI"), None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, 14.0 * s, w!("en-us"))?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            self.fmt = Some(f);
            self.fmt_scale = s;
        }
        Ok(())
    }

    /// DComp opacity animation objects (CreateAnimation/AddCubic/SetOpacity) were tried first but never took
    /// effect in this setup; the fade is therefore stepped from the 16 ms UI timer with SetOpacity2 + Commit,
    /// which is compositor-side and does not touch the video.
    unsafe fn set_opacity(&self, v: f32) -> windows::core::Result<()> {
        self.effect.SetOpacity2(v)?;
        self.visual.SetEffect(&self.effect)?;
        self.dcomp.Commit()
    }

    unsafe fn draw(&self, st: &DrawState, lay: &Layout) -> windows::core::Result<()> {
        let Some(surface) = &self.surface else { return Ok(()) };
        let Some(fmt) = &self.fmt else { return Ok(()) };
        let s = st.scale;
        let mut off = POINT::default();
        let dxs: IDXGISurface = surface.BeginDraw(None, &mut off)?;
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            colorContext: std::mem::ManuallyDrop::new(None),
        };
        let bmp = self.dc.CreateBitmapFromDxgiSurface(&dxs, Some(&props))?;
        self.dc.SetTarget(&bmp);
        self.dc.BeginDraw();
        self.dc.SetTransform(&windows_numerics::Matrix3x2::translation(off.x as f32, off.y as f32));
        self.dc.Clear(Some(&rgba(0.0, 0.0, 0.0, 0.0)));

        let dc = &self.dc;
        let brush = |c: D2D1_COLOR_F| dc.CreateSolidColorBrush(&c, None);
        let white = brush(rgba(1.0, 1.0, 1.0, 0.95))?;
        let dim = brush(rgba(1.0, 1.0, 1.0, 0.28))?;
        let bg = brush(rgba(0.06, 0.06, 0.08, 0.68))?;
        let edge = brush(rgba(1.0, 1.0, 1.0, 0.10))?;
        let rr = D2D1_ROUNDED_RECT { rect: lay.pill, radiusX: 16.0 * s, radiusY: 16.0 * s };
        dc.FillRoundedRectangle(&rr, &bg);
        dc.DrawRoundedRectangle(&rr, &edge, 1.0, None);

        // play / pause
        let (cx, cy, r) = (lay.play_cx, lay.mid, lay.play_r);
        let circ = brush(rgba(1.0, 1.0, 1.0, 0.14))?;
        dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { x: cx, y: cy }, radiusX: r, radiusY: r }, &circ);
        let factory: ID2D1Factory = dc.GetFactory()?;
        if st.paused {
            let g = factory.CreatePathGeometry()?;
            let sink = g.Open()?;
            sink.BeginFigure(Vector2 { x: cx - 5.0 * s, y: cy - 8.0 * s }, D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(Vector2 { x: cx + 8.0 * s, y: cy });
            sink.AddLine(Vector2 { x: cx - 5.0 * s, y: cy + 8.0 * s });
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            dc.FillGeometry(&g, &white, None);
        } else {
            for dx in [-6.0f32, 2.0] {
                let rc = D2D_RECT_F { left: cx + dx * s, top: cy - 8.0 * s, right: cx + (dx + 4.0) * s, bottom: cy + 8.0 * s };
                dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rc, radiusX: 1.5 * s, radiusY: 1.5 * s }, &white);
            }
        }

        // times
        let t_cur: Vec<u16> = fmt_time(st.pos).encode_utf16().collect();
        let t_tot: Vec<u16> = fmt_time(st.dur).encode_utf16().collect();
        dc.DrawText(&t_cur, fmt, &lay.cur, &white, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
        dc.DrawText(&t_tot, fmt, &lay.total, &white, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);

        // seek bar
        let th = 3.0 * s;
        let track = D2D_RECT_F { left: lay.seek_x0, top: lay.mid - th, right: lay.seek_x1, bottom: lay.mid + th };
        dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: track, radiusX: th, radiusY: th }, &dim);
        let frac = if st.dur > 0.0 { (st.pos / st.dur).clamp(0.0, 1.0) as f32 } else { 0.0 };
        let px = lay.seek_x0 + (lay.seek_x1 - lay.seek_x0) * frac;
        let played = D2D_RECT_F { right: px.max(lay.seek_x0 + 0.5), ..track };
        dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: played, radiusX: th, radiusY: th }, &white);
        dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { x: px, y: lay.mid }, radiusX: 7.0 * s, radiusY: 7.0 * s }, &white);

        // volume: speaker glyph + track
        let ix = lay.vol_icon_x;
        let g = factory.CreatePathGeometry()?;
        let sink = g.Open()?;
        let p = |x: f32, y: f32| Vector2 { x: ix + x * s, y: lay.mid + y * s };
        sink.BeginFigure(p(0.0, -4.0), D2D1_FIGURE_BEGIN_FILLED);
        for (x, y) in [(5.0, -4.0), (12.0, -9.0), (12.0, 9.0), (5.0, 4.0), (0.0, 4.0)] {
            sink.AddLine(p(x, y));
        }
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        dc.FillGeometry(&g, &white, None);
        let vt = D2D_RECT_F { left: lay.vol_x0, top: lay.mid - 2.5 * s, right: lay.vol_x1, bottom: lay.mid + 2.5 * s };
        dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: vt, radiusX: 2.5 * s, radiusY: 2.5 * s }, &dim);
        let vf = (st.volume / 100.0).clamp(0.0, 1.0) as f32;
        let vp = lay.vol_x0 + (lay.vol_x1 - lay.vol_x0) * vf;
        dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: D2D_RECT_F { right: vp.max(lay.vol_x0 + 0.5), ..vt }, radiusX: 2.5 * s, radiusY: 2.5 * s }, &white);
        dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { x: vp, y: lay.mid }, radiusX: 5.0 * s, radiusY: 5.0 * s }, &white);

        dc.EndDraw(None, None)?;
        dc.SetTarget(None);
        surface.EndDraw()?;
        self.dcomp.Commit()?; // surface updates only become visible on Commit
        Ok(())
    }
}

struct DrawState {
    pos: f64,
    dur: f64,
    volume: f64,
    paused: bool,
    scale: f32,
}

// ---------------------------------------------------------------- app state

struct App {
    hwnd: HWND,
    container: HWND,
    scale: f32,
    pos: f64,
    dur: f64,
    volume: f64,
    paused: bool,
    fullscreen: bool,
    saved_style: isize,
    saved_place: WINDOWPLACEMENT,
    last_move: Instant,
    last_pos: (i32, i32),
    last_screen_pos: (i32, i32),
    cursor_hidden: bool,
    drag: Drag,
    overlay: Option<Overlay>,
    fade_from: f32,
    fade_to: f32,
    fade_start: Instant,
    fade_dur: f32,
    applied_opacity: f32,
    dirty: bool,
    measure: bool,
    window_ms: i64,
    loaded_ms: Option<i64>,
    first_frame_ms: Option<i64>,
}

static APP: AtomicPtr<App> = AtomicPtr::new(std::ptr::null_mut());
fn app() -> &'static mut App {
    unsafe { &mut *APP.load(Ordering::Acquire) }
}

impl App {
    fn opacity_now(&self) -> f32 {
        let t = (self.fade_start.elapsed().as_secs_f32() / self.fade_dur).clamp(0.0, 1.0);
        self.fade_from + (self.fade_to - self.fade_from) * t
    }
    fn apply_opacity(&mut self) {
        let v = self.opacity_now();
        if v != self.applied_opacity {
            self.applied_opacity = v;
            if let Some(ov) = &self.overlay {
                unsafe {
                    let _ = ov.set_opacity(v);
                }
            }
        }
    }
    fn bar_target_visible(&self) -> bool {
        self.fade_to > 0.5
    }
    fn fade_to(&mut self, to: f32, dur: f32) {
        let cur = self.opacity_now();
        self.fade_from = cur;
        self.fade_to = to;
        self.fade_start = Instant::now();
        self.fade_dur = dur;
        self.apply_opacity();
        self.dirty = true;
    }
    fn client(&self) -> (i32, i32) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
        }
        (r.right - r.left, r.bottom - r.top)
    }
    fn layout(&self) -> Layout {
        let (w, h) = self.client();
        layout(w as f32, h as f32, self.scale)
    }
    fn redraw(&mut self) {
        self.dirty = false;
        if self.opacity_now() <= 0.0 && self.fade_to <= 0.0 {
            self.dirty = true; // draw again as soon as we become visible
            return;
        }
        let lay = self.layout();
        let st = DrawState { pos: self.pos, dur: self.dur, volume: self.volume, paused: self.paused, scale: self.scale };
        if let Some(ov) = &self.overlay {
            unsafe {
                if let Err(e) = ov.draw(&st, &lay) {
                    log_line(&format!("draw error {e}"));
                }
            }
        }
    }
    fn show_cursor(&mut self) {
        if self.cursor_hidden {
            self.cursor_hidden = false;
            unsafe {
                SetCursor(LoadCursorW(None, IDC_ARROW).ok());
            }
        }
    }
    /// Any user activity (mouse move, key): restart the idle countdown, bring back cursor and bar.
    fn activity(&mut self) {
        self.last_move = Instant::now();
        self.show_cursor();
        if !self.bar_target_visible() {
            self.fade_to(1.0, 0.15);
        }
    }
    /// Idle: mark the cursor hidden; WM_SETCURSOR returns the NULL cursor for HTCLIENT while the flag is set.
    /// WM_SETCURSOR is sent to ourselves (not SetCursorPos, which fakes input) so the new cursor takes effect at once.
    fn hide_cursor(&mut self) {
        self.cursor_hidden = true;
        unsafe {
            let mut pt = POINT::default();
            let mut r = RECT::default();
            if GetCursorPos(&mut pt).is_ok() && GetClientRect(self.hwnd, &mut r).is_ok() {
                let _ = ScreenToClient(self.hwnd, &mut pt);
                if PtInRect(&r, pt).as_bool() {
                    SendMessageW(self.hwnd, WM_SETCURSOR, Some(WPARAM(self.hwnd.0 as usize)), Some(LPARAM((HTCLIENT as isize) | ((WM_MOUSEMOVE as isize) << 16))));
                }
            }
        }
    }
    /// Safety net for the idle logic: if the pointer moved over our window but WM_MOUSEMOVE never reached us
    /// (e.g. another window of the process tree got the hit-test), treat the screen-position change as activity.
    fn poll_cursor(&mut self) {
        unsafe {
            let mut pt = POINT::default();
            if GetCursorPos(&mut pt).is_err() {
                return;
            }
            let moved = (pt.x, pt.y) != self.last_screen_pos;
            self.last_screen_pos = (pt.x, pt.y);
            if !moved {
                return;
            }
            let under = WindowFromPoint(pt);
            if !under.0.is_null() && GetAncestor(under, GA_ROOT) == self.hwnd {
                self.activity();
            }
        }
    }
    fn on_bar(&self, y: i32) -> bool {
        self.bar_target_visible() && (y as f32) >= self.layout().top
    }
    fn seek_to_x(&mut self, x: f32, final_: bool) {
        let l = self.layout();
        if self.dur <= 0.0 {
            return;
        }
        let f = ((x - l.seek_x0) / (l.seek_x1 - l.seek_x0)).clamp(0.0, 1.0) as f64;
        let t = f * self.dur;
        self.pos = t;
        mpv_cmd(&["seek", &format!("{t:.3}"), if final_ { "absolute+exact" } else { "absolute+keyframes" }]);
        self.dirty = true;
    }
    fn set_volume_x(&mut self, x: f32) {
        let l = self.layout();
        let v = (((x - l.vol_x0) / (l.vol_x1 - l.vol_x0)).clamp(0.0, 1.0) * 100.0) as f64;
        self.volume = v;
        mpv_set_f64("volume", v);
        self.dirty = true;
    }
    unsafe fn toggle_fullscreen(&mut self) {
        if !self.fullscreen {
            self.saved_place.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
            let _ = GetWindowPlacement(self.hwnd, &mut self.saved_place);
            self.saved_style = GetWindowLongPtrW(self.hwnd, GWL_STYLE);
            let mon = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(mon, &mut mi);
            let r = mi.rcMonitor;
            SetWindowLongPtrW(self.hwnd, GWL_STYLE, (WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN).0 as isize);
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOP), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_FRAMECHANGED | SWP_NOOWNERZORDER);
            self.fullscreen = true;
        } else {
            SetWindowLongPtrW(self.hwnd, GWL_STYLE, self.saved_style);
            let _ = SetWindowPlacement(self.hwnd, &self.saved_place);
            let _ = SetWindowPos(self.hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER);
            self.fullscreen = false;
        }
    }
    fn apply_size(&mut self) {
        let (w, h) = self.client();
        unsafe {
            let _ = MoveWindow(self.container, 0, 0, w, h, true);
            if let Some(ov) = &mut self.overlay {
                if let Err(e) = ov.resize(w, h, self.scale) {
                    log_line(&format!("overlay resize error {e}"));
                }
                let _ = ov.dcomp.Commit();
            }
        }
        self.dirty = true;
    }
}

// ---------------------------------------------------------------- timing output

unsafe fn emit_timing(a: &App) {
    let line = format!(
        "LANTERNA_TIMING {{\"impl\":\"win32-rs\",\"window_ms\":{},\"loaded_ms\":{},\"first_frame_ms\":{}}}",
        a.window_ms,
        a.loaded_ms.unwrap_or(-1),
        a.first_frame_ms.unwrap_or(-1)
    );
    if let Ok(exe) = std::env::current_exe() {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(exe.parent().unwrap().join("timings.log")) {
            let _ = writeln!(f, "{line}");
        }
    }
    let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    let mut h = GetStdHandle(STD_OUTPUT_HANDLE).unwrap_or_default();
    if h.is_invalid() || h.0.is_null() {
        h = CreateFileW(w!("CONOUT$"), FILE_GENERIC_WRITE.0, FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None).unwrap_or_default();
    }
    if !h.is_invalid() && !h.0.is_null() {
        let bytes = format!("{line}\r\n");
        let mut written = 0u32;
        let _ = WriteFile(h, Some(bytes.as_bytes()), Some(&mut written), None);
    }
}

// ---------------------------------------------------------------- mpv events

unsafe fn drain_events() {
    let ctx = MPV.load(Ordering::Acquire);
    if ctx.is_null() {
        return;
    }
    let a = app();
    loop {
        let ev = &*(api().wait_event)(ctx, 0.0);
        match ev.event_id {
            EV_NONE => break,
            EV_SHUTDOWN => break,
            EV_START_FILE => log_line("start-file"),
            EV_FILE_LOADED => {
                if a.loaded_ms.is_none() {
                    a.loaded_ms = Some(now_ms());
                }
            }
            EV_PLAYBACK_RESTART => {
                if a.loaded_ms.is_some() && a.first_frame_ms.is_none() {
                    a.first_frame_ms = Some(now_ms());
                    if a.measure {
                        SetTimer(Some(a.hwnd), 2, 300, None);
                    }
                }
            }
            EV_END_FILE => {
                let e = &*(ev.data as *const MpvEventEndFile);
                let msg = if e.error < 0 { CStr::from_ptr((api().error_string)(e.error)).to_string_lossy().into_owned() } else { String::new() };
                log_line(&format!("end-file reason={} error={} {}", e.reason, e.error, msg));
            }
            EV_PROPERTY_CHANGE => {
                let p = &*(ev.data as *const MpvEventProperty);
                let name = CStr::from_ptr(p.name).to_string_lossy();
                let dv = if p.format == FMT_DOUBLE && !p.data.is_null() { Some(*(p.data as *const f64)) } else { None };
                match name.as_ref() {
                    "time-pos" => {
                        if a.drag != Drag::Seek {
                            a.pos = dv.unwrap_or(0.0);
                            a.dirty = true;
                        }
                    }
                    "duration" => {
                        a.dur = dv.unwrap_or(0.0);
                        a.dirty = true;
                    }
                    "volume" => {
                        if a.drag != Drag::Volume {
                            a.volume = dv.unwrap_or(0.0);
                            a.dirty = true;
                        }
                    }
                    "pause" => {
                        a.paused = p.format == FMT_FLAG && !p.data.is_null() && *(p.data as *const c_int) != 0;
                        a.dirty = true;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------- window procedures

fn loword(l: isize) -> i32 {
    (l & 0xFFFF) as i16 as i32
}
fn hiword(l: isize) -> i32 {
    ((l >> 16) & 0xFFFF) as i16 as i32
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if APP.load(Ordering::Acquire).is_null() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let a = app();
    match msg {
        WM_ERASEBKGND => {
            let hdc = HDC(wp.0 as *mut c_void);
            let mut r = RECT::default();
            let _ = GetClientRect(hwnd, &mut r);
            FillRect(hdc, &r, HBRUSH(GetStockObject(BLACK_BRUSH).0));
            LRESULT(1)
        }
        WM_SIZE => {
            if wp.0 as u32 != SIZE_MINIMIZED {
                a.apply_size();
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            a.scale = (wp.0 & 0xFFFF) as f32 / 96.0;
            let r = &*(lp.0 as *const RECT);
            let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            LRESULT(0)
        }
        WM_MPV_READY | WM_MPV_WAKE => {
            WAKE_PENDING.store(false, Ordering::Release);
            drain_events();
            LRESULT(0)
        }
        WM_TIMER => {
            match wp.0 {
                1 => {
                    a.poll_cursor();
                    a.apply_opacity();
                    if a.bar_target_visible() && a.drag == Drag::None && a.last_move.elapsed().as_millis() >= 2000 {
                        a.fade_to(0.0, 0.3);
                        a.hide_cursor();
                    }
                    if a.dirty {
                        a.redraw();
                    }
                }
                2 => {
                    let _ = KillTimer(Some(hwnd), 2);
                    emit_timing(a);
                    let _ = DestroyWindow(hwnd);
                }
                3 => {
                    emit_timing(a);
                    let _ = DestroyWindow(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            if a.cursor_hidden && (lp.0 & 0xFFFF) as u32 == HTCLIENT {
                SetCursor(None);
                return LRESULT(1);
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_MOUSEMOVE => {
            let (x, y) = (loword(lp.0), hiword(lp.0));
            if (x, y) == a.last_pos {
                return LRESULT(0);
            }
            a.last_pos = (x, y);
            a.activity();
            match a.drag {
                Drag::Seek => a.seek_to_x(x as f32, false),
                Drag::Volume => a.set_volume_x(x as f32),
                Drag::None => {}
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let (x, y) = (loword(lp.0), hiword(lp.0));
            if a.on_bar(y) {
                let l = a.layout();
                let s = a.scale;
                let ly = y as f32 - l.top;
                let xf = x as f32;
                if (xf - l.play_cx).abs() <= l.play_r + 6.0 * s {
                    mpv_cmd(&["cycle", "pause"]);
                } else if xf >= l.seek_x0 - 8.0 * s && xf <= l.seek_x1 + 8.0 * s && (ly - l.mid).abs() <= 16.0 * s {
                    a.drag = Drag::Seek;
                    SetCapture(hwnd);
                    a.seek_to_x(xf, false);
                } else if xf >= l.vol_x0 - 8.0 * s && xf <= l.vol_x1 + 8.0 * s && (ly - l.mid).abs() <= 16.0 * s {
                    a.drag = Drag::Volume;
                    SetCapture(hwnd);
                    a.set_volume_x(xf);
                }
            } else if msg == WM_LBUTTONDBLCLK {
                a.toggle_fullscreen();
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if a.drag != Drag::None {
                if a.drag == Drag::Seek {
                    a.seek_to_x(loword(lp.0) as f32, true);
                }
                a.drag = Drag::None;
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let d = ((wp.0 >> 16) & 0xFFFF) as i16;
            mpv_cmd(&["add", "volume", if d > 0 { "5" } else { "-5" }]);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            match VIRTUAL_KEY(wp.0 as u16) {
                VK_SPACE => mpv_cmd(&["cycle", "pause"]),
                VK_LEFT => mpv_cmd(&["seek", "-5", "relative"]),
                VK_RIGHT => mpv_cmd(&["seek", "5", "relative"]),
                VK_UP => mpv_cmd(&["add", "volume", "5"]),
                VK_DOWN => mpv_cmd(&["add", "volume", "-5"]),
                VK_F => a.toggle_fullscreen(),
                VK_ESCAPE => {
                    if a.fullscreen {
                        a.toggle_fullscreen();
                    }
                }
                VK_Q => {
                    let _ = DestroyWindow(hwnd);
                }
                _ => {}
            }
            a.activity();
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(Some(hwnd), 1);
            let ctx = MPV.swap(std::ptr::null_mut(), Ordering::AcqRel);
            if !ctx.is_null() {
                // safety net: if mpv shutdown ever hangs, do not leave a zombie process
                std::thread::spawn(|| {
                    std::thread::sleep(std::time::Duration::from_secs(4));
                    log_line("shutdown watchdog fired");
                    ExitProcess(0);
                });
                (api().terminate_destroy)(ctx);
            }
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn container_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    DefWindowProcW(hwnd, msg, wp, lp)
}

// ---------------------------------------------------------------- main

fn main() {
    unsafe {
        init_t0();
        let args: Vec<String> = std::env::args().skip(1).collect();
        let measure = args.iter().any(|a| a == "--measure");
        let mut file = None;
        let mut extra: Vec<(String, String)> = Vec::new();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            if a == "--mpv-opt" {
                if let Some((k, v)) = it.next().and_then(|kv| kv.split_once('=')) {
                    extra.push((k.to_string(), v.to_string()));
                }
            } else if !a.starts_with("--") && file.is_none() {
                file = Some(a.clone());
            }
        }

        // Start loading libmpv and creating the mpv context immediately, in parallel with window creation.
        let (tx, rx) = channel::<(isize, isize)>();
        std::thread::spawn(move || mpv_thread(rx, file, extra));

        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap().into();
        let black = HBRUSH(GetStockObject(BLACK_BRUSH).0);
        let arrow = LoadCursorW(None, IDC_ARROW).ok();
        let cls = w!("LanternaMain");
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst,
            hCursor: arrow.unwrap_or_default(),
            hbrBackground: black,
            lpszClassName: cls,
            ..Default::default()
        });
        let ccls = w!("LanternaVideo");
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(container_proc),
            hInstance: hinst,
            hbrBackground: black,
            lpszClassName: ccls,
            ..Default::default()
        });

        let dpi = GetDpiForSystem();
        let scale = dpi as f32 / 96.0;
        let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
        let mut r = RECT { left: 0, top: 0, right: (1280.0 * scale) as i32, bottom: (720.0 * scale) as i32 };
        let _ = AdjustWindowRectExForDpi(&mut r, style, false, WINDOW_EX_STYLE(0), dpi);
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), cls, w!("Lanterna"), style, CW_USEDEFAULT, CW_USEDEFAULT, r.right - r.left, r.bottom - r.top, None, None, Some(hinst), None).unwrap();
        let mut cr = RECT::default();
        let _ = GetClientRect(hwnd, &mut cr);
        let (cw, ch) = (cr.right - cr.left, cr.bottom - cr.top);
        // Disabled container: hit-testing skips disabled windows, so mouse input reaches the top-level
        // window instead of mpv's own child window (which lives on mpv's VO thread).
        let container = CreateWindowExW(WINDOW_EX_STYLE(0), ccls, w!(""), WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS | WS_DISABLED, 0, 0, cw, ch, Some(hwnd), None, Some(hinst), None).unwrap();

        let app_box = Box::new(App {
            hwnd,
            container,
            scale,
            pos: 0.0,
            dur: 0.0,
            volume: 100.0,
            paused: false,
            fullscreen: false,
            saved_style: 0,
            saved_place: WINDOWPLACEMENT::default(),
            last_move: Instant::now(),
            last_pos: (-1, -1),
            last_screen_pos: (i32::MIN, i32::MIN),
            cursor_hidden: false,
            drag: Drag::None,
            overlay: None,
            fade_from: 0.0,
            fade_to: 0.0,
            fade_start: Instant::now(),
            fade_dur: 0.15,
            applied_opacity: 0.0,
            dirty: true,
            measure,
            window_ms: 0,
            loaded_ms: None,
            first_frame_ms: None,
        });
        APP.store(Box::into_raw(app_box), Ordering::Release);

        // Hand the container HWND to the mpv thread right away so initialize/loadfile can start.
        let _ = tx.send((container.0 as isize, hwnd.0 as isize));

        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = UpdateWindow(hwnd);
        app().window_ms = now_ms();

        match Overlay::new(hwnd) {
            Ok(ov) => {
                let a = app();
                a.overlay = Some(ov);
                a.apply_size();
                a.fade_to(1.0, 0.15);
                a.last_move = Instant::now();
            }
            Err(e) => log_line(&format!("overlay init failed: {e}")),
        }
        SetTimer(Some(hwnd), 1, 16, None);
        if measure {
            SetTimer(Some(hwnd), 3, 25_000, None);
        }
        let _ = SetForegroundWindow(hwnd);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
