//! Window procedures and the helpers they share.

use super::{CONTROL_EVENT, TIMER, WORK_EVENT};
use windows::Win32::UI::WindowsAndMessaging::*;
use super::accessibility;
use super::ui::Ui;
use super::STYLE;
use super::EX_STYLE;
use std::cell::RefCell;
use lanterna_kit::window::{client_size, dpi_of};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MonitorFromRect, MONITORINFO, PAINTSTRUCT};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};
use super::super::view::{HEIGHT, Item, WIDTH};

pub(crate) fn pixels(item: &Item, scale: f32) -> [i32; 4] {
    let r = item.rect;
    let px = |dip: f32| (dip * scale).round() as i32;
    [
        px(r.x),
        px(r.y),
        px(r.right()) - px(r.x),
        px(r.bottom()) - px(r.y),
    ]
}

/// The factor that shrinks the whole layout when the page, at the scale of the monitor, would not
/// fit in its work area. `non_client` is the size of the frame around a zero-sized client area.
pub(crate) fn fit_factor(dpi: u32, work: (i32, i32), non_client: (i32, i32)) -> f32 {
    let scale = dpi as f32 / 96.0;
    let wide = (work.0 - non_client.0) as f32 / (WIDTH * scale);
    let high = (work.1 - non_client.1) as f32 / (HEIGHT * scale);
    wide.min(high).clamp(0.25, 1.0)
}

/// The outer size of the frame for the page at `dpi`, and the fit factor that makes it fit `work`.
pub(crate) fn frame_size(dpi: u32, work: (i32, i32)) -> windows::core::Result<((i32, i32), f32)> {
    let mut frame = RECT::default();
    unsafe { AdjustWindowRectExForDpi(&mut frame, STYLE, false, EX_STYLE, dpi)? };
    let non_client = (frame.right - frame.left, frame.bottom - frame.top);
    let fit = fit_factor(dpi, work, non_client);
    let scale = dpi as f32 / 96.0 * fit;
    Ok((
        (
            non_client.0 + (WIDTH * scale).round() as i32,
            non_client.1 + (HEIGHT * scale).round() as i32,
        ),
        fit,
    ))
}

pub(crate) fn work_size(monitor: windows::Win32::Graphics::Gdi::HMONITOR) -> Option<RECT> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetMonitorInfoW(monitor, &mut info) }
        .as_bool()
        .then_some(info.rcWork)
}

pub(crate) fn client_dips(hwnd: HWND) -> ((f32, f32), f32) {
    let scale = dpi_of(hwnd) as f32 / 96.0 * FIT.get();
    let (w, h) = client_size(hwnd);
    ((w as f32 / scale, h as f32 / scale), scale)
}

fn track_mouse(hwnd: HWND) {
    let mut track = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    let _ = unsafe { TrackMouseEvent(&mut track) };
}

pub(crate) unsafe extern "system" fn child_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    parent: usize,
) -> LRESULT {
    if msg == WM_GETOBJECT
        && let Some(result) = accessibility::answer(hwnd, wp, lp)
    {
        return result;
    }
    if msg == WM_MOUSEMOVE {
        track_mouse(hwnd);
    } else if msg == WM_NCDESTROY {
        accessibility::disconnect(hwnd);
        let _ = unsafe { RemoveWindowSubclass(hwnd, Some(child_proc), id) };
    }
    let value = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
    if matches!(
        msg,
        WM_MOUSEMOVE
            | WM_MOUSELEAVE
            | WM_LBUTTONDOWN
            | WM_LBUTTONUP
            | WM_CAPTURECHANGED
            | WM_SETFOCUS
            | WM_KILLFOCUS
            | WM_KEYDOWN
            | WM_KEYUP
    ) {
        let _ = unsafe {
            PostMessageW(
                Some(HWND(parent as *mut _)),
                CONTROL_EVENT,
                WPARAM(msg as usize),
                LPARAM(0),
            )
        };
    }
    value
}

thread_local! {
    /// How much the layout is shrunk so that it fits the work area of the monitor.
    pub(crate) static FIT: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) };
    pub(crate) static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
}

