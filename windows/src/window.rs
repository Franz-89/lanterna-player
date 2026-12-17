//! Top-level window and video container: creation, dark frame, DPI, geometry, fullscreen.

use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use lanterna_core::WindowGeometry;
use lanterna_core::settings::WindowSize;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWINDOWATTRIBUTE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BLACK_BRUSH, GetMonitorInfoW, GetStockObject, HBRUSH, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITORINFO,
    MonitorFromRect, MonitorFromWindow,
};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_DBLCLKS, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, GWL_STYLE, GetSystemMetrics, GetWindowLongPtrW,
    GetWindowPlacement, GetWindowRect, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT,
    HTTOPRIGHT, HWND_NOTOPMOST, HWND_TOP, HWND_TOPMOST, GWL_EXSTYLE, IDC_ARROW, IMAGE_ICON, LR_DEFAULTCOLOR, LoadCursorW, LoadImageW,
    IsIconic, IsZoomed, WS_EX_TOPMOST, WS_MAXIMIZEBOX, WS_THICKFRAME,
    RegisterClassExW, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPlacement, SetWindowPos, WINDOW_EX_STYLE,
    WINDOWPLACEMENT, WNDCLASSEXW, WNDPROC, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_DISABLED, WS_OVERLAPPEDWINDOW,
    WS_POPUP, WS_VISIBLE, WPF_RESTORETOMAXIMIZED, SW_SHOWMAXIMIZED,
};
use windows::core::{PCWSTR, w};

use crate::theme;
use crate::util::wide;

const MAIN_CLASS: PCWSTR = w!("LanternaMain");
const VIDEO_CLASS: PCWSTR = w!("LanternaVideo");

/// Fullscreen and "has the user shaped the window" bookkeeping.
pub struct WindowState {
    pub fullscreen: bool,
    pub audio: bool,
    pub audio_width: Option<u32>,
    pub audio_size_pending: bool,
    saved_style: isize,
    saved_place: WINDOWPLACEMENT,
    /// The user moved, resized, maximised or restored geometry: skip the Custom mode auto-fit.
    pub user_shaped: bool,
    /// What to restore when leaving Picture-in-Picture; `Some` while the compact window is active.
    pip: Option<PipSaved>,
}

/// The window as it was before Picture-in-Picture.
struct PipSaved {
    style: isize,
    place: WINDOWPLACEMENT,
    topmost: bool,
}

impl WindowState {
    pub fn new(user_shaped: bool) -> WindowState {
        WindowState {
            fullscreen: false, audio: false, audio_width: None, audio_size_pending: false,
            saved_style: 0, saved_place: WINDOWPLACEMENT::default(), user_shaped, pip: None,
        }
    }

    pub fn is_pip(&self) -> bool {
        self.pip.is_some()
    }
}

/// Mirrors `WindowState::is_pip` for the window procedure, which must answer `WM_NCCALCSIZE`
/// and `WM_GETMINMAXINFO` without touching the application state.
static PIP_ACTIVE: AtomicBool = AtomicBool::new(false);
/// Audio resize rules apply to the framed window, including while its placement is restored.
static AUDIO_FRAMED: AtomicBool = AtomicBool::new(false);
/// Width / height the Picture-in-Picture window keeps while it is resized (`f32` bits).
static PIP_ASPECT: AtomicU32 = AtomicU32::new(0);

pub fn pip_active() -> bool {
    PIP_ACTIVE.load(Ordering::Relaxed)
}

pub fn pip_aspect() -> f32 {
    let a = f32::from_bits(PIP_ASPECT.load(Ordering::Relaxed));
    if a.is_finite() && a > 0.1 { a } else { 16.0 / 9.0 }
}

fn set_pip_aspect(aspect: f32) {
    PIP_ASPECT.store(aspect.clamp(0.25, 4.0).to_bits(), Ordering::Relaxed);
}

