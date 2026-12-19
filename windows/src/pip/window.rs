//! Picture-in-picture window: compact frame, aspect-locked resizing and edge hit testing.

use crate::theme;
use crate::window::{WindowState, is_topmost};
use lanterna_core::common::window_geometry::{self, PipLimits, Precision, Rect};
use lanterna_kit::window::{dpi_of, monitor_info, set_dwm_i32};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetWindowLongPtrW, GetWindowPlacement, GetWindowRect, HTBOTTOM, HTBOTTOMLEFT,
    HTBOTTOMRIGHT, HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, HWND_NOTOPMOST,
    HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
    SWP_NOZORDER, SetWindowLongPtrW, SetWindowPlacement, SetWindowPos, WINDOWPLACEMENT,
    WS_CLIPCHILDREN, WS_POPUP, WS_THICKFRAME, WS_VISIBLE,
};

/// The window as it was before Picture-in-Picture.
pub(crate) struct PipSaved {
    pub(crate) style: isize,
    pub(crate) place: WINDOWPLACEMENT,
    pub(crate) topmost: bool,
}

/// Mirrors `WindowState::is_pip` for the window procedure, which must answer `WM_NCCALCSIZE`
/// and `WM_GETMINMAXINFO` without touching the application state.
static PIP_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Width / height the Picture-in-Picture window keeps while it is resized (`f32` bits).
static PIP_ASPECT: AtomicU32 = AtomicU32::new(0);

pub fn pip_active() -> bool {
    PIP_ACTIVE.load(Ordering::Relaxed)
}

pub fn pip_aspect() -> f32 {
    window_geometry::pip_aspect(f64::from(f32::from_bits(
        PIP_ASPECT.load(Ordering::Relaxed),
    ))) as f32
}

fn set_pip_aspect(aspect: f32) {
    PIP_ASPECT.store(
        (window_geometry::pip_aspect(f64::from(aspect)) as f32).to_bits(),
        Ordering::Relaxed,
    );
}

const DWMWA_WINDOW_CORNER_PREFERENCE: i32 = 33;

const DWMWCP_DEFAULT: i32 = 0;

const DWMWCP_ROUND: i32 = 2;

fn set_corner_preference(hwnd: HWND, preference: i32) {
    set_dwm_i32(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, preference);
}

/// Largest share of the monitor's work area height a tall (portrait) compact window takes.
const PIP_MAX_SCREEN_H: f64 = 0.8;

/// Outer size in pixels of the compact window for a video of `aspect` (width / height), at most
/// `max_h` tall.
pub fn pip_size(dpi: u32, aspect: f32, width_dip: f32, max_h: Option<i32>) -> (i32, i32) {
    let w = (width_dip * dpi as f32 / 96.0).round();
    fit_height(f64::from(w), aspect, max_h)
}

/// Size of the compact window `width` pixels wide for a video of `aspect` (the shared rule of
/// `window_geometry::pip_aspect`), narrowed when the height would pass `max_h`.
fn fit_height(width: f64, aspect: f32, max_h: Option<i32>) -> (i32, i32) {
    let limits = PipLimits {
        precision: Precision::F32,
        min_width: 0.0,
        min_height: 1.0,
        max_height: max_h.map(f64::from),
    };
    let (w, h) = window_geometry::pip_size(width, f64::from(aspect), &limits);
    (w as i32, h as i32)
}

/// The tallest compact window on the monitor `hwnd` is on.
fn max_pip_height(hwnd: HWND) -> i32 {
    // SAFETY: plain monitor lookup.
    let mon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let work = monitor_info(mon).unwrap_or_default().rcWork;
    (f64::from(work.bottom - work.top) * PIP_MAX_SCREEN_H) as i32
}

/// Top left corner of a `size` window whose bottom right corner is `margin` inside that of `area`.
fn corner_origin(area: RECT, size: (i32, i32), margin: i32) -> (i32, i32) {
    let area = Rect::new(
        f64::from(area.left),
        f64::from(area.top),
        f64::from(area.right),
        f64::from(area.bottom),
    );
    let (x, y) = window_geometry::bottom_right_origin(
        &area,
        (f64::from(size.0), f64::from(size.1)),
        f64::from(margin),
    );
    (x as i32, y as i32)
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
        let mut place = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        let _ = GetWindowPlacement(hwnd, &mut place);
        state.pip = Some(PipSaved {
            style: GetWindowLongPtrW(hwnd, GWL_STYLE),
            place,
            topmost: is_topmost(hwnd),
        });
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let work = monitor_info(mon).unwrap_or_default().rcWork;
        set_pip_aspect(aspect);
        PIP_ACTIVE.store(true, Ordering::Relaxed);
        let (w, h) = pip_size(dpi, aspect, theme::PIP_W, Some(max_pip_height(hwnd)));
        let margin = (theme::PIP_MARGIN * dpi as f32 / 96.0).round() as i32;
        let (x, y) = corner_origin(work, (w, h), margin);
        SetWindowLongPtrW(
            hwnd,
            GWL_STYLE,
            (WS_POPUP | WS_THICKFRAME | WS_VISIBLE | WS_CLIPCHILDREN).0 as isize,
        );
        set_corner_preference(hwnd, DWMWCP_ROUND);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            w,
            h,
            SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }
}

/// Returns to the window as it was before [`enter_pip`].
pub fn leave_pip(hwnd: HWND, state: &mut WindowState) {
    let Some(saved) = state.pip.take() else {
        return;
    };
    PIP_ACTIVE.store(false, Ordering::Relaxed);
    // SAFETY: standard window style/placement manipulation on our own window.
    unsafe {
        set_corner_preference(hwnd, DWMWCP_DEFAULT);
        SetWindowLongPtrW(hwnd, GWL_STYLE, saved.style);
        let _ = SetWindowPlacement(hwnd, &saved.place);
        let _ = SetWindowPos(
            hwnd,
            Some(if saved.topmost {
                HWND_TOPMOST
            } else {
                HWND_NOTOPMOST
            }),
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
        let (w, h) = fit_height(
            f64::from(r.right - r.left),
            aspect,
            Some(max_pip_height(hwnd)),
        );
        let (x, y) = corner_origin(r, (w, h), 0);
        let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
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
    let target_w = if edge == WMSZ_TOP || edge == WMSZ_BOTTOM {
        (h * aspect).round()
    } else {
        w
    }
    .max(min_w as f32);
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

#[cfg(test)]
mod tests;
