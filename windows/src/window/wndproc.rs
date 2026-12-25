//! Window procedure of the main window: translates Win32 messages into [`App`] calls.
//!
//! Handlers never hold `&mut App` across a call that can send messages to this window; messages
//! that arrive while the state is borrowed are either deferred (size changes) or answered by the
//! default procedure.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use lanterna_core::panels::photo_edit::PictureCursor;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BLACK_BRUSH, FillRect, GetStockObject, HBRUSH, HDC, ScreenToClient,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_RETURN, VK_SNAPSHOT};
use windows::Win32::UI::Shell::{DragFinish, DragQueryPoint, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, GetClientRect, GetWindowRect, HTCAPTION, HTCLIENT, IDC_ARROW,
    IDC_CROSS, IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, LoadCursorW,
    MINMAXINFO, MNC_CLOSE, PBT_APMRESUMEAUTOMATIC, PostMessageW, PostQuitMessage, SC_KEYMENU,
    SC_MAXIMIZE, SIZE_MINIMIZED, SWP_NOACTIVATE, SWP_NOZORDER, SendMessageW, SetCursor,
    SetWindowPos, WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_COMMAND, WM_CONTEXTMENU, WM_COPYDATA,
    WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_DROPFILES, WM_ENDSESSION, WM_ENTERSIZEMOVE,
    WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_GESTURE, WM_GETMINMAXINFO, WM_GETOBJECT, WM_KEYDOWN,
    WM_KEYUP, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
    WM_MENUCHAR, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCALCSIZE, WM_NCHITTEST, WM_NCLBUTTONDBLCLK,
    WM_NCLBUTTONDOWN, WM_POWERBROADCAST, WM_QUERYENDSESSION, WM_SETCURSOR, WM_SIZE, WM_SIZING,
    WM_SYSCHAR, WM_SYSCOMMAND, WM_SYSKEYDOWN, WM_TIMER,
};
use windows::core::PCWSTR;

use crate::a11y::uia;
use crate::app::single;
use crate::app::{
    self, DEFER_CLOSE, DEFER_CONVERT, DEFER_CONVERT_CLOSE, DEFER_CONVERT_STAY, DEFER_CORE,
    DEFER_EXTERNAL, DEFER_MODEL, DEFER_SIZE, TIMER_ANIM, TIMER_BAR_TOOLTIP, TIMER_CAST_RECAST,
    TIMER_CAST_SEARCH, TIMER_CAST_TICK, TIMER_CLICK, TIMER_CONVERT, TIMER_EDIT_FOLLOW,
    TIMER_EDIT_KEYS, TIMER_EDIT_TIP, TIMER_IDLE, TIMER_INTEGRATE, TIMER_MEASURE,
    TIMER_MEASURE_LIMIT, TIMER_OSD, TIMER_REBUILD, TIMER_REMOTE, TIMER_SERIES, TIMER_STATISTICS,
    TIMER_THUMB, TIMER_TRANSCRIPT, TIMER_TRANSCRIPT_TIP, TIMER_UPDATE, TIMER_VOLUME_COLLAPSE,
    TIMER_WORKING, Unavailable, WM_CONVERT, WM_CONVERT_CLOSE, WM_CONVERT_DROP, WM_EXTERNAL_REQUEST,
    WM_FILE_PICKED, WM_MENU_REQUEST, WM_MODEL, WM_RECENT_THUMBS, WM_THUMB, with_app,
};
use crate::media_session::smtc::{self, WM_SMTC, WM_SMTC_THUMBNAIL};
use crate::menus::menu;
use crate::panels::convert::drop_target;
use crate::platform::taskbar;
use crate::platform::util::{hiword, loword, point_of, wheel_delta};
use crate::theme;
use crate::video::engine::WM_CORE;
use crate::window;

/// `THBN_CLICKED`: a taskbar thumbnail toolbar button was pressed (high word of `WM_COMMAND`'s `wParam`).
const THBN_CLICKED: u32 = 0x1800;

/// `WM_MOUSELEAVE` (not exported by the enabled feature set).
const WM_MOUSELEAVE: u32 = 0x02A3;