fn load_icon(hinst: HINSTANCE, cx: i32, cy: i32) -> windows::Win32::UI::WindowsAndMessaging::HICON {
    // SAFETY: resource id 1 is the icon embedded by build.rs.
    unsafe {
        LoadImageW(Some(hinst), PCWSTR(std::ptr::without_provenance::<u16>(1)), IMAGE_ICON, cx, cy, LR_DEFAULTCOLOR)
            .map(|h| windows::Win32::UI::WindowsAndMessaging::HICON(h.0))
            .unwrap_or_default()
    }
}

/// Registers the window classes. Both paint black so no frame is ever white.
pub fn register_classes(hinst: HINSTANCE, main_proc: WNDPROC) -> windows::core::Result<()> {
    // SAFETY: class structures are fully initialised and the stock objects are never freed.
    unsafe {
        let black = HBRUSH(GetStockObject(BLACK_BRUSH).0);
        let arrow = LoadCursorW(None, IDC_ARROW)?;
        let main = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: main_proc,
            hInstance: hinst,
            hIcon: load_icon(hinst, GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CYICON)),
            hIconSm: load_icon(hinst, GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON)),
            hCursor: arrow,
            hbrBackground: black,
            lpszClassName: MAIN_CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&main) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        let video = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(container_proc),
            hInstance: hinst,
            hbrBackground: black,
            lpszClassName: VIDEO_CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&video) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        Ok(())
    }
}

unsafe extern "system" fn container_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: forwarding to the default procedure with the message's own arguments.
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

const MAIN_STYLE: windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE =
    windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(WS_OVERLAPPEDWINDOW.0 | WS_CLIPCHILDREN.0);

const AUDIO_WIDTH_FILE: &str = "audio-width";

/// Read only when the first audio file is classified, on the core listener thread.
pub fn load_audio_width(dir: &Path) -> Option<u32> {
    std::fs::read_to_string(dir.join(AUDIO_WIDTH_FILE)).ok()?.trim().parse::<u32>().ok()
        .filter(|&w| w >= theme::AUDIO_MIN_W)
}

pub fn save_audio_width(dir: &Path, width: u32) -> std::io::Result<()> {
    let temp = dir.join("audio-width.tmp");
    std::fs::write(&temp, width.to_string())?;
    std::fs::rename(temp, dir.join(AUDIO_WIDTH_FILE))
}

pub fn audio_framed() -> bool {
    AUDIO_FRAMED.load(Ordering::Relaxed)
}

pub fn audio_outer_size(dpi: u32, width: u32) -> (i32, i32) {
    let px = |dip: u32| (f64::from(dip) * f64::from(dpi) / 96.0).round() as i32;
    let mut r = RECT { right: px(width), bottom: px(theme::AUDIO_CLIENT_H), ..RECT::default() };
    // SAFETY: valid RECT; the maximize box has no bearing on the frame thickness.
    unsafe { let _ = AdjustWindowRectExForDpi(&mut r, MAIN_STYLE, false, WINDOW_EX_STYLE(0), dpi); }
    (r.right - r.left, r.bottom - r.top)
}

pub fn normal(hwnd: HWND) -> bool {
    // SAFETY: plain queries.
    unsafe { !IsIconic(hwnd).as_bool() && !IsZoomed(hwnd).as_bool() }
}

pub fn set_audio_mode(hwnd: HWND, state: &mut WindowState, on: bool) {
    state.audio = on;
    state.audio_size_pending = on;
    AUDIO_FRAMED.store(on && !state.fullscreen, Ordering::Relaxed);
    if !on && state.fullscreen {
        // Fullscreen may have been entered from the compact window.
        state.saved_style |= WS_MAXIMIZEBOX.0 as isize;
    } else if !on {
        set_maximize_box(hwnd, true);
    }
}

fn set_maximize_box(hwnd: HWND, enabled: bool) {
    // SAFETY: updates the style and frame of our own window.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let mask = WS_MAXIMIZEBOX.0 as isize;
        let updated = if enabled { style | mask } else { style & !mask };
        if updated != style {
            SetWindowLongPtrW(hwnd, GWL_STYLE, updated);
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
        }
    }
}

