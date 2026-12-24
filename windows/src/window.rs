//! Top-level window and video container: creation, dark frame, DPI, geometry, fullscreen.

mod geometry;

pub mod wndproc;

use std::sync::atomic::Ordering;

use lanterna_core::WindowGeometry;
use lanterna_core::common::window_geometry::{
    self, DeviceSnap, ModeMemory, Rect, RestorePolicy, Visibility, WholePixels, WindowMode,
};
use lanterna_core::media::profile::WindowLayout;
use lanterna_core::settings::WindowSize;
use lanterna_kit::window::{monitor_info, outer_size_for_client, top_level_class};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BLACK_BRUSH, EnumDisplayMonitors, GetStockObject, HBRUSH, HDC, HMONITOR,
    MONITOR_DEFAULTTONEAREST, MonitorFromRect, MonitorFromWindow,
};
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_DBLCLKS, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, GWL_EXSTYLE, GWL_STYLE,
    GetWindowLongPtrW, GetWindowPlacement, GetWindowRect, HWND_NOTOPMOST, HWND_TOP, HWND_TOPMOST,
    IDC_ARROW, IsIconic, IsZoomed, LoadCursorW, RegisterClassExW, SW_SHOWMAXIMIZED,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER,
    SetWindowLongPtrW, SetWindowPlacement, SetWindowPos, WINDOW_EX_STYLE, WINDOWPLACEMENT,
    WNDCLASSEXW, WNDPROC, WPF_RESTORETOMAXIMIZED, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS,
    WS_DISABLED, WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW, WS_POPUP, WS_VISIBLE,
};
use windows::core::{PCWSTR, w};

pub use lanterna_kit::window::{client_size, dpi_of, style_frame};

use crate::audio_mode::frame::{AUDIO_FRAMED, fit_to_audio};
use crate::pip::window::PipSaved;
use crate::platform::util::wide;
use crate::theme;

const MAIN_CLASS: PCWSTR = w!("LanternaMain");
const VIDEO_CLASS: PCWSTR = w!("LanternaVideo");

/// Fullscreen and "has the user shaped the window" bookkeeping.
pub struct WindowState {
    pub fullscreen: bool,
    /// The layout the window is in: set by `set_layout` when the window changes, which is after the profile of the
    /// file changes.
    pub layout: WindowLayout,
    pub audio_width: Option<u32>,
    /// The panel under the compact player is open when `Some`: the height wanted for it, in dip,
    /// whatever the screen has room for. Written by `audio_mode::frame::set_panel`.
    pub panel_height: Option<u32>,
    /// The panel height to open with and to save: read from its file or dragged by the user.
    pub panel_remembered: Option<u32>,
    pub audio_size_pending: bool,
    pub(crate) saved_style: isize,
    saved_place: WINDOWPLACEMENT,
    /// The user moved, resized, maximised or restored geometry: skip the Custom mode auto-fit.
    pub user_shaped: bool,
    /// What to restore when leaving Picture-in-Picture; `Some` while the compact window is active.
    pub(crate) pip: Option<PipSaved>,
}

impl WindowState {
    pub fn new(user_shaped: bool) -> WindowState {
        WindowState {
            fullscreen: false,
            layout: WindowLayout::Full,
            audio_width: None,
            panel_height: None,
            panel_remembered: None,
            audio_size_pending: false,
            saved_style: 0,
            saved_place: WINDOWPLACEMENT::default(),
            user_shaped,
            pip: None,
        }
    }

    pub fn is_pip(&self) -> bool {
        self.pip.is_some()
    }

    /// The window is the small one of the compact layout (its frame, size and drawing).
    pub fn is_compact(&self) -> bool {
        self.layout == WindowLayout::Compact
    }

    /// The compact player is on screen at its own size, not full screen nor waiting to take it.
    pub fn is_compact_framed(&self) -> bool {
        self.is_compact() && !self.fullscreen && !self.audio_size_pending
    }
}

/// Registers the window classes. Both paint black so no frame is ever white.
pub fn register_classes(hinst: HINSTANCE, main_proc: WNDPROC) -> windows::core::Result<()> {
    // SAFETY: class structures are fully initialised and the stock objects are never freed.
    unsafe {
        let black = HBRUSH(GetStockObject(BLACK_BRUSH).0);
        let arrow = LoadCursorW(None, IDC_ARROW)?;
        let main = top_level_class(hinst, MAIN_CLASS, main_proc, CS_DBLCLKS, arrow);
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

pub(crate) const MAIN_STYLE: windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE =
    windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(
        WS_OVERLAPPEDWINDOW.0 | WS_CLIPCHILDREN.0,
    );

pub fn normal(hwnd: HWND) -> bool {
    // SAFETY: plain queries.
    unsafe { !IsIconic(hwnd).as_bool() && !IsZoomed(hwnd).as_bool() }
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
pub(crate) fn work_area(rect: &RECT) -> RECT {
    // SAFETY: plain monitor lookup.
    let mon = unsafe { MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST) };
    monitor_info(mon).unwrap_or_default().rcWork
}

/// Work area of the monitor `hwnd` is on. A minimised window has its rectangle off every screen;
/// its monitor is still the one it comes back to.
pub(crate) fn window_work_area(hwnd: HWND) -> RECT {
    // SAFETY: plain monitor lookup.
    let mon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    monitor_info(mon).unwrap_or_default().rcWork
}

/// Work areas of all connected monitors.
fn monitor_work_areas() -> Vec<Rect> {
    unsafe extern "system" fn collect(
        monitor: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        data: LPARAM,
    ) -> windows::core::BOOL {
        // SAFETY: `data` is the vector passed below, alive for the whole enumeration.
        let areas = unsafe { &mut *(data.0 as *mut Vec<Rect>) };
        if let Some(info) = monitor_info(monitor) {
            areas.push(core_rect(info.rcWork));
        }
        true.into()
    }
    let mut areas: Vec<Rect> = Vec::new();
    // SAFETY: the callback only runs during the call and the pointer outlives it.
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut areas as *mut Vec<Rect> as isize),
        )
    };
    areas
}