/// True while the pointer is hidden after idling; `WM_SETCURSOR` consults it without touching `App`.
static CURSOR_HIDDEN: AtomicBool = AtomicBool::new(false);

/// True while a drag turns a 360 video: the pointer shows the "move" cursor.
static LOOK_CURSOR: AtomicBool = AtomicBool::new(false);

/// Switches the four-arrow cursor of the 360 drag on or off (takes effect at once).
pub fn set_look_cursor(on: bool) {
    LOOK_CURSOR.store(on, Ordering::Relaxed);
    // SAFETY: plain cursor calls.
    unsafe {
        SetCursor(LoadCursorW(None, if on { IDC_SIZEALL } else { IDC_ARROW }).ok());
    }
}

/// The cursor of the photo editor over the picture: 0 for none, else one more than its place in
/// [`EDIT_CURSORS`].
static EDIT_CURSOR: AtomicU8 = AtomicU8::new(0);

const EDIT_CURSORS: [(PictureCursor, PCWSTR); 6] = [
    (PictureCursor::Move, IDC_SIZEALL),
    (PictureCursor::ResizeX, IDC_SIZEWE),
    (PictureCursor::ResizeY, IDC_SIZENS),
    (PictureCursor::ResizeFalling, IDC_SIZENWSE),
    (PictureCursor::ResizeRising, IDC_SIZENESW),
    (PictureCursor::Pick, IDC_CROSS),
];

fn edit_cursor(number: u8) -> Option<PCWSTR> {
    let index = usize::from(number).checked_sub(1)?;
    EDIT_CURSORS.get(index).map(|(_, id)| *id)
}

/// Gives the pointer the shape of what the photo editor would take hold of (takes effect at once).
pub fn set_edit_cursor(cursor: Option<PictureCursor>) {
    let index = cursor.and_then(|c| EDIT_CURSORS.iter().position(|(known, _)| *known == c));
    let number = index.map_or(0, |i| i as u8 + 1);
    if EDIT_CURSOR.swap(number, Ordering::Relaxed) != number && !cursor_hidden() {
        // SAFETY: plain cursor calls.
        unsafe {
            SetCursor(LoadCursorW(None, edit_cursor(number).unwrap_or(IDC_ARROW)).ok());
        }
    }
}

pub fn cursor_hidden() -> bool {
    CURSOR_HIDDEN.load(Ordering::Relaxed)
}

/// Hides or shows the pointer over the client area. `WM_SETCURSOR` is sent to ourselves (rather
/// than moving the pointer, which would fake input) so the change takes effect at once.
pub fn set_cursor_hidden(hwnd: HWND, hidden: bool) {
    CURSOR_HIDDEN.store(hidden, Ordering::Relaxed);
    // SAFETY: plain calls on our own window.
    unsafe {
        let lparam = LPARAM((HTCLIENT as isize) | ((WM_MOUSEMOVE as isize) << 16));
        if hidden {
            SendMessageW(
                hwnd,
                WM_SETCURSOR,
                Some(WPARAM(hwnd.0 as usize)),
                Some(lparam),
            );
        } else {
            SetCursor(LoadCursorW(None, IDC_ARROW).ok());
        }
    }
}

fn make_lparam(x: i32, y: i32) -> LPARAM {
    LPARAM(((y as isize & 0xFFFF) << 16) | (x as isize & 0xFFFF))
}

/// Starts the title-bar style window drag requested by a handler, after its borrow has ended.
fn run_pending_drag(hwnd: HWND) {
    if let Ok(Some((x, y))) = with_app(|a| a.pending_window_drag.take()) {
        // SAFETY: enters the system move loop for our own window.
        unsafe {
            SendMessageW(
                hwnd,
                WM_NCLBUTTONDOWN,
                Some(WPARAM(HTCAPTION as usize)),
                Some(make_lparam(x, y)),
            );
        }
    }
}

/// Shows the pending context menu. Runs the menu's modal loop, so it must not hold the state.
fn run_menu(hwnd: HWND) {
    if let Ok(Some((entries, anchor))) = with_app(app::App::take_menu) {
        let action = menu::show(hwnd, &entries, anchor);
        call(|a| a.menu_closed(action));
    }
}

/// Runs `f`; messages sent while the state is busy are not an error.
fn call(f: impl FnOnce(&mut app::App)) {
    let _ = with_app(f);
}