/// Adjusts the framed window at its current position, keeping it inside the work area.
pub fn fit_to_audio(hwnd: HWND, state: &mut WindowState) {
    if state.fullscreen || !normal(hwnd) {
        return;
    }
    state.audio_size_pending = false;
    set_maximize_box(hwnd, false);
    // SAFETY: querying and resizing our own window.
    unsafe {
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err() {
            return;
        }
        let dpi = dpi_of(hwnd);
        let requested = state.audio_width.unwrap_or(theme::AUDIO_CLIENT_W);
        let work = work_area(&r);
        let (min, _) = audio_outer_size(dpi, theme::AUDIO_MIN_W);
        let work_width = work.right - work.left;
        // Limit the request before computing the framed size, including for hand-edited settings.
        let max_dip = ((work_width.max(0) as f64 * 96.0) / f64::from(dpi)).ceil() as u32;
        let (w, h) = audio_outer_size(dpi, requested.clamp(theme::AUDIO_MIN_W, max_dip.max(theme::AUDIO_MIN_W)));
        let w = w.min(work_width.max(min));
        let x = r.left.clamp(work.left, (work.right - w).max(work.left));
        let y = r.top.clamp(work.top, (work.bottom - h).max(work.top));
        let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
    }
}

/// Requested placement of the main window in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// `None` lets Windows choose the position.
    pub pos: Option<(i32, i32)>,
    pub size: (i32, i32),
    pub maximized: bool,
}

/// Work area of the monitor nearest to `rect`.
fn work_area(rect: &RECT) -> RECT {
    // SAFETY: MONITORINFO is initialised with its size and filled by the call.
    unsafe {
        let mon = MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        mi.rcWork
    }
}

/// Where to open: the saved geometry when it is still on a monitor, otherwise a default size.
pub fn initial_placement(saved: Option<&WindowGeometry>, dpi: u32) -> Placement {
    let scale = dpi as f32 / 96.0;
    if let Some(g) = saved {
        let rect = RECT { left: g.x, top: g.y, right: g.x + g.width as i32, bottom: g.y + g.height as i32 };
        // SAFETY: plain query.
        let on_screen = unsafe { !MonitorFromRect(&rect, MONITOR_DEFAULTTONULL).is_invalid() };
        let work = work_area(&rect);
        let (ww, wh) = (work.right - work.left, work.bottom - work.top);
        let size = ((g.width as i32).clamp(1, ww.max(1)), (g.height as i32).clamp(1, wh.max(1)));
        if on_screen && g.width >= 200 && g.height >= 150 {
            return Placement { pos: Some((g.x, g.y)), size, maximized: g.maximized };
        }
    }
    let mut r = RECT {
        left: 0,
        top: 0,
        right: (theme::DEFAULT_CLIENT_W as f32 * scale) as i32,
        bottom: (theme::DEFAULT_CLIENT_H as f32 * scale) as i32,
    };
    // SAFETY: valid RECT and constant style.
    unsafe {
        let _ = AdjustWindowRectExForDpi(&mut r, MAIN_STYLE, false, WINDOW_EX_STYLE(0), dpi);
    }
    Placement { pos: None, size: (r.right - r.left, r.bottom - r.top), maximized: false }
}

/// Creates the (hidden) main window and its disabled video container child.
pub fn create_windows(hinst: HINSTANCE, p: &Placement) -> windows::core::Result<(HWND, HWND)> {
    let title = wide(crate::strings::app_name());
    // SAFETY: classes are registered; all pointers outlive the calls.
    unsafe {
        let (x, y) = p.pos.unwrap_or((CW_USEDEFAULT, CW_USEDEFAULT));
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), MAIN_CLASS, PCWSTR(title.as_ptr()), MAIN_STYLE, x, y, p.size.0, p.size.1, None, None, Some(hinst), None)?;
        style_frame(hwnd);
        let (w, h) = client_size(hwnd);
        // Hit-testing skips disabled windows, so mouse input reaches the main window instead of
        // mpv's own child window (which lives on mpv's VO thread).
        let container = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            VIDEO_CLASS,
            w!(""),
            WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS | WS_DISABLED,
            0,
            0,
            w,
            h,
            Some(hwnd),
            None,
            Some(hinst),
            None,
        )?;
        Ok((hwnd, container))
    }
}

