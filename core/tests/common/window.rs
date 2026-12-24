//! A small visible window for tests that need real video output. Windows only.

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GW_CHILD, GetWindow, HWND_TOPMOST, IsWindow,
    MSG, PM_REMOVE, PeekMessageW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SetWindowPos, ShowWindow, TranslateMessage, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
    WS_VISIBLE,
};
use windows::core::w;

/// Drains the calling thread's message queue.
pub fn pump() {
    // SAFETY: plain message loop on the thread that owns the window.
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// A small visible top-left window (not minimised, not activated) mpv renders into.
pub struct TestWindow(pub HWND);

impl TestWindow {
    pub fn new(width: i32, height: i32) -> TestWindow {
        // SAFETY: creating a window of the built-in STATIC class on the calling thread.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("lanterna rendering test"),
                WS_POPUP | WS_VISIBLE,
                0,
                0,
                width,
                height,
                None,
                None,
                None,
                None,
            )
        }
        .expect("create window");
        // SAFETY: valid window handle.
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        pump();
        TestWindow(hwnd)
    }

    pub fn wid(&self) -> i64 {
        self.0.0 as i64
    }

    /// Puts the window above the others, so that what is on the screen there is ours.
    pub fn raise(&self) {
        // SAFETY: valid handle.
        unsafe {
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            let _ = SetWindowPos(self.0, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
        }
    }

    /// The colour of the screen at (`x`, `y`) of the window, which lies in the top left corner.
    pub fn on_screen(&self, x: i32, y: i32) -> [u8; 3] {
        // SAFETY: the DC of the screen is given back.
        let colour = unsafe {
            let dc = GetDC(None);
            let colour = GetPixel(dc, x, y);
            ReleaseDC(None, dc);
            colour
        };
        let [r, g, b, _] = colour.0.to_le_bytes();
        [r, g, b]
    }

    /// True while mpv still has a child window inside ours.
    pub fn has_child(&self) -> bool {
        // SAFETY: valid handle.
        unsafe { GetWindow(self.0, GW_CHILD).is_ok() }
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        // SAFETY: the window belongs to this thread.
        unsafe {
            if IsWindow(Some(self.0)).as_bool() {
                let _ = DestroyWindow(self.0);
            }
        }
    }
}
