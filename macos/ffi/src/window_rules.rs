//! The window rules the three apps share (saved window, remembered window, compact window shape), so
//! the Mac app decides exactly as the Windows and Linux apps do.

use lanterna_core::common::window_geometry as core;

use crate::settings::WindowGeometry;

/// A screen's usable area (AppKit's visible frame), any orientation of the vertical axis.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct ScreenArea {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

/// A temporary window mode that replaces the normal video window while it lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum WindowMode {
    Fullscreen,
    Pip,
    Audio,
}

/// An active window mode and the normal video window it replaced, when the app knows it.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct WindowModeMemory {
    pub mode: WindowMode,
    pub before: Option<WindowGeometry>,
}

impl From<WindowMode> for core::WindowMode {
    fn from(mode: WindowMode) -> Self {
        match mode {
            WindowMode::Fullscreen => core::WindowMode::Fullscreen,
            WindowMode::Pip => core::WindowMode::Pip,
            WindowMode::Audio => core::WindowMode::Audio,
        }
    }
}

/// Whether a saved window is used again: not smaller than `min_width` x `min_height`, and at least half
/// of it on one of `screens`.
#[uniffi::export]
pub fn saved_window_is_usable(
    saved: WindowGeometry,
    screens: Vec<ScreenArea>,
    min_width: u32,
    min_height: u32,
) -> bool {
    let screens: Vec<core::Rect> = screens
        .iter()
        .map(|s| core::Rect::new(s.left, s.top, s.right, s.bottom))
        .collect();
    let policy = core::RestorePolicy {
        min_size: (min_width, min_height),
        max_size: None,
        visibility: core::Visibility::HalfOnOneScreen,
        fit_into: None,
    };
    core::restore_geometry(&saved.into(), &screens, &policy).is_some()
}

/// The window to save when the app closes: the video window as it was before the audio window,
/// Picture-in-Picture or full screen (in that order of priority), else `current`. `None` saves nothing
/// (the audio window is open and no video window came before it).
#[uniffi::export]
pub fn window_to_remember(
    active: Vec<WindowModeMemory>,
    current: Option<WindowGeometry>,
) -> Option<WindowGeometry> {
    let active: Vec<core::ModeMemory> = active
        .into_iter()
        .map(|m| core::ModeMemory {
            mode: m.mode.into(),
            before: m.before.map(Into::into),
        })
        .collect();
    core::remember_geometry(&active, current.map(Into::into)).map(Into::into)
}

/// The aspect (width / height) that shapes the Picture-in-Picture window for a video of `aspect`:
/// unusable values give 16:9, the rest stay between 1:4 and 4:1.
#[uniffi::export]
pub fn pip_aspect(aspect: f64) -> f64 {
    core::pip_aspect(aspect)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geometry(x: i32, y: i32, width: u32, height: u32) -> WindowGeometry {
        WindowGeometry {
            x,
            y,
            width,
            height,
            maximized: false,
        }
    }

    fn screen(left: f64, top: f64, right: f64, bottom: f64) -> ScreenArea {
        ScreenArea {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn a_saved_window_needs_half_of_it_on_one_screen_and_the_minimum_size() {
        let screens = vec![
            screen(0.0, 0.0, 1440.0, 875.0),
            screen(1440.0, 100.0, 3360.0, 1100.0),
        ];
        let usable =
            |g: WindowGeometry, s: &[ScreenArea]| saved_window_is_usable(g, s.to_vec(), 320, 200);
        assert!(usable(geometry(200, 100, 1000, 600), &screens));
        assert!(!usable(geometry(1300, 100, 1000, 600), &screens[..1]));
        assert!(usable(geometry(940, 100, 1000, 600), &screens[..1]));
        assert!(!usable(geometry(5000, 100, 800, 600), &screens));
        assert!(!usable(geometry(100, 100, 319, 600), &screens));
        assert!(!usable(geometry(100, 100, 600, 199), &screens));
        assert!(!usable(geometry(0, 0, 800, 600), &[]));
    }

    #[test]
    fn the_remembered_window_follows_the_shared_order() {
        let memory = |mode, width: Option<u32>| WindowModeMemory {
            mode,
            before: width.map(|w| geometry(0, 0, w, 100)),
        };
        let current = Some(geometry(9, 9, 9, 9));
        assert_eq!(window_to_remember(vec![], current), current);
        assert_eq!(
            window_to_remember(vec![memory(WindowMode::Audio, None)], current),
            None
        );
        let both = vec![
            memory(WindowMode::Fullscreen, Some(6)),
            memory(WindowMode::Pip, Some(5)),
        ];
        assert_eq!(window_to_remember(both, current).unwrap().width, 5);
    }

    #[test]
    fn the_pip_aspect_is_the_shared_one() {
        assert_eq!(pip_aspect(f64::NAN), 16.0 / 9.0);
        assert_eq!(pip_aspect(0.0), 16.0 / 9.0);
        assert_eq!(pip_aspect(0.1), 0.25);
        assert_eq!(pip_aspect(9.0), 4.0);
        assert_eq!(pip_aspect(1.5), 1.5);
    }
}