/// Runs `f`; when the state is busy the work is deferred to the end of the running handler, so a
/// wake-up that clears its own "pending" flag is never lost.
fn call_or_defer(flag: u32, f: impl FnOnce(&mut app::App)) {
    if with_app(f) == Err(Unavailable::Busy) {
        app::defer(flag);
    }
}

/// `WM_SYSCOMMAND` with `SC_KEYMENU` and no mnemonic: a bare Alt tap, which would start the
/// keyboard menu mode and swallow the next keys. Alt+Space (which carries the space) still opens the
/// system menu.
fn is_bare_alt_tap(wp: usize, lp: isize) -> bool {
    (wp as u32 & 0xFFF0) == SC_KEYMENU && lp == 0
}

pub unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: every unsafe call below operates on this window with arguments taken from the message.
    unsafe {
        match msg {
            WM_ERASEBKGND => {
                let mut r = RECT::default();
                let _ = GetClientRect(hwnd, &mut r);
                FillRect(
                    HDC(wp.0 as *mut c_void),
                    &r,
                    HBRUSH(GetStockObject(BLACK_BRUSH).0),
                );
                LRESULT(1)
            }
            WM_NCCALCSIZE if crate::pip::window::pip_active() && wp.0 != 0 => {
                // The compact window has no frame: the client area is the whole window.
                LRESULT(0)
            }
            WM_NCHITTEST if crate::pip::window::pip_active() => {
                let mut r = RECT::default();
                let (x, y) = point_of(lp);
                let _ = GetWindowRect(hwnd, &mut r);
                let s = window::dpi_of(hwnd) as f32 / 96.0;
                let code = crate::pip::window::pip_hit(
                    r.right - r.left,
                    r.bottom - r.top,
                    x - r.left,
                    y - r.top,
                    (theme::PIP_EDGE * s) as i32,
                    (theme::PIP_CORNER * s) as i32,
                );
                LRESULT(code as isize)
            }
            WM_SIZING if crate::pip::window::pip_active() => {
                let min = (theme::PIP_MIN_W * window::dpi_of(hwnd) as f32 / 96.0) as i32;
                crate::pip::window::constrain_aspect(
                    &mut *(lp.0 as *mut RECT),
                    wp.0 as u32,
                    crate::pip::window::pip_aspect(),
                    min,
                );
                LRESULT(1)
            }
            WM_NCHITTEST if crate::audio_mode::frame::audio_framed() => {
                let hit = DefWindowProcW(hwnd, msg, wp, lp);
                let panel = crate::audio_mode::frame::audio_panel_open();
                // Through `i32`: `HTERROR` and `HTTRANSPARENT` are negative.
                LRESULT(crate::audio_mode::frame::audio_hit(hit.0 as u32, panel) as i32 as isize)
            }
            WM_SIZING
                if crate::audio_mode::frame::audio_framed()
                    && crate::audio_mode::frame::audio_panel_open() =>
            {
                call(|a| a.on_audio_sizing(wp.0 as u32));
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_SYSCOMMAND
                if crate::audio_mode::frame::audio_framed()
                    && (wp.0 as u32 & 0xFFF0) == SC_MAXIMIZE =>
            {
                LRESULT(0)
            }
            WM_SYSCOMMAND if is_bare_alt_tap(wp.0, lp.0) => LRESULT(0),
            // Alt+letter has no menu mnemonic to find: close the (absent) menu instead of beeping.
            WM_MENUCHAR => LRESULT((MNC_CLOSE as isize) << 16),
            // Alt+Enter was handled on key down; its character message would beep.
            WM_SYSCHAR if wp.0 as u16 == VK_RETURN.0 => LRESULT(0),
            WM_POWERBROADCAST if wp.0 as u32 == PBT_APMRESUMEAUTOMATIC => {
                call(app::App::on_display_or_power_change);
                LRESULT(1)
            }
            WM_DISPLAYCHANGE => {
                call(app::App::on_display_or_power_change);
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_GETMINMAXINFO => {
                let info = &mut *(lp.0 as *mut MINMAXINFO);
                let (w, h) = if crate::pip::window::pip_active() {
                    let w = (theme::PIP_MIN_W * window::dpi_of(hwnd) as f32 / 96.0) as i32;
                    (
                        w,
                        (w as f32 / crate::pip::window::pip_aspect()).ceil() as i32,
                    )
                } else if crate::audio_mode::frame::audio_framed() && window::normal(hwnd) {
                    // Not while maximized: the max track size would also clamp the maximized height.
                    let work = window::window_work_area(hwnd);
                    let (min, max_h) = crate::audio_mode::frame::track_sizes(
                        window::dpi_of(hwnd),
                        work.bottom - work.top,
                        crate::audio_mode::frame::audio_panel_open(),
                    );
                    info.ptMaxTrackSize.y = max_h;
                    min
                } else {
                    window::min_outer_size(window::dpi_of(hwnd))
                };
                info.ptMinTrackSize.x = w;
                info.ptMinTrackSize.y = h;
                LRESULT(0)
            }
            WM_SIZE => {
                if wp.0 as u32 != SIZE_MINIMIZED
                    && let Err(Unavailable::Busy) = with_app(app::App::on_size)
                {
                    app::defer(DEFER_SIZE);
                }
                LRESULT(0)
            }
            WM_DPICHANGED => {
                let dpi = (wp.0 & 0xFFFF) as u32;
                let r = *(lp.0 as *const RECT);
                if with_app(|a| a.on_dpi_changed(dpi, r)).is_err() {
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                LRESULT(0)
            }
            WM_NCLBUTTONDBLCLK
                if crate::audio_mode::frame::audio_framed()
                    && crate::audio_mode::frame::swallows_double_click(
                        wp.0 as u32,
                        crate::audio_mode::frame::audio_panel_open(),
                    ) =>
            {
                LRESULT(0)
            }
            WM_ENTERSIZEMOVE => {
                call(app::App::on_enter_size_move);
                LRESULT(0)
            }
            WM_EXITSIZEMOVE => {
                call(app::App::on_move_loop_end);
                if crate::audio_mode::frame::audio_framed() {
                    call(app::App::on_exit_size_move);
                }
                call(app::App::sync_hdr_screen);
                LRESULT(0)
            }
            WM_CORE => {
                call_or_defer(DEFER_CORE, app::App::on_core_events);
                LRESULT(0)
            }
            WM_CONVERT => {
                call_or_defer(DEFER_CONVERT, app::App::on_convert_wake);
                LRESULT(0)
            }
            WM_CONVERT_DROP => {
                call(|a| a.on_convert_drop());
                LRESULT(0)
            }
            WM_CONVERT_CLOSE => {
                let agreed = wp.0 != 0;
                if let Err(Unavailable::Busy) = with_app(|a| a.on_convert_close_answer(agreed)) {
                    app::defer(if agreed {
                        DEFER_CONVERT_CLOSE
                    } else {
                        DEFER_CONVERT_STAY
                    });
                }
                LRESULT(0)
            }
            WM_FILE_PICKED => {
                call(app::App::on_file_picked);
                LRESULT(0)
            }
            WM_THUMB => {
                call(app::App::on_thumb_ready);
                LRESULT(0)
            }
            WM_MODEL => {
                call_or_defer(DEFER_MODEL, app::App::on_model_wake);
                LRESULT(0)
            }
            WM_RECENT_THUMBS => {
                call(app::App::on_recent_thumbs);
                LRESULT(0)
            }
            WM_EXTERNAL_REQUEST => {
                call_or_defer(DEFER_EXTERNAL, app::App::on_external_requests);
                LRESULT(0)
            }
            WM_MENU_REQUEST => {
                run_menu(hwnd);
                LRESULT(0)
            }
            WM_SMTC => {
                if let Some(key) = smtc::key_of(wp) {
                    call(|a| a.on_media_key(key));
                }
                LRESULT(0)
            }
            WM_SMTC_THUMBNAIL => {
                call(|a| a.on_smtc_thumbnail_ready());
                LRESULT(0)
            }
            WM_COPYDATA => match single::decode(lp) {
                Some(request) => {
                    single::push(request);
                    let _ = PostMessageW(Some(hwnd), WM_EXTERNAL_REQUEST, WPARAM(0), LPARAM(0));
                    LRESULT(1)
                }
                None => DefWindowProcW(hwnd, msg, wp, lp),
            },
            WM_COMMAND => {
                if (wp.0 >> 16) as u32 == THBN_CLICKED {
                    let id = (wp.0 & 0xFFFF) as u32;
                    call(|a| a.on_thumb_button(id));
                    return LRESULT(0);
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_CONTEXTMENU => {
                let (x, y) = (loword(lp.0), hiword(lp.0));
                if lp.0 == -1 {
                    call(|a| a.execute(crate::input::Command::ShowMenu));
                } else {
                    call(|a| a.request_menu_at((x, y)));
                }
                LRESULT(0)
            }
            WM_GETOBJECT => match uia::answer(hwnd, wp, lp) {
                Some(result) => result,
                None => DefWindowProcW(hwnd, msg, wp, lp),
            },
            WM_TIMER => {
                match wp.0 {
                    TIMER_ANIM => call(app::App::on_anim_timer),
                    TIMER_WORKING => call(app::App::on_working_timer),
                    TIMER_CONVERT => call(app::App::on_convert_frame),
                    TIMER_REBUILD => call(app::App::on_rebuild_timer),
                    TIMER_IDLE => call(app::App::on_idle_timer),
                    TIMER_CLICK => call(app::App::on_click_timer),
                    TIMER_OSD => call(app::App::on_osd_timer),
                    TIMER_STATISTICS => call(app::App::poll_statistics),
                    TIMER_REMOTE => call(app::App::poll_phone_remote),
                    TIMER_SERIES => call(app::App::on_series_timer),
                    TIMER_THUMB => call(app::App::on_thumb_timer),
                    TIMER_VOLUME_COLLAPSE => call(app::App::on_volume_collapse_timer),
                    TIMER_BAR_TOOLTIP => call(app::App::on_bar_tooltip_timer),
                    TIMER_EDIT_KEYS => call(app::App::on_edit_keys_timer),
                    TIMER_EDIT_FOLLOW => call(app::App::on_edit_follow_timer),
                    TIMER_EDIT_TIP => call(app::App::on_edit_tip_timer),
                    TIMER_TRANSCRIPT => call(app::App::on_transcript_timer),
                    TIMER_TRANSCRIPT_TIP => call(app::App::on_transcript_tip_timer),
                    TIMER_INTEGRATE => call(app::App::on_integrate_timer),
                    TIMER_UPDATE => call(app::App::on_update_timer),
                    TIMER_CAST_SEARCH => call(app::App::on_cast_search_timer),
                    TIMER_CAST_TICK => call(app::App::on_cast_tick),
                    TIMER_CAST_RECAST => call(app::App::on_cast_recast_timer),
                    TIMER_MEASURE | TIMER_MEASURE_LIMIT => call(app::App::on_measure_timer),
                    _ => {}
                }
                LRESULT(0)
            }
            WM_SETCURSOR => {
                if cursor_hidden() && (lp.0 & 0xFFFF) as u32 == HTCLIENT {
                    SetCursor(None);
                    return LRESULT(1);
                }
                if LOOK_CURSOR.load(Ordering::Relaxed) && (lp.0 & 0xFFFF) as u32 == HTCLIENT {
                    SetCursor(LoadCursorW(None, IDC_SIZEALL).ok());
                    return LRESULT(1);
                }
                if (lp.0 & 0xFFFF) as u32 == HTCLIENT
                    && let Some(id) = edit_cursor(EDIT_CURSOR.load(Ordering::Relaxed))
                {
                    SetCursor(LoadCursorW(None, id).ok());
                    return LRESULT(1);
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_MOUSEMOVE => {
                let (x, y) = point_of(lp);
                call(|a| a.on_mouse_move(x, y));
                run_pending_drag(hwnd);
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                call(app::App::on_mouse_leave);
                LRESULT(0)
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let (x, y) = point_of(lp);
                call(|a| a.on_button_down(x, y, msg == WM_LBUTTONDBLCLK));
                LRESULT(0)
            }
            WM_MBUTTONDOWN => {
                let (x, y) = point_of(lp);
                call(|a| a.on_middle_down(x, y));
                LRESULT(0)
            }
            WM_MBUTTONUP => {
                call(app::App::on_middle_up);
                LRESULT(0)
            }
            WM_GESTURE => {
                let mut handled = false;
                call(|a| handled = a.on_gesture(lp));
                if handled {
                    LRESULT(0)
                } else {
                    DefWindowProcW(hwnd, msg, wp, lp)
                }
            }
            WM_LBUTTONUP => {
                let (x, y) = point_of(lp);
                call(|a| a.on_button_up(x, y));
                LRESULT(0)
            }
            WM_CAPTURECHANGED => {
                if lp.0 != hwnd.0 as isize {
                    call(app::App::on_capture_lost);
                }
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                let d = wheel_delta(wp);
                // The wheel message carries SCREEN coordinates, unlike the other mouse messages.
                let mut at = windows::Win32::Foundation::POINT {
                    x: loword(lp.0),
                    y: hiword(lp.0),
                };
                let _ = ScreenToClient(hwnd, &mut at);
                call(|a| a.on_wheel(d, (at.x, at.y)));
                LRESULT(0)
            }
            WM_KEYDOWN => {
                let vk = wp.0 as u16;
                if vk != VK_SNAPSHOT.0 {
                    let repeat = (lp.0 >> 30) & 1 == 1;
                    call(|a| a.on_key_down(vk, repeat));
                }
                LRESULT(0)
            }
            WM_KEYUP => {
                // Print Screen is only reported on key release.
                if wp.0 as u16 == VK_SNAPSHOT.0 {
                    call(|a| a.on_key_down(VK_SNAPSHOT.0, false));
                }
                LRESULT(0)
            }
            WM_SYSKEYDOWN => {
                if wp.0 as u16 == VK_RETURN.0 && (lp.0 >> 30) & 1 == 0 {
                    call(|a| a.on_key_down(VK_RETURN.0, false));
                    return LRESULT(0);
                }
                let mut handled = false;
                call(|a| handled = a.edit_alt_key(wp.0 as u16, (lp.0 >> 30) & 1 == 1));
                if handled {
                    return LRESULT(0);
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_CHAR => {
                if let Some(c) = char::from_u32(wp.0 as u32) {
                    let repeat = lp.0 & (1 << 30) != 0;
                    call(|a| a.on_char(c, repeat));
                }
                LRESULT(0)
            }
            WM_DROPFILES => {
                let drop = HDROP(wp.0 as *mut c_void);
                let paths = drop_target::dropped_paths(drop);
                // Where the files were let go, in client pixels.
                let mut at = windows::Win32::Foundation::POINT::default();
                let _ = DragQueryPoint(drop, &mut at);
                DragFinish(drop);
                if !paths.is_empty() {
                    call(|a| a.files_dropped(paths, at.x, at.y));
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                match with_app(app::App::close_requested) {
                    Ok(()) => {}
                    // A handler is running: close right after it, with the usual save.
                    Err(Unavailable::Busy) => app::defer(DEFER_CLOSE),
                    Err(Unavailable::NotInstalled) => {
                        let _ = DestroyWindow(hwnd);
                    }
                }
                LRESULT(0)
            }
            // Never block a shutdown; the state is saved when WM_ENDSESSION confirms it.
            WM_QUERYENDSESSION => LRESULT(1),
            WM_ENDSESSION => {
                if wp.0 != 0 {
                    let flags = lp.0 as u32;
                    if with_app(|a| a.end_session(flags)) == Err(Unavailable::Busy) {
                        app::defer_end_session(flags);
                    }
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                uia::disconnect(hwnd);
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ if taskbar::is_button_created(msg) => {
                call(app::App::on_taskbar_button_created);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_bare_alt_tap_is_swallowed() {
        assert!(is_bare_alt_tap(SC_KEYMENU as usize, 0));
        // The low four bits of wParam belong to the system.
        assert!(is_bare_alt_tap(SC_KEYMENU as usize | 0x2, 0));
        // Alt+Space carries the space as the mnemonic: the system menu must still open.
        assert!(!is_bare_alt_tap(SC_KEYMENU as usize, 0x20));
        assert!(!is_bare_alt_tap(0xF020, 0));
    }
}
