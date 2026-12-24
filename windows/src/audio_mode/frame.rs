//! Audio-only mode: the compact window frame, the panel that makes it taller and the remembered sizes.

use crate::theme;
use crate::window::{MAIN_STYLE, WindowState, normal, work_area};
use lanterna_core::common::audio_window::{
    content_height, fit_panel_height, fit_width, load_panel_height, load_width, panel_share, place,
};
use lanterna_core::controls::Rect;
use lanterna_core::media::profile::WindowLayout;
use lanterna_kit::window::dpi_of;
use lanterna_kit::window::outer_size_for_client;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetWindowLongPtrW, GetWindowRect, HTBORDER, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT,
    HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos, WINDOW_EX_STYLE,
    WMSZ_BOTTOM, WMSZ_BOTTOMLEFT, WMSZ_BOTTOMRIGHT, WS_MAXIMIZEBOX,
};

/// Audio resize rules apply to the framed window, including while its placement is restored.
pub(crate) static AUDIO_FRAMED: AtomicBool = AtomicBool::new(false);

/// Mirrors whether `WindowState::panel_height` is set, for the window procedure.
static AUDIO_PANEL: AtomicBool = AtomicBool::new(false);

/// Read only when the first audio file is classified, on the core listener thread.
pub fn load_audio_width(dir: &Path) -> Option<u32> {
    load_width(dir, theme::AUDIO_WINDOW_MIN_W)
}

pub fn load_audio_panel_height(dir: &Path) -> Option<u32> {
    load_panel_height(dir, theme::AUDIO_PANEL_MIN_H)
}

pub fn audio_framed() -> bool {
    AUDIO_FRAMED.load(Ordering::Relaxed)
}

pub fn audio_panel_open() -> bool {
    AUDIO_PANEL.load(Ordering::Relaxed)
}

/// Opens (`Some`, the wanted height) or closes the panel, without resizing the window.
pub fn set_panel(state: &mut WindowState, panel: Option<u32>) {
    state.panel_height = panel;
    AUDIO_PANEL.store(panel.is_some(), Ordering::Relaxed);
}

fn to_px(dpi: u32, dip: u32) -> i32 {
    (f64::from(dip) * f64::from(dpi) / 96.0).round() as i32
}

/// Outer size in pixels of the compact window `width` wide, with a panel `panel` tall under the
/// player (both in dip).
pub fn audio_outer_size(dpi: u32, width: u32, panel: Option<u32>) -> (i32, i32) {
    let client = (to_px(dpi, width), to_px(dpi, content_height(panel)));
    // The maximize box has no bearing on the frame thickness.
    outer_size_for_client(client, MAIN_STYLE, WINDOW_EX_STYLE(0), dpi).unwrap_or(client)
}

/// The tallest panel, in dip, a window on a work area `work_h` pixels high has room for.
pub fn panel_room(dpi: u32, work_h: i32) -> u32 {
    let closed = audio_outer_size(dpi, theme::AUDIO_WINDOW_MIN_W, None).1;
    let frame = closed - to_px(dpi, content_height(None));
    let content = f64::from((work_h - frame).max(0)) * 96.0 / f64::from(dpi);
    panel_share(content.floor() as u32)
}

/// The height the panel is given on such a work area: the wanted one, within the room there is.
fn fitted_panel(dpi: u32, work_h: i32, panel: Option<u32>) -> Option<u32> {
    panel.map(|wanted| {
        fit_panel_height(
            Some(wanted),
            theme::AUDIO_PANEL_DEFAULT_H,
            theme::AUDIO_PANEL_MIN_H,
            Some(panel_room(dpi, work_h)),
        )
    })
}

/// Outer height in pixels of the compact window on a work area `work_h` pixels high.
pub fn compact_height(dpi: u32, work_h: i32, panel: Option<u32>) -> i32 {
    let panel = fitted_panel(dpi, work_h, panel);
    audio_outer_size(dpi, theme::AUDIO_WINDOW_MIN_W, panel).1
}

/// Smallest outer size of the framed window and its largest height. Only the open panel lets the
/// height change.
pub fn track_sizes(dpi: u32, work_h: i32, panel_open: bool) -> ((i32, i32), i32) {
    let size = |panel| audio_outer_size(dpi, theme::AUDIO_WINDOW_MIN_W, panel);
    if !panel_open {
        let closed = size(None);
        return (closed, closed.1);
    }
    let room = panel_room(dpi, work_h);
    (
        size(Some(theme::AUDIO_PANEL_MIN_H.min(room))),
        size(Some(room)).1,
    )
}

