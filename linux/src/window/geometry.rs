//! The size the window opens with and the geometry it remembers.

use super::*;
use crate::audio_mode::{AUDIO, is_compact};
use crate::pip::PIP;
use lanterna_core::common::window_geometry::{
    self, ModeMemory, RestorePolicy, Visibility, WindowMode,
};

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
    // Position and screens do not matter on Wayland (an app cannot read or set where its window is):
    // only the size is checked, so the half-visible rule of the other apps cannot apply.
    let policy = RestorePolicy {
        min_size: (theme::MIN_CLIENT_W as u32, theme::MIN_CLIENT_H as u32),
        max_size: Some((16384, 16384)),
        visibility: Visibility::Ignored,
        fit_into: None,
    };
    if let Some(g) = saved.and_then(|g| window_geometry::restore_geometry(g, &[], &policy)) {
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

/// Window geometry to remember, read when the window closes, by the rule shared with the other apps:
/// in the audio window or Picture-in-Picture it is the video window from before (the compact windows
/// are never persisted). `None` when the audio window is open and no video window came before it:
/// the saved geometry stays.
pub fn capture_geometry(window: &adw::ApplicationWindow) -> Option<WindowGeometry> {
    // The default size is the last size of the window while it was neither maximized nor fullscreen.
    let remembered = |saved: Option<((i32, i32), bool)>| {
        saved.map(|(size, maximized)| geometry_to_save(size, maximized))
    };
    let mut active = Vec::new();
    if let Some(saved) = PIP.with(|p| p.borrow().saved_geometry()) {
        active.push(ModeMemory {
            mode: WindowMode::Pip,
            before: remembered(Some(saved)),
        });
    }
    if is_compact() {
        active.push(ModeMemory {
            mode: WindowMode::Audio,
            before: remembered(AUDIO.with(|a| a.borrow().video.map(|v| (v.size, v.maximized)))),
        });
    }
    let current = geometry_to_save(window.default_size(), window.is_maximized());
    window_geometry::remember_geometry(&active, Some(current))
}