/// Where to open: the saved geometry when it is still on a monitor, otherwise a default size.
pub fn initial_placement(saved: Option<&WindowGeometry>, dpi: u32) -> Placement {
    let scale = dpi as f32 / 96.0;
    if let Some(g) = saved {
        let rect = RECT {
            left: g.x,
            top: g.y,
            right: g.x + g.width as i32,
            bottom: g.y + g.height as i32,
        };
        // The saved window is used again when at least half of it is on one monitor (the work areas,
        // as the macOS rule does with the visible frames).
        let screens = monitor_work_areas();
        let work = work_area(&rect);
        let policy = RestorePolicy {
            min_size: (200, 150),
            max_size: None,
            visibility: Visibility::HalfOnOneScreen,
            fit_into: Some((work.right - work.left, work.bottom - work.top)),
        };
        if let Some(r) = window_geometry::restore_geometry(g, &screens, &policy) {
            return Placement {
                pos: Some((g.x, g.y)),
                size: (r.width as i32, r.height as i32),
                maximized: g.maximized,
            };
        }
    }
    let client = (
        (theme::DEFAULT_CLIENT_W as f32 * scale) as i32,
        (theme::DEFAULT_CLIENT_H as f32 * scale) as i32,
    );
    let size = outer_size_for_client(client, MAIN_STYLE, WINDOW_EX_STYLE(0), dpi).unwrap_or(client);
    Placement {
        pos: None,
        size,
        maximized: false,
    }
}

