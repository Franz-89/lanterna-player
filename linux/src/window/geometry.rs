//! The size the window opens with and the geometry it remembers.

use super::*;
use crate::audio_mode::AUDIO;
use crate::pip::PIP;

/// Size the window opens with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Initial {
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
    /// Taken from the saved settings: the user chose this size, so the first video does not change it.
    pub restored: bool,
}

/// The saved size when it is usable (not below the minimum, not absurdly large), otherwise the
/// default 1280x720, shrunk (same aspect) to 70 % of `screen` when the screen is small: GNOME
/// maximizes new windows that cover most of the screen, which would hide the video-fit size.
pub fn initial_size(saved: Option<&WindowGeometry>, screen: Option<(i32, i32)>) -> Initial {
    const LARGEST: u32 = 16384;
    if let Some(g) = saved
        && (theme::MIN_CLIENT_W as u32..=LARGEST).contains(&g.width)
        && (theme::MIN_CLIENT_H as u32..=LARGEST).contains(&g.height)
    {
        return Initial {
            width: g.width as i32,
            height: g.height as i32,
            maximized: g.maximized,
            restored: true,
        };
    }
    let (mut width, mut height) = (theme::DEFAULT_CLIENT_W, theme::DEFAULT_CLIENT_H);
    if let Some(screen) = screen
        && screen.0 > 0
        && screen.1 > 0
    {
        let k = (screen.0 as f32 * theme::FIT_FRACTION / width as f32)
            .min(screen.1 as f32 * theme::FIT_FRACTION / height as f32)
            .min(1.0);
        width = ((width as f32 * k).round() as i32).max(theme::MIN_CLIENT_W);
        height = ((height as f32 * k).round() as i32).max(theme::MIN_CLIENT_H);
    }
    Initial {
        width,
        height,
        maximized: false,
        restored: false,
    }
}

/// Size of the first monitor, in logical pixels (the window does not exist yet, so the monitor it
/// will open on is not known).
pub fn first_monitor_size() -> Option<(i32, i32)> {
    let monitor = gdk::Display::default()?
        .monitors()
        .item(0)?
        .downcast::<gdk::Monitor>()
        .ok()?;
    let g = monitor.geometry();
    Some((g.width(), g.height()))
}

/// What to store for a window of `size` (the size it has when not maximized). Wayland does not let
/// an app read or set where its window is, so the position is always 0, 0 and ignored on restore.
pub fn geometry_to_save(size: (i32, i32), maximized: bool) -> WindowGeometry {
    WindowGeometry {
        x: 0,
        y: 0,
        width: size.0.max(1) as u32,
        height: size.1.max(1) as u32,
        maximized,
    }
}

/// Window geometry to remember, read when the window closes. In Picture-in-Picture it is the window
/// from before (the compact one is never persisted).
pub fn capture_geometry(window: &adw::ApplicationWindow) -> WindowGeometry {
    // The default size is the last size of the window while it was neither maximized nor fullscreen.
    // The compact windows (Picture-in-Picture, audio) are never persisted: the video window is.
    let (size, maximized) = PIP
        .with(|p| p.borrow().saved_geometry())
        .or_else(|| AUDIO.with(|a| a.borrow().video.map(|v| (v.size, v.maximized))))
        .unwrap_or_else(|| (window.default_size(), window.is_maximized()));
    geometry_to_save(size, maximized)
}