/// Dark title bar from creation; Mica backdrop where the system has it (ignored elsewhere).
pub fn style_frame(hwnd: HWND) {
    let set = |attr: i32, value: i32| {
        // SAFETY: the value pointer is valid for the stated size.
        unsafe {
            let _ = DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(attr), (&raw const value).cast::<c_void>(), std::mem::size_of::<i32>() as u32);
        }
    };
    set(19, 1); // DWMWA_USE_IMMERSIVE_DARK_MODE before Windows 10 2004
    set(20, 1); // DWMWA_USE_IMMERSIVE_DARK_MODE
    set(38, 2); // DWMWA_SYSTEMBACKDROP_TYPE = DWMSBT_MAINWINDOW (Mica), Windows 11 22621+
}

pub fn client_size(hwnd: HWND) -> (i32, i32) {
    let mut r = RECT::default();
    // SAFETY: valid out pointer.
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut r);
    }
    (r.right - r.left, r.bottom - r.top)
}

pub fn dpi_of(hwnd: HWND) -> u32 {
    // SAFETY: plain queries.
    let d = unsafe { GetDpiForWindow(hwnd) };
    if d == 0 { unsafe { GetDpiForSystem() } } else { d }
}

/// Smallest outer window size for the minimum client size at `dpi`.
pub fn min_outer_size(dpi: u32) -> (i32, i32) {
    let s = dpi as f32 / 96.0;
    let mut r = RECT { left: 0, top: 0, right: (theme::MIN_CLIENT_W as f32 * s) as i32, bottom: (theme::MIN_CLIENT_H as f32 * s) as i32 };
    // SAFETY: valid RECT and constant style.
    unsafe {
        let _ = AdjustWindowRectExForDpi(&mut r, MAIN_STYLE, false, WINDOW_EX_STYLE(0), dpi);
    }
    (r.right - r.left, r.bottom - r.top)
}

/// Client size that shows a video of `video` pixels at `fraction` of the available area, keeping
/// its aspect ratio. `available` is the largest client size the screen allows.
pub fn fit_client_size(video: (u32, u32), available: (i32, i32), fraction: f32, min: (i32, i32)) -> (i32, i32) {
    let (vw, vh) = (video.0.max(1) as f32, video.1.max(1) as f32);
    let k = ((available.0 as f32 * fraction) / vw).min((available.1 as f32 * fraction) / vh);
    let mut w = (vw * k).round() as i32;
    let mut h = (vh * k).round() as i32;
    // Very small windows: raise to the minimum on the limiting side while keeping the aspect.
    if w < min.0 || h < min.1 {
        let up = (min.0 as f32 / vw).max(min.1 as f32 / vh);
        w = (vw * up).round() as i32;
        h = (vh * up).round() as i32;
    }
    (w.min(available.0.max(1)), h.min(available.1.max(1)))
}

/// Scales video pixels to client pixels, subject to the minimum size and available work area.
pub fn scaled_client_size(video: (u32, u32), scale: f32, available: (i32, i32), min: (i32, i32)) -> (i32, i32) {
    let (vw, vh) = (f64::from(video.0.max(1)), f64::from(video.1.max(1)));
    let (aw, ah) = (available.0.max(0), available.1.max(0));
    let minimum = (f64::from(min.0) / vw).max(f64::from(min.1) / vh);
    let maximum = (f64::from(aw) / vw).min(f64::from(ah) / vh);
    // The work area takes precedence if the minimum cannot fit at the video's aspect ratio.
    let scale = f64::from(scale).max(minimum).min(maximum);
    ((vw * scale).round() as i32, (vh * scale).round() as i32)
}

/// Places an outer window around a centre while keeping it inside the work area.
pub fn place_around_center(center: (i32, i32), outer: (i32, i32), work: RECT) -> (i32, i32) {
    let x = (center.0 - outer.0 / 2).clamp(work.left, (work.right - outer.0).max(work.left));
    let y = (center.1 - outer.1 / 2).clamp(work.top, (work.bottom - outer.1).max(work.top));
    (x, y)
}

