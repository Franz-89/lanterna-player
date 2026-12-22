//! The screen a photo with a gain map is shown on: asked of the system when such a photo loads, when
//! the displays change and when the window ends a move, and told to the player, which then shows
//! the HDR rendering or the plain picture.

use windows::Win32::Graphics::Gdi::{HMONITOR, MONITOR_DEFAULTTONEAREST, MonitorFromWindow};

use crate::app::App;
use crate::platform::hdr_screen;

impl App {
    /// Whether the picture that is open has a gain map.
    fn hdr_photo_open(&self) -> bool {
        self.info
            .as_ref()
            .and_then(|info| info.image.as_ref())
            .is_some_and(|image| image.hdr)
    }

    /// Asks the system about the monitor of the window and tells the player. Does nothing unless a
    /// photo with a gain map is open, so video and start-up never pay for it. The monitor is found
    /// here; the DXGI calls (about 4 ms the first time, under 1 ms after) run on the engine's worker.
    pub(crate) fn sync_hdr_screen(&mut self) {
        if !self.hdr_photo_open() {
            return;
        }
        // SAFETY: the window is ours.
        let monitor = unsafe { MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST) };
        let monitor = monitor.0 as isize;
        self.engine.run_keyed("hdr screen", move |player| {
            player.set_hdr_screen(hdr_screen::measure(HMONITOR(
                monitor as *mut core::ffi::c_void,
            )))
        });
    }
}
