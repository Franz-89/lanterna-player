//! Win32 frame, icon and DPI helpers used by the app and setup.

use std::ffi::c_void;
use windows::Win32::Foundation::{HINSTANCE, HWND, RECT};
use windows::Win32::Graphics::Dwm::{DWMWINDOWATTRIBUTE, DwmSetWindowAttribute};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForMonitor, GetDpiForSystem, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, BeginPaint, EndPaint, GetMonitorInfoW, GetStockObject, HBRUSH, HMONITOR, MONITORINFO, PAINTSTRUCT};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, GetSystemMetrics, HCURSOR, HICON, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW, MSG, SM_CXICON, SM_CXSMICON,
    SM_CYICON, SM_CYSMICON, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WNDCLASS_STYLES, WNDCLASSEXW, WNDPROC,
};
use windows::core::{Error, PCWSTR};

pub fn load_icon(hinst: HINSTANCE, cx: i32, cy: i32) -> HICON {
    // SAFETY: resource id 1 is the icon embedded by build.rs.
    unsafe {
        LoadImageW(
            Some(hinst),
            PCWSTR(std::ptr::without_provenance::<u16>(1)),
            IMAGE_ICON,
            cx,
            cy,
            LR_DEFAULTCOLOR,
        )
        .map(|h| HICON(h.0))
        .unwrap_or_default()
    }
}

/// Dark title bar from creation; Mica backdrop where the system has it (ignored elsewhere).
pub fn style_frame(hwnd: HWND) {
    let set = |attr: i32, value: i32| {
        // SAFETY: the value pointer is valid for the stated size.
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWINDOWATTRIBUTE(attr),
                (&raw const value).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            );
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
    if d == 0 {
        unsafe { GetDpiForSystem() }
    } else {
        d
    }
}

/// Asks Windows for one `WM_MOUSELEAVE` message when the pointer leaves `hwnd`.
pub fn track_mouse_leave(hwnd: HWND) -> windows::core::Result<()> {
    let mut track = TRACKMOUSEEVENT {
        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    // SAFETY: valid structure for the call.
    unsafe { TrackMouseEvent(&mut track) }
}

/// Outer window size in pixels for a client area of `client_px` (no menu) at `dpi`. Passing
/// `(0, 0)` measures the frame itself.
pub fn outer_size_for_client(client_px: (i32, i32), style: WINDOW_STYLE, ex_style: WINDOW_EX_STYLE, dpi: u32) -> windows::core::Result<(i32, i32)> {
    let mut r = RECT { left: 0, top: 0, right: client_px.0, bottom: client_px.1 };
    // SAFETY: valid RECT for the call.
    unsafe { AdjustWindowRectExForDpi(&mut r, style, false, ex_style, dpi)? };
    Ok((r.right - r.left, r.bottom - r.top))
}

/// Validates the update region of `hwnd` for a `WM_PAINT`: the window draws through composition, so the
/// message only needs to be satisfied.
pub fn validate_paint(hwnd: HWND) {
    let mut paint = PAINTSTRUCT::default();
    // SAFETY: a valid structure for the pair of calls, made while handling the window's paint message.
    unsafe {
        BeginPaint(hwnd, &mut paint);
        let _ = EndPaint(hwnd, &paint);
    }
}

/// Runs the thread's message loop until `WM_QUIT`. Every message first goes to `intercept`, which returns true
/// when it handled the message and the message must not be translated and dispatched. Returns the error
/// when `GetMessageW` fails.
pub fn run_message_loop(mut intercept: impl FnMut(&MSG) -> bool) -> windows::core::Result<()> {
    let mut msg = MSG::default();
    loop {
        // SAFETY: standard message loop of the thread.
        let received = unsafe { GetMessageW(&mut msg, None, 0, 0) }.0;
        if received < 0 {
            return Err(Error::from_thread());
        }
        if received == 0 {
            return Ok(());
        }
        if intercept(&msg) {
            continue;
        }
        // SAFETY: the message was just received.
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Bounds and work area of `monitor`, or `None` when the query fails.
pub fn monitor_info(monitor: HMONITOR) -> Option<MONITORINFO> {
    let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: a valid structure with its size set.
    unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool().then_some(info)
}

/// Effective DPI of `monitor`; the system DPI when the query fails.
pub fn monitor_dpi(monitor: HMONITOR) -> u32 {
    // SAFETY: plain queries with valid out parameters.
    unsafe {
        let mut dpi = GetDpiForSystem();
        let mut dpi_y = dpi;
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
        dpi
    }
}

/// The class of a top-level window: standard-size icons from the module's resources, `cursor` and a black
/// background so that no frame is ever white. The caller registers it and owns the icons.
pub fn top_level_class(instance: HINSTANCE, name: PCWSTR, proc: WNDPROC, style: WNDCLASS_STYLES, cursor: HCURSOR) -> WNDCLASSEXW {
    // SAFETY: loads resources of this module and a stock brush, which is never freed.
    unsafe {
        WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style,
            lpfnWndProc: proc,
            hInstance: instance,
            hIcon: load_icon(instance, GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CYICON)),
            hIconSm: load_icon(instance, GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON)),
            hCursor: cursor,
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            lpszClassName: name,
            ..Default::default()
        }
    }
}