/// Resizes the normal window for a video, using the work area of its current monitor.
pub fn fit_to_video(hwnd: HWND, video: (u32, u32), mode: WindowSize, center_on_monitor: bool) {
    let dpi = dpi_of(hwnd);
    // SAFETY: plain Win32 queries with valid pointers.
    unsafe {
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return;
        }
        let work = mi.rcWork;
        let mut frame = RECT::default();
        let _ = AdjustWindowRectExForDpi(&mut frame, MAIN_STYLE, false, WINDOW_EX_STYLE(0), dpi);
        let (fw, fh) = (frame.right - frame.left, frame.bottom - frame.top);
        let avail = ((work.right - work.left) - fw, (work.bottom - work.top) - fh);
        let min = (
            (theme::MIN_CLIENT_W as f32 * dpi as f32 / 96.0) as i32,
            (theme::MIN_CLIENT_H as f32 * dpi as f32 / 96.0) as i32,
        );
        let scale = match mode {
            WindowSize::Half => Some(0.5),
            WindowSize::Original => Some(1.0),
            WindowSize::Double => Some(2.0),
            WindowSize::Custom => None,
        };
        let (cw, ch) = match scale {
            Some(scale) => scaled_client_size(video, scale, avail, min),
            None => fit_client_size(video, avail, theme::FIT_FRACTION, min),
        };
        let (ow, oh) = (cw + fw, ch + fh);
        let (x, y) = if center_on_monitor || mode == WindowSize::Custom {
            (work.left + ((work.right - work.left) - ow) / 2, work.top + ((work.bottom - work.top) - oh) / 2)
        } else {
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r).is_err() {
                return;
            }
            let center = (r.left + (r.right - r.left) / 2, r.top + (r.bottom - r.top) / 2);
            place_around_center(center, (ow, oh), work)
        };
        let _ = SetWindowPos(hwnd, None, x, y, ow, oh, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
    }
}

/// Position and size to remember: the normal (restored) rectangle, in screen pixels.
pub fn capture_geometry(hwnd: HWND, state: &WindowState) -> Option<WindowGeometry> {
    let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    // SAFETY: valid out pointers; the placement of a fullscreen window was saved when entering.
    unsafe {
        if state.fullscreen {
            wp = state.saved_place;
        } else if let Some(p) = &state.pip {
            wp = p.place;
        } else if GetWindowPlacement(hwnd, &mut wp).is_err() {
            return None;
        }
        let normal = wp.rcNormalPosition;
        // rcNormalPosition is relative to the work area for windows with a taskbar button.
        let mon = MonitorFromRect(&normal, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let (dx, dy) = (mi.rcWork.left - mi.rcMonitor.left, mi.rcWork.top - mi.rcMonitor.top);
        let maximized = wp.showCmd == SW_SHOWMAXIMIZED.0 as u32 || (wp.flags.0 & WPF_RESTORETOMAXIMIZED.0) != 0;
        let (w, h) = (normal.right - normal.left, normal.bottom - normal.top);
        if w <= 0 || h <= 0 {
            return None;
        }
        Some(WindowGeometry { x: normal.left + dx, y: normal.top + dy, width: w as u32, height: h as u32, maximized })
    }
}

/// Switches between fullscreen (borderless, covering the monitor) and the previous placement.
pub fn toggle_fullscreen(hwnd: HWND, state: &mut WindowState) {
    // SAFETY: standard window style/placement manipulation on our own window.
    unsafe {
        if !state.fullscreen {
            if state.audio {
                AUDIO_FRAMED.store(false, Ordering::Relaxed);
            }
            state.saved_place.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
            let _ = GetWindowPlacement(hwnd, &mut state.saved_place);
            state.saved_style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(mon, &mut mi);
            let r = mi.rcMonitor;
            SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN).0 as isize);
            let _ = SetWindowPos(hwnd, Some(HWND_TOP), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_FRAMECHANGED | SWP_NOOWNERZORDER);
            state.fullscreen = true;
        } else {
            SetWindowLongPtrW(hwnd, GWL_STYLE, state.saved_style);
            let _ = SetWindowPlacement(hwnd, &state.saved_place);
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER,
            );
            state.fullscreen = false;
            if state.audio {
                AUDIO_FRAMED.store(true, Ordering::Relaxed);
                state.audio_size_pending = true;
                fit_to_audio(hwnd, state);
            }
        }
        if !state.audio {
            state.user_shaped = true;
        }
    }
}