pub(crate) fn with_ui<T>(f: impl FnOnce(&mut Ui) -> T) -> Option<T> {
    UI.with(|cell| {
        cell.try_borrow_mut()
            .ok()
            .and_then(|mut slot| slot.as_mut().map(f))
    })
}

pub(crate) fn dispatch(f: impl FnOnce(&mut Ui) -> windows::core::Result<()>) {
    let changes = with_ui(|ui| {
        if !ui.closed
            && let Err(error) = f(ui)
        {
            ui.fatal = Some(error);
            // The worker keeps posting to this window until it ends, so the window stays until the
            // completion arrives (a cancellation is refused once the file swap began).
            match &ui.job {
                Some(job) => {
                    job.request_cancel();
                }
                None => {
                    let _ = ui.destroy();
                }
            }
        }
        std::mem::take(&mut ui.pending)
    });
    for change in changes.unwrap_or_default() {
        accessibility::raise(change);
    }
}

pub(crate) unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            unsafe {
                BeginPaint(hwnd, &mut paint);
                let _ = EndPaint(hwnd, &paint);
            }
            dispatch(Ui::paint);
        }
        WM_SIZE if wp.0 != SIZE_MINIMIZED as usize => dispatch(|ui| ui.build_scene(false)),
        WM_DPICHANGED => {
            // The suggested frame preserves the client area in DIPs on the new monitor.
            let rect = unsafe { &*(lp.0 as *const RECT) };
            let dpi = (wp.0 & 0xffff) as u32;
            let work = work_size(unsafe { MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST) });
            let (mut x, mut y, mut w, mut h) = (
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
            );
            if let Some(work) = work
                && let Ok(((fw, fh), fit)) =
                    frame_size(dpi, (work.right - work.left, work.bottom - work.top))
            {
                // Keep the page inside the work area of the new monitor, shrunk when it must be.
                FIT.set(fit);
                (w, h) = (fw, fh);
                x = x.clamp(work.left, (work.right - w).max(work.left));
                y = y.clamp(work.top, (work.bottom - h).max(work.top));
            }
            let _ = unsafe {
                SetWindowPos(hwnd, None, x, y, w, h, SWP_NOACTIVATE | SWP_NOZORDER)
            };
            dispatch(|ui| ui.build_scene(false));
        }
        WM_ACTIVATE => {
            let inactive = (wp.0 & 0xffff) as u32 == WA_INACTIVE;
            // The default handler gives the focus to the frame, so the child comes after it.
            let value = if inactive {
                LRESULT(0)
            } else {
                unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
            };
            dispatch(|ui| {
                if inactive {
                    let focus = unsafe { GetFocus() };
                    ui.last_focus = ui.children.iter().find(|child| child.hwnd == focus).map(|child| child.hwnd);
                } else {
                    // Windows would give the focus to the frame itself, which has no keyboard actions.
                    match ui.last_focus.take() {
                        Some(hwnd) if ui.children.iter().any(|child| child.hwnd == hwnd) => {
                            let _ = unsafe { SetFocus(Some(hwnd)) };
                        }
                        _ => ui.focus_page(),
                    }
                }
                ui.paint()
            });
            return if inactive {
                unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
            } else {
                value
            };
        }
        WM_CLOSE => dispatch(Ui::close),
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        WM_COMMAND if lp.0 != 0 && (wp.0 >> 16) as u32 == BN_CLICKED => {
            dispatch(|ui| {
                let target = HWND(lp.0 as *mut _);
                let id = ui
                    .children
                    .iter()
                    .find(|child| child.hwnd == target)
                    .map(|child| child.item.id);
                id.map_or(Ok(()), |id| ui.activate(id))
            });
        }
        WM_SETTINGCHANGE => dispatch(|ui| {
            ui.set_animation();
            ui.paint()
        }),
        WM_TIMER if wp.0 == TIMER => dispatch(Ui::paint),
        WORK_EVENT => dispatch(Ui::work_event),
        CONTROL_EVENT => dispatch(|ui| {
            if wp.0 == WM_LBUTTONDOWN as usize {
                ui.keyboard_focus = false;
            }
            ui.paint()
        }),
        WM_MOUSEMOVE => {
            track_mouse(hwnd);
            dispatch(Ui::paint);
        }
        WM_MOUSELEAVE => dispatch(Ui::paint),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}
