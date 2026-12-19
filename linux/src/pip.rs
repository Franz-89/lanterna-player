//! Picture-in-picture: the compact always-on-top window and its state machine.

use crate::theme;
use crate::window::{SIZING, monitor_size, normal_size};
use adw::prelude::*;
use gtk::glib;
use lanterna_core::common::window_geometry::{self, AspectRule, PipLimits, Precision};

/// Height the compact window never goes below.
pub const PIP_MIN_H: i32 = 120;
/// How often, and for how many tries, to wait for the compositor to leave maximized / full screen.
const PIP_SETTLE_STEP: std::time::Duration = std::time::Duration::from_millis(40);
const PIP_SETTLE_TRIES: u32 = 75;
const PIP_STABLE_TICKS: u32 = 8;
/// Largest share of the monitor height a tall (portrait) compact window takes.
const PIP_MAX_SCREEN_H: f32 = 0.8;

/// Size of the compact window for a video of `aspect` (width / height): `width` wide (never below
/// the minimum), as tall as the aspect says, but never taller than `max_h` (the width shrinks then,
/// down to the minimum width).
pub fn pip_size(aspect: f32, width: i32, max_h: Option<i32>) -> (i32, i32) {
    let limits = PipLimits {
        aspect: AspectRule::Clamp(0.25, 4.0),
        precision: Precision::F32,
        min_width: f64::from(theme::PIP_MIN_W as i32),
        min_height: f64::from(PIP_MIN_H),
        max_height: max_h.map(f64::from),
    };
    let (w, h) = window_geometry::pip_size(f64::from(width), f64::from(aspect), &limits);
    (w as i32, h as i32)
}

/// What Picture-in-Picture remembers of the window it replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PipSaved {
    pub(crate) size: (i32, i32),
    pub(crate) maximized: bool,
}

/// Picture-in-Picture state of the window. The compact window is only a size and a missing header:
/// Wayland gives an app no say over where its window is or whether it stays on top.
#[derive(Debug, Default)]
pub(crate) struct PipState {
    saved: Option<PipSaved>,
    /// Counts the sessions: a size settling that belongs to an earlier one stops.
    session: u32,
    /// Aspect the compact window was last fitted to.
    aspect: f32,
}

impl PipState {
    /// Starts PiP from a window of `size` (its size when not maximized). False when already on.
    fn begin(&mut self, size: (i32, i32), maximized: bool) -> bool {
        if self.saved.is_some() {
            return false;
        }
        self.saved = Some(PipSaved { size, maximized });
        self.session += 1;
        true
    }

    /// Ends PiP: what to give the window back.
    pub(crate) fn end(&mut self) -> Option<PipSaved> {
        self.session += 1;
        self.saved.take()
    }

    pub(crate) fn saved_geometry(&self) -> Option<((i32, i32), bool)> {
        self.saved.map(|s| (s.size, s.maximized))
    }
}

thread_local! {
    pub(crate) static PIP: std::cell::RefCell<PipState> = std::cell::RefCell::new(PipState::default());
}

/// The window is the compact Picture-in-Picture one.
pub fn is_pip() -> bool {
    PIP.with(|p| p.borrow().saved.is_some())
}

/// Switches `window` to the compact one for a video of `aspect`: leaves full screen and maximized,
/// hides the header bar and takes the compact size. The window it replaces is kept for [`leave_pip`].
pub fn enter_pip(window: &adw::ApplicationWindow, header: &adw::HeaderBar, aspect: f32) {
    let normal = if window.is_maximized() || window.is_fullscreen() {
        window.default_size()
    } else {
        normal_size(window)
    };
    if !PIP.with(|p| p.borrow_mut().begin(normal, window.is_maximized())) {
        return;
    }
    PIP.with(|p| p.borrow_mut().aspect = aspect);
    window.add_css_class("lanterna-pip");
    header.set_visible(false);
    window.set_size_request(theme::PIP_MIN_W as i32, PIP_MIN_H);
    window.unfullscreen();
    window.unmaximize();
    let (w, h) = pip_size(
        aspect,
        theme::PIP_W as i32,
        monitor_size(window).map(|m| (m.1 as f32 * PIP_MAX_SCREEN_H) as i32),
    );
    window.set_default_size(w, h);
    if window.is_maximized() || window.is_fullscreen() {
        // The compositor answers the two requests above later, and may bring back the size the
        // window had before (its answer can arrive after our request): ask for the compact size
        // until the window has kept it for a few ticks.
        let window = window.clone();
        let session = PIP.with(|p| p.borrow().session);
        let (mut tries, mut stable) = (0, 0);
        glib::timeout_add_local(PIP_SETTLE_STEP, move || {
            tries += 1;
            // Stops with the session it belongs to (left, or entered again) and after a while.
            if PIP.with(|p| p.borrow().session) != session || tries > PIP_SETTLE_TRIES {
                return glib::ControlFlow::Break;
            }
            if window.is_maximized() || window.is_fullscreen() {
                return glib::ControlFlow::Continue;
            }
            if (window.width(), window.height()) == (w, h) {
                stable += 1;
                // Kept for a few ticks: the late answer of the compositor did not undo it.
                if stable >= PIP_STABLE_TICKS {
                    glib::ControlFlow::Break
                } else {
                    glib::ControlFlow::Continue
                }
            } else if stable > 0 {
                // It had the compact size and now has another: the user resized it. Leave it.
                glib::ControlFlow::Break
            } else {
                window.set_default_size(w, h);
                glib::ControlFlow::Continue
            }
        });
    }
}

/// Gives the window back as it was before [`enter_pip`]: same size, maximized again if it was.
pub fn leave_pip(window: &adw::ApplicationWindow, header: &adw::HeaderBar) {
    let Some(saved) = PIP.with(|p| p.borrow_mut().end()) else {
        return;
    };
    window.remove_css_class("lanterna-pip");
    header.set_visible(!window.is_fullscreen());
    window.set_size_request(theme::MIN_CLIENT_W, theme::MIN_CLIENT_H);
    window.set_default_size(saved.size.0, saved.size.1);
    if saved.maximized {
        window.maximize();
    } else if let Some(sizing) = SIZING.with(|s| s.borrow().upgrade()) {
        sizing.pip_left(window);
    }
}

/// The video changed shape while in Picture-in-Picture: keeps the width, follows the aspect.
pub fn refit_pip(window: &adw::ApplicationWindow, aspect: f32) {
    // Only when the shape changed: a file of the same shape leaves the window as the user has it.
    let changed = PIP.with(|p| {
        let mut p = p.borrow_mut();
        let changed = (p.aspect - aspect).abs() > 0.001;
        p.aspect = aspect;
        changed
    });
    if !changed {
        return;
    }
    let width = window.width().max(theme::PIP_MIN_W as i32);
    let (w, h) = pip_size(
        aspect,
        width,
        monitor_size(window).map(|m| (m.1 as f32 * PIP_MAX_SCREEN_H) as i32),
    );
    window.set_default_size(w, h);
}

#[cfg(test)]
mod tests;
pub(crate) mod ui;