// ---------------------------------------------------------------------------- always on top

pub fn is_topmost(hwnd: HWND) -> bool {
    // SAFETY: plain query on our own window.
    unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 }
}

pub fn set_topmost(hwnd: HWND, on: bool) {
    // SAFETY: changes only the z-order band of our own window.
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(if on { HWND_TOPMOST } else { HWND_NOTOPMOST }),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

// ---------------------------------------------------------------------------- Picture-in-Picture

const DWMWA_WINDOW_CORNER_PREFERENCE: i32 = 33;
const DWMWCP_DEFAULT: i32 = 0;
const DWMWCP_ROUND: i32 = 2;

fn set_corner_preference(hwnd: HWND, preference: i32) {
    // SAFETY: the value pointer is valid for the stated size; older systems reject the attribute.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(DWMWA_WINDOW_CORNER_PREFERENCE),
            (&raw const preference).cast::<c_void>(),
            std::mem::size_of::<i32>() as u32,
        );
    }
}

/// Outer size in pixels of the compact window for a video of `aspect` (width / height).
pub fn pip_size(dpi: u32, aspect: f32, width_dip: f32) -> (i32, i32) {
    let w = (width_dip * dpi as f32 / 96.0).round();
    (w as i32, (w / aspect.max(0.1)).round().max(1.0) as i32)
}

/// Switches to the compact, borderless, always-on-top window in the bottom-right corner of the
/// work area. The previous style, placement and z-order band are kept for [`leave_pip`].
pub fn enter_pip(hwnd: HWND, state: &mut WindowState, aspect: f32) {
    if state.pip.is_some() {
        return;
    }
    let dpi = dpi_of(hwnd);
    // SAFETY: standard window style/placement manipulation on our own window.
    unsafe {
        let mut place = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        let _ = GetWindowPlacement(hwnd, &mut place);
        state.pip = Some(PipSaved { style: GetWindowLongPtrW(hwnd, GWL_STYLE), place, topmost: is_topmost(hwnd) });
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let work = mi.rcWork;
        set_pip_aspect(aspect);
        PIP_ACTIVE.store(true, Ordering::Relaxed);
        let (w, h) = pip_size(dpi, aspect, theme::PIP_W);
        let margin = (theme::PIP_MARGIN * dpi as f32 / 96.0).round() as i32;
        let (x, y) = (work.right - margin - w, work.bottom - margin - h);
        SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_POPUP | WS_THICKFRAME | WS_VISIBLE | WS_CLIPCHILDREN).0 as isize);
        set_corner_preference(hwnd, DWMWCP_ROUND);
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
    }
}