/// Creates the (hidden) main window and its disabled video container child.
pub fn create_windows(hinst: HINSTANCE, p: &Placement) -> windows::core::Result<(HWND, HWND)> {
    let title = wide(crate::strings::app_name());
    // SAFETY: classes are registered; all pointers outlive the calls.
    unsafe {
        let (x, y) = p.pos.unwrap_or((CW_USEDEFAULT, CW_USEDEFAULT));
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            MAIN_CLASS,
            PCWSTR(title.as_ptr()),
            MAIN_STYLE,
            x,
            y,
            p.size.0,
            p.size.1,
            None,
            None,
            Some(hinst),
            None,
        )?;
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

/// Smallest outer window size for the minimum client size at `dpi`.
pub fn min_outer_size(dpi: u32) -> (i32, i32) {
    let s = dpi as f32 / 96.0;
    let client = (
        (theme::MIN_CLIENT_W as f32 * s) as i32,
        (theme::MIN_CLIENT_H as f32 * s) as i32,
    );
    outer_size_for_client(client, MAIN_STYLE, WINDOW_EX_STYLE(0), dpi).unwrap_or(client)
}

/// Scales video pixels to client pixels, subject to the minimum size and available work area.
pub fn scaled_client_size(
    video: (u32, u32),
    scale: f64,
    available: (i32, i32),
    min: (i32, i32),
) -> (i32, i32) {
    let (w, h) = window_geometry::scaled_size(
        (f64::from(video.0), f64::from(video.1)),
        scale,
        (f64::from(available.0), f64::from(available.1)),
        (f64::from(min.0), f64::from(min.1)),
        DeviceSnap::None,
    );
    (w as i32, h as i32)
}

fn core_rect(r: RECT) -> Rect {
    Rect::new(
        f64::from(r.left),
        f64::from(r.top),
        f64::from(r.right),
        f64::from(r.bottom),
    )
}

/// Places an outer window around a centre while keeping it inside the work area.
pub fn place_around_center(center: (i32, i32), outer: (i32, i32), work: RECT) -> (i32, i32) {
    let (x, y) = window_geometry::place_around_center(
        (f64::from(center.0), f64::from(center.1)),
        (f64::from(outer.0), f64::from(outer.1)),
        &core_rect(work),
        WholePixels::Truncate,
    );
    (x as i32, y as i32)
}

/// Resizes the normal window for a video, using the work area of its current monitor.
pub fn fit_to_video(hwnd: HWND, video: (u32, u32), mode: WindowSize, center_on_monitor: bool) {
    let dpi = dpi_of(hwnd);
    // SAFETY: plain Win32 queries with valid pointers.
    unsafe {
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let Some(mi) = monitor_info(mon) else { return };
        let work = mi.rcWork;
        let (fw, fh) =
            outer_size_for_client((0, 0), MAIN_STYLE, WINDOW_EX_STYLE(0), dpi).unwrap_or_default();
        let avail = ((work.right - work.left) - fw, (work.bottom - work.top) - fh);
        let min = (
            (theme::MIN_CLIENT_W as f32 * dpi as f32 / 96.0) as i32,
            (theme::MIN_CLIENT_H as f32 * dpi as f32 / 96.0) as i32,
        );
        let scale = window_geometry::physical_scale(mode);
        let (cw, ch) = match scale {
            Some(scale) => scaled_client_size(video, scale, avail, min),
            None => window_geometry::fit_fraction_size(video, avail, theme::FIT_FRACTION, min),
        };
        let (ow, oh) = (cw + fw, ch + fh);
        let (x, y) = if center_on_monitor || mode == WindowSize::Custom {
            let (x, y) = window_geometry::centered_origin(
                &core_rect(work),
                (f64::from(ow), f64::from(oh)),
                WholePixels::Truncate,
            );
            (x as i32, y as i32)
        } else {
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r).is_err() {
                return;
            }
            let center = (
                r.left + (r.right - r.left) / 2,
                r.top + (r.bottom - r.top) / 2,
            );
            place_around_center(center, (ow, oh), work)
        };
        let _ = SetWindowPos(
            hwnd,
            None,
            x,
            y,
            ow,
            oh,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }
}

/// The normal (restored) rectangle of a window placement, in screen pixels.
fn placement_geometry(wp: &WINDOWPLACEMENT) -> Option<WindowGeometry> {
    let normal = wp.rcNormalPosition;
    // rcNormalPosition is relative to the work area for windows with a taskbar button.
    // SAFETY: plain monitor lookup.
    let mon = unsafe { MonitorFromRect(&normal, MONITOR_DEFAULTTONEAREST) };
    let mi = monitor_info(mon).unwrap_or_default();
    let (dx, dy) = (
        mi.rcWork.left - mi.rcMonitor.left,
        mi.rcWork.top - mi.rcMonitor.top,
    );
    let maximized =
        wp.showCmd == SW_SHOWMAXIMIZED.0 as u32 || (wp.flags.0 & WPF_RESTORETOMAXIMIZED.0) != 0;
    let (w, h) = (normal.right - normal.left, normal.bottom - normal.top);
    if w <= 0 || h <= 0 {
        return None;
    }
    Some(WindowGeometry {
        x: normal.left + dx,
        y: normal.top + dy,
        width: w as u32,
        height: h as u32,
        maximized,
    })
}

/// Position and size to remember: the normal (restored) rectangle, in screen pixels. Picture-in-Picture
/// and full screen give back the placement saved when they began (the shared order of
/// `window_geometry::remember_geometry`; the audio window is left to the caller, which does not save then).
pub fn capture_geometry(hwnd: HWND, state: &WindowState) -> Option<WindowGeometry> {
    let mut wp = WINDOWPLACEMENT {
        length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    // SAFETY: valid out pointer.
    let current = unsafe { GetWindowPlacement(hwnd, &mut wp) }
        .is_ok()
        .then(|| placement_geometry(&wp))
        .flatten();
    let mut active = Vec::new();
    if state.fullscreen {
        // The placement of a fullscreen window was saved when entering.
        active.push(ModeMemory {
            mode: WindowMode::Fullscreen,
            before: placement_geometry(&state.saved_place),
        });
    }
    if let Some(p) = &state.pip {
        active.push(ModeMemory {
            mode: WindowMode::Pip,
            before: placement_geometry(&p.place),
        });
    }
    window_geometry::remember_geometry(&active, current)
}

/// Switches between fullscreen (borderless, covering the monitor) and the previous placement.
pub fn toggle_fullscreen(hwnd: HWND, state: &mut WindowState) {
    // SAFETY: standard window style/placement manipulation on our own window.
    unsafe {
        if !state.fullscreen {
            if state.is_compact() {
                AUDIO_FRAMED.store(false, Ordering::Relaxed);
            }
            state.saved_place.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
            let _ = GetWindowPlacement(hwnd, &mut state.saved_place);
            state.saved_style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let r = monitor_info(mon).unwrap_or_default().rcMonitor;
            SetWindowLongPtrW(
                hwnd,
                GWL_STYLE,
                (WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN).0 as isize,
            );
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOP),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_FRAMECHANGED | SWP_NOOWNERZORDER,
            );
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
            if state.is_compact() {
                AUDIO_FRAMED.store(true, Ordering::Relaxed);
                state.audio_size_pending = true;
                fit_to_audio(hwnd, state);
            }
        }
        if !state.is_compact() {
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

/// System metric at the DPI of `hwnd` (drag threshold and similar).
pub fn metric(
    hwnd: HWND,
    index: windows::Win32::UI::WindowsAndMessaging::SYSTEM_METRICS_INDEX,
) -> i32 {
    // SAFETY: plain query.
    unsafe { GetSystemMetricsForDpi(index, dpi_of(hwnd)) }
}

#[cfg(test)]
mod tests;
