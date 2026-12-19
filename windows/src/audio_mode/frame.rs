//! Audio-only mode: the compact window frame and the remembered width.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use lanterna_kit::window::dpi_of;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, GetWindowRect, GWL_STYLE, SetWindowLongPtrW, SetWindowPos, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, WINDOW_EX_STYLE, WS_MAXIMIZEBOX};
use crate::theme;
use crate::window::{MAIN_STYLE, WindowState, normal, work_area};

/// Audio resize rules apply to the framed window, including while its placement is restored.
pub(crate) static AUDIO_FRAMED: AtomicBool = AtomicBool::new(false);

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