/// Returns to the window as it was before [`enter_pip`].
pub fn leave_pip(hwnd: HWND, state: &mut WindowState) {
    let Some(saved) = state.pip.take() else { return };
    PIP_ACTIVE.store(false, Ordering::Relaxed);
    // SAFETY: standard window style/placement manipulation on our own window.
    unsafe {
        set_corner_preference(hwnd, DWMWCP_DEFAULT);
        SetWindowLongPtrW(hwnd, GWL_STYLE, saved.style);
        let _ = SetWindowPlacement(hwnd, &saved.place);
        let _ = SetWindowPos(
            hwnd,
            Some(if saved.topmost { HWND_TOPMOST } else { HWND_NOTOPMOST }),
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }
    state.user_shaped = true;
}

/// Keeps the compact window's width and anchors its bottom-right corner while the height follows
/// a new video aspect.
pub fn refit_pip(hwnd: HWND, aspect: f32) {
    set_pip_aspect(aspect);
    let mut r = RECT::default();
    // SAFETY: valid out pointer; moving our own window.
    unsafe {
        if GetWindowRect(hwnd, &mut r).is_err() {
            return;
        }
        let w = r.right - r.left;
        let h = (w as f32 / aspect.max(0.1)).round().max(1.0) as i32;
        let _ = SetWindowPos(hwnd, None, r.right - w, r.bottom - h, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

const WMSZ_LEFT: u32 = 1;
const WMSZ_TOP: u32 = 3;
const WMSZ_TOPLEFT: u32 = 4;
const WMSZ_TOPRIGHT: u32 = 5;
const WMSZ_BOTTOM: u32 = 6;
const WMSZ_BOTTOMLEFT: u32 = 7;

/// Adjusts a rectangle being resized so it keeps `aspect` (width / height) and at least `min_w`
/// wide. The edge being dragged decides which side moves.
pub fn constrain_aspect(r: &mut RECT, edge: u32, aspect: f32, min_w: i32) {
    let (w, h) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
    let target_w = if edge == WMSZ_TOP || edge == WMSZ_BOTTOM { (h * aspect).round() } else { w }.max(min_w as f32);
    let (tw, th) = (target_w as i32, (target_w / aspect).round() as i32);
    if matches!(edge, WMSZ_LEFT | WMSZ_TOPLEFT | WMSZ_BOTTOMLEFT) {
        r.left = r.right - tw;
    } else {
        r.right = r.left + tw;
    }
    if matches!(edge, WMSZ_TOP | WMSZ_TOPLEFT | WMSZ_TOPRIGHT) {
        r.top = r.bottom - th;
    } else {
        r.bottom = r.top + th;
    }
}

/// Resize zone under a point of the borderless window (`x`, `y` relative to its top-left corner).
pub fn pip_hit(w: i32, h: i32, x: i32, y: i32, edge: i32, corner: i32) -> u32 {
    let (l, r, t, b) = (x < edge, x >= w - edge, y < edge, y >= h - edge);
    let (cl, cr, ct, cb) = (x < corner, x >= w - corner, y < corner, y >= h - corner);
    // A corner is a point within `corner` of two sides that is also within `edge` of one of them.
    if cl && ct && (l || t) {
        HTTOPLEFT
    } else if cr && ct && (r || t) {
        HTTOPRIGHT
    } else if cl && cb && (l || b) {
        HTBOTTOMLEFT
    } else if cr && cb && (r || b) {
        HTBOTTOMRIGHT
    } else if l {
        HTLEFT
    } else if r {
        HTRIGHT
    } else if t {
        HTTOP
    } else if b {
        HTBOTTOM
    } else {
        HTCLIENT
    }
}

/// System metric at the DPI of `hwnd` (drag threshold and similar).
pub fn metric(hwnd: HWND, index: windows::Win32::UI::WindowsAndMessaging::SYSTEM_METRICS_INDEX) -> i32 {
    // SAFETY: plain query.
    unsafe { GetSystemMetricsForDpi(index, dpi_of(hwnd)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_video_into_seventy_percent_of_the_screen() {
        // 4K work area, 1080p video: width-limited by height 2080*0.7/1080.
        let (w, h) = fit_client_size((1920, 1080), (3840, 2000), 0.7, (720, 405));
        assert_eq!((w, h), (2489, 1400));
        assert!((w as f32 / h as f32 - 16.0 / 9.0).abs() < 0.01);
        // Portrait video is limited by height.
        let (w, h) = fit_client_size((1080, 1920), (3840, 2000), 0.7, (720, 405));
        assert!(h <= 1400 && w < h);
    }

    fn rect(l: i32, t: i32, r: i32, b: i32) -> RECT {
        RECT { left: l, top: t, right: r, bottom: b }
    }

    #[test]
    fn scales_video_in_physical_pixels() {
        let min = (480, 270);
        assert_eq!(scaled_client_size((1920, 1080), 1.0, (2560, 1400), min), (1920, 1080));
        assert_eq!(scaled_client_size((1920, 1080), 0.5, (2560, 1400), min), (960, 540));
        assert_eq!(scaled_client_size((1920, 1080), 2.0, (4000, 2400), min), (3840, 2160));
        assert_eq!(scaled_client_size((640, 360), 0.5, (2560, 1400), min), min);
        assert_eq!(scaled_client_size((640, 480), 0.5, (2560, 1400), min), (480, 360));
    }

    #[test]
    fn scaled_video_fits_with_its_aspect_ratio() {
        let min = (480, 270);
        assert_eq!(scaled_client_size((3840, 2160), 1.0, (1920, 1040), min), (1849, 1040));
        assert_eq!(scaled_client_size((1920, 1080), 2.0, (1920, 1080), min), (1920, 1080));
        assert_eq!(scaled_client_size((1920, 1080), 2.0, (1700, 1040), min), (1700, 956));
        assert_eq!(scaled_client_size((640, 360), 0.5, (400, 250), min), (400, 225));
    }

    #[test]
    fn placement_preserves_the_center_unless_it_hits_a_work_area_edge() {
        let work = rect(-1000, 40, 0, 840);
        let outer = (400, 300);
        assert_eq!(place_around_center((-500, 440), outer, work), (-700, 290));
        assert_eq!(place_around_center((-950, 440), outer, work), (-1000, 290));
        assert_eq!(place_around_center((-50, 440), outer, work), (-400, 290));
        assert_eq!(place_around_center((-500, 80), outer, work), (-700, 40));
        assert_eq!(place_around_center((-500, 800), outer, work), (-700, 540));
        assert_eq!(place_around_center((-950, 800), outer, work), (-1000, 540));
    }

    #[test]
    fn pip_resize_keeps_the_aspect_ratio() {
        let aspect = 16.0 / 9.0;
        // Dragging the right edge: the height follows, the top-left corner stays.
        let mut r = rect(100, 100, 700, 300);
        constrain_aspect(&mut r, 2, aspect, 240);
        assert_eq!((r.left, r.top, r.right, r.bottom), (100, 100, 700, 438));
        // Dragging the top edge: the width follows from the new height.
        let mut r = rect(100, 100, 500, 500);
        constrain_aspect(&mut r, WMSZ_TOP, aspect, 240);
        assert_eq!((r.right - r.left, r.bottom), (711, 500));
        // Dragging the top-left corner anchors the bottom-right corner.
        let mut r = rect(50, 60, 500, 400);
        constrain_aspect(&mut r, WMSZ_TOPLEFT, aspect, 240);
        assert_eq!((r.right, r.bottom, r.right - r.left), (500, 400, 450));
        assert_eq!(r.bottom - r.top, 253);
        // Never narrower than the minimum.
        let mut r = rect(0, 0, 100, 60);
        constrain_aspect(&mut r, 8, aspect, 240);
        assert_eq!((r.right - r.left, r.bottom - r.top), (240, 135));
    }

    #[test]
    fn pip_edges_and_corners_are_hit() {
        let hit = |x, y| pip_hit(400, 225, x, y, 8, 16);
        assert_eq!(hit(200, 100), HTCLIENT);
        assert_eq!(hit(2, 100), HTLEFT);
        assert_eq!(hit(398, 100), HTRIGHT);
        assert_eq!(hit(200, 2), HTTOP);
        assert_eq!(hit(200, 223), HTBOTTOM);
        assert_eq!(hit(3, 3), HTTOPLEFT);
        assert_eq!(hit(12, 2), HTTOPLEFT);
        assert_eq!(hit(397, 222), HTBOTTOMRIGHT);
        assert_eq!(hit(12, 12), HTCLIENT);
        assert_eq!(pip_size(144, 16.0 / 9.0, 400.0), (600, 338));
    }

    #[test]
    fn small_screens_and_tiny_videos_respect_the_minimum() {
        let (w, h) = fit_client_size((160, 90), (3840, 2000), 0.7, (720, 405));
        assert!(w >= 720 && h >= 405);
        let (w, h) = fit_client_size((1920, 1080), (800, 500), 0.7, (720, 405));
        assert!(w <= 800 && h <= 500);
    }
}