/// The resize zone of the framed window for the one Windows found: the height is fixed, except at
/// the lower edge while the panel is open.
pub fn audio_hit(code: u32, panel_open: bool) -> u32 {
    match code {
        HTTOP => HTBORDER,
        HTTOPLEFT => HTLEFT,
        HTTOPRIGHT => HTRIGHT,
        HTBOTTOM if !panel_open => HTBORDER,
        HTBOTTOMLEFT if !panel_open => HTLEFT,
        HTBOTTOMRIGHT if !panel_open => HTRIGHT,
        _ => code,
    }
}

/// A double click on the lower edge would stretch the window to the height of the screen without a
/// size loop, so the panel height it leaves would be lost: the open window ignores it.
pub fn swallows_double_click(hit: u32, panel_open: bool) -> bool {
    panel_open && matches!(hit, HTBOTTOM | HTBOTTOMLEFT | HTBOTTOMRIGHT)
}

/// Where the compact window goes on a DPI change: the position and width Windows suggests and a
/// content `height` tall. The open window is put back inside the work area, unless the user is
/// moving it.
pub fn dpi_rect(suggested: Rect, height: i32, work: Rect, panel_open: bool, moving: bool) -> Rect {
    let size = (suggested.w, height as f32);
    if panel_open && !moving {
        place(suggested, size, work)
    } else {
        Rect::new(suggested.x, suggested.y, size.0, size.1)
    }
}

/// A move or resize of the window with the panel open.
#[derive(Debug, Clone, Copy)]
pub struct PanelDrag {
    /// Panel height in dip when it began.
    start: u32,
    /// The user took the lower edge or a lower corner.
    lower_edge: bool,
}

impl PanelDrag {
    pub fn new(start: u32) -> Self {
        Self {
            start,
            lower_edge: false,
        }
    }

    /// `edge` of a `WM_SIZING` message.
    pub fn sizing(&mut self, edge: u32) {
        self.lower_edge |= matches!(edge, WMSZ_BOTTOM | WMSZ_BOTTOMLEFT | WMSZ_BOTTOMRIGHT);
    }
}

/// The panel height to remember after `drag`, which left a content `content_h` dip tall; `None`
/// when the user did not change it.
pub fn dragged_panel(drag: PanelDrag, content_h: u32) -> Option<u32> {
    let height = panel_share(content_h);
    (drag.lower_edge && height != drag.start).then_some(height)
}

/// Where the compact window goes from `current`: the wanted sizes fitted to the work area, the top
/// left corner kept unless the window would leave it. Screen pixels.
pub fn compact_rect(
    dpi: u32,
    current: Rect,
    work: Rect,
    width: Option<u32>,
    panel: Option<u32>,
) -> Rect {
    let (work_w, work_h) = (work.w as i32, work.h as i32);
    let (min, _) = audio_outer_size(dpi, theme::AUDIO_WINDOW_MIN_W, None);
    // Limit the request before computing the framed size, including for hand-edited settings.
    let max_dip = ((work_w.max(0) as f64 * 96.0) / f64::from(dpi)).ceil() as u32;
    let width = fit_width(
        width,
        theme::AUDIO_WINDOW_DEFAULT_W,
        theme::AUDIO_WINDOW_MIN_W,
        Some(max_dip),
    );
    let (w, h) = audio_outer_size(dpi, width, fitted_panel(dpi, work_h, panel));
    let w = w.min(work_w.max(min));
    place(current, (w as f32, h as f32), work)
}

pub fn set_layout(hwnd: HWND, state: &mut WindowState, layout: WindowLayout) {
    let on = layout == WindowLayout::Compact;
    state.layout = layout;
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
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED
                    | SWP_NOMOVE
                    | SWP_NOSIZE
                    | SWP_NOZORDER
                    | SWP_NOACTIVATE
                    | SWP_NOOWNERZORDER,
            );
        }
    }
}

/// Screen pixels as core places the window with: whole numbers, exact in `f32`.
pub(crate) fn rect(r: RECT) -> Rect {
    Rect::new(
        r.left as f32,
        r.top as f32,
        (r.right - r.left) as f32,
        (r.bottom - r.top) as f32,
    )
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
        let to = compact_rect(
            dpi_of(hwnd),
            rect(r),
            rect(work_area(&r)),
            state.audio_width,
            state.panel_height,
        );
        let _ = SetWindowPos(
            hwnd,
            None,
            to.x as i32,
            to.y as i32,
            to.w as i32,
            to.h as i32,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }
}
