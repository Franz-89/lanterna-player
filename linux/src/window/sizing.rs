//! Sizing of the window around the video: scale, fit to the screen and the hold of the chosen size.

use super::*;
use crate::audio_mode::is_compact;
use lanterna_core::common::window_fit::should_fit_window;
use lanterna_core::common::window_geometry::{self, DeviceSnap};
use lanterna_core::media::profile::WindowLayout;

/// Scale of a window-size choice in logical pixels per video pixel, or `None` for Custom (the window
/// stays as the user left it). Original is one video pixel per physical screen pixel, so it is
/// `1 / device_scale` logical pixels (a 1080p video takes 960 logical pixels on a 200 % screen).
pub fn size_scale(mode: WindowSize, device_scale: f64) -> Option<f64> {
    window_geometry::physical_scale(mode).map(|physical| physical / sane_scale(device_scale))
}

pub(super) fn sane_scale(device_scale: f64) -> f64 {
    if device_scale.is_finite() && device_scale > 0.0 {
        device_scale
    } else {
        1.0
    }
}

/// Scales video pixels to window pixels, subject to the minimum size and the available area. The
/// area takes precedence if the minimum cannot fit at the video's aspect ratio. `device_scale` is
/// the screen's scale factor: the size is a whole number of logical pixels that comes closest to a
/// whole number of device pixels.
pub fn scaled_client_size(
    video: (u32, u32),
    scale: f64,
    device_scale: f64,
    available: (i32, i32),
    min: (i32, i32),
) -> (i32, i32) {
    let (w, h) = window_geometry::scaled_size(
        (f64::from(video.0), f64::from(video.1)),
        scale,
        (f64::from(available.0), f64::from(available.1)),
        (f64::from(min.0), f64::from(min.1)),
        DeviceSnap::Device(sane_scale(device_scale)),
    );
    (w as i32, h as i32)
}

pub(super) type Size = (i32, i32);

thread_local! {
    /// A size asked of the normal window that it may not have taken yet: (size when asked, size asked).
    pub(crate) static PENDING: Cell<Option<(Size, Size)>> = const { Cell::new(None) };
}

/// Size of the normal (not maximized, not full screen) window, counting a resize that was asked
/// but not yet allocated: Picture-in-Picture and the audio window give this size back.
pub(crate) fn normal_size(window: &adw::ApplicationWindow) -> (i32, i32) {
    let current = (window.width(), window.height());
    match PENDING.get() {
        Some((from, asked)) if from == current => asked,
        _ => current,
    }
}

/// Longest the video is kept hidden while the window takes a new size.
pub(super) const HOLD_LIMIT: std::time::Duration = std::time::Duration::from_millis(100);

/// The window fills a half or a quarter of the screen. The user put it there, and GTK keeps the default
/// size of before.
fn is_tiled(window: &adw::ApplicationWindow) -> bool {
    use gtk::gdk::ToplevelState as State;
    let tiled = State::TILED
        | State::TOP_TILED
        | State::RIGHT_TILED
        | State::BOTTOM_TILED
        | State::LEFT_TILED;
    !window.is_maximized()
        && !window.is_fullscreen()
        && window
            .surface()
            .and_then(|surface| surface.downcast::<gtk::gdk::Toplevel>().ok())
            .is_some_and(|toplevel| toplevel.state().intersects(tiled))
}

/// Whether `size` is one the user chose: neither the one of the first paint nor one the sizing
/// asked for or asked from. A full screen or maximized window says nothing about it, and before the
/// first paint nothing is known (the window is as it was built).
pub(super) fn resized_by_user(
    normal: bool,
    size: Size,
    first_paint: Option<Size>,
    asked: [Option<Size>; 2],
) -> bool {
    let Some(first_paint) = first_paint else {
        return false;
    };
    normal && size != first_paint && !asked.iter().flatten().any(|a| *a == size)
}

/// Sizes the window to each video that loads, following the "Window size" setting.
pub struct Sizing {
    /// Window size at its first paint; a different size later means the user resized it.
    pub(crate) at_first_paint: Cell<Option<(i32, i32)>>,
    /// A size was restored from the last run: the user's own.
    pub(crate) restored: bool,
    /// The size last asked by the sizing itself.
    pub(crate) last_asked: Cell<Option<(i32, i32)>>,
    /// The default size the window had when the sizing last wanted another: not the user's doing
    /// either.
    pub(crate) asked_from: Cell<Option<(i32, i32)>>,
    /// The user has given the window a shape of their own: Custom leaves it.
    pub(crate) user_shaped: Cell<bool>,
    /// What the open file shows, as the displayed picture (aspect and rotation applied).
    pub(crate) video: Cell<Option<(u32, u32)>>,
    pub(crate) mode: Cell<WindowSize>,
    /// A fit was due while the window was maximized or full screen: it runs when that ends.
    pub(crate) deferred: Cell<bool>,
    /// Largest window the compositor says it can show, as last reported.
    pub(crate) bounds: Cell<Option<(i32, i32)>>,
    pub(crate) widget: gtk::Widget,
    /// Counts the holds of the video: a late release belongs to its own.
    pub(crate) hold: Rc<Cell<u32>>,
    /// What the open file allows (the layout and the picture pipeline are read from it).
    pub(crate) profile: Cell<MediaProfile>,
    /// The open file is a picture that followed a picture: the window stays as it is.
    pub(crate) keep_window: Cell<bool>,
    /// The open file came after a file of the compact layout: the window is sized whatever the user
    /// shaped.
    pub(crate) from_compact: Cell<bool>,
    /// The fit that is waiting for the normal window was forced (the file came after a compact-layout one).
    pub(crate) forced_pending: Cell<bool>,
}

/// Whether a fit is forced: it was asked so now, or it waited for the normal window with that ask.
pub(super) fn forced_fit(forced_now: bool, pending: bool) -> bool {
    forced_now || pending
}

impl Sizing {
    /// A new file is about to be sized (once per file, before its first `load`): says whether it
    /// is a picture or has the compact layout, and so whether the window stays as it is or is sized
    /// again.
    pub fn begin_file(&self, profile: MediaProfile) {
        let was = self.profile.replace(profile);
        self.keep_window
            .set(profile.image_pipeline && was.image_pipeline);
        self.from_compact.set(was.layout == WindowLayout::Compact);
    }

    /// A file loaded: sizes the window for it. `video` is the displayed size in pixels (0 for a
    /// file without video).
    pub fn load(&self, window: &adw::ApplicationWindow, video: (u32, u32), mode: WindowSize) {
        self.video.set(Some(video).filter(|v| v.0 > 0 && v.1 > 0));
        self.mode.set(mode);
        if self.keep_window.get() {
            self.deferred.set(false);
            return;
        }
        // After the compact layout the window was the compact one: a shape the user gave a window of
        // their own before it does not count, and a stale judgement of it must not stick.
        let from_compact = self.from_compact.get();
        let user_shaped = !from_compact && self.shaped_by_user(window);
        if should_fit_window(false, false, from_compact, mode, user_shaped) {
            self.apply_forced(window, from_compact);
        } else {
            self.deferred.set(false);
        }
    }

    /// The picture was turned: the open video is sized again for its new shape, as for a new file.
    /// A window the user sized themselves (Custom) keeps its size, as on Windows.
    pub fn rotated(&self, window: &adw::ApplicationWindow, video: (u32, u32), mode: WindowSize) {
        self.video.set(Some(video).filter(|v| v.0 > 0 && v.1 > 0));
        self.mode.set(mode);
        if mode == WindowSize::Custom || self.profile.get().image_pipeline {
            // The window stays as it is (a picture turned fits the window like any other), and no
            // earlier fit is left waiting for a normal window.
            self.deferred.set(false);
        } else {
            self.apply(window);
        }
    }

    /// Picture-in-Picture ended: a fit that waited for the normal window runs now (unless the
    /// window comes back maximized, which runs it when that ends).
    pub(crate) fn pip_left(&self, window: &adw::ApplicationWindow) {
        self.user_shaped.set(true);
        if self.mode.get() == WindowSize::Custom {
            // Custom leaves the window as it is; judging it now would take the compact size that
            // GTK has not yet replaced for a resize by the user.
            self.deferred.set(false);
        } else if self.deferred.get() {
            self.apply(window);
        }
    }

    /// The setting changed: the open video is sized again (a file already open keeps its own size
    /// until then).
    pub fn mode_changed(&self, window: &adw::ApplicationWindow, mode: WindowSize) {
        if self.mode.replace(mode) == mode {
            return;
        }
        if mode == WindowSize::Custom {
            // Custom leaves the window as it is and drops a fit that was waiting.
            self.deferred.set(false);
        } else {
            self.apply(window);
        }
    }

    /// Resizes `window` for the open video. Half, Original and Double apply every time; Custom fits
    /// to 70 % of the monitor until the user has shaped the window. Nothing happens for a
    /// Picture-in-Picture or audio window or a file without video; a maximized or full screen
    /// window is sized when it returns to normal.
    ///
    /// GTK 4 cannot move a window, so only the size changes; the compositor decides where the
    /// window sits. Keeping the window centre would need a position the toolkit does not offer.
    pub(crate) fn apply(&self, window: &adw::ApplicationWindow) {
        self.apply_forced(window, false);
    }

    /// [`Self::apply`]; `forced` sizes a Custom window even though the user has shaped it (the
    /// file came after audio).
    fn apply_forced(&self, window: &adw::ApplicationWindow, forced: bool) {
        // A fit that waited for the normal window keeps the force it was asked with.
        let forced = forced_fit(forced, self.forced_pending.get());
        let Some(video) = self.video.get() else {
            self.deferred.set(false);
            self.forced_pending.set(false);
            return;
        };
        if is_pip() {
            // The new shape is used when the normal window is back.
            self.deferred.set(true);
            self.forced_pending.set(forced);
            return;
        }
        if is_compact() {
            self.deferred.set(false);
            self.forced_pending.set(false);
            return;
        }
        if window.is_maximized() || window.is_fullscreen() {
            self.deferred.set(true);
            self.forced_pending.set(forced);
            log_size(format_args!("deferred until the window is normal"));
            return;
        }
        self.deferred.set(false);
        self.forced_pending.set(false);
        let min = (theme::MIN_CLIENT_W, theme::MIN_CLIENT_H);
        let device_scale = sane_scale(window.surface().map_or(1.0, |s| s.scale()));
        let target = match size_scale(self.mode.get(), device_scale) {
            None => {
                if !forced && self.shaped_by_user(window) {
                    return;
                }
                let Some(area) = monitor_size(window) else {
                    return;
                };
                window_geometry::fit_fraction_size(video, area, theme::FIT_FRACTION, min)
            }
            Some(scale) => {
                let Some(area) = self.work_area(window) else {
                    return;
                };
                let target = scaled_client_size(video, scale, device_scale, area, min);
                log_size(format_args!(
                    "{}x{} for video {}x{} (scale {scale}, device scale {device_scale}, area {}x{})",
                    target.0, target.1, video.0, video.1, area.0, area.1
                ));
                target
            }
        };
        self.request(window, target);
    }

    /// The window went into full screen or out of it: from then on Custom leaves it as it is.
    pub(crate) fn full_screen_changed(&self) {
        if !is_compact() {
            self.user_shaped.set(true);
        }
    }

    /// The user has resized the window, or a size saved from an earlier run is in place.
    fn shaped_by_user(&self, window: &adw::ApplicationWindow) -> bool {
        if self.user_shaped.get() || self.restored {
            return true;
        }
        // The default size is the size of the normal window: right after full screen or maximized
        // end, width and height can still be those of the whole screen.
        let resized = is_tiled(window)
            || resized_by_user(
                !window.is_maximized() && !window.is_fullscreen(),
                window.default_size(),
                self.at_first_paint.get(),
                [self.last_asked.get(), self.asked_from.get()],
            );
        if resized {
            self.user_shaped.set(true);
        }
        resized
    }

    /// Asks for `target`; the video stays hidden until the window has it (or a moment has passed),
    /// so no frame shows at the old size.
    fn request(&self, window: &adw::ApplicationWindow, target: (i32, i32)) {
        // GTK cannot give the window less than its minimum: asking for it would wait for nothing.
        let target = (
            target.0.max(theme::MIN_CLIENT_W),
            target.1.max(theme::MIN_CLIENT_H),
        );
        let current = (window.width(), window.height());
        log_size(format_args!(
            "asking {}x{} (window is {}x{})",
            target.0, target.1, current.0, current.1
        ));
        self.last_asked.set(Some(target));
        // What `shaped_by_user` compares with, which need not be the allocated size.
        self.asked_from.set(Some(window.default_size()));
        if target == current {
            return;
        }
        PENDING.set(Some((current, target)));
        let hold = self.hold.get().wrapping_add(1);
        self.hold.set(hold);
        self.widget.set_opacity(0.0);
        window.set_default_size(target.0, target.1);
        let (window, widget) = (window.clone(), self.widget.clone());
        let current_hold = self.hold.clone();
        // Only the latest request shows the video again.
        let release = {
            let current_hold = current_hold.clone();
            move |hold_now: u32| {
                if current_hold.get() == hold_now {
                    widget.set_opacity(1.0);
                }
            }
        };
        let early = release.clone();
        let deadline = std::time::Instant::now() + HOLD_LIMIT;
        window.add_tick_callback(move |window, _| {
            // Past the moment the video is shown anyway the watch has no purpose.
            if current_hold.get() != hold || std::time::Instant::now() >= deadline {
                return glib::ControlFlow::Break;
            }
            if (window.width(), window.height()) == target {
                log_size(format_args!("allocated {}x{}", target.0, target.1));
                early(hold);
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
        glib::timeout_add_local_once(HOLD_LIMIT, move || release(hold));
    }

    /// What a window may take of its monitor, in logical pixels: what the compositor reports, or
    /// the monitor less a margin for panels and frame when it reports nothing usable.
    fn work_area(&self, window: &adw::ApplicationWindow) -> Option<(i32, i32)> {
        let monitor = monitor_size(window)?;
        log_size(format_args!(
            "monitor {}x{}, compositor bounds {:?}",
            monitor.0,
            monitor.1,
            self.bounds.get()
        ));
        if let Some(bounds) = self.bounds.get()
            && bounds.0 > 0
            && bounds.1 > 0
            && bounds.0 <= monitor.0
            && bounds.1 <= monitor.1
        {
            return Some(bounds);
        }
        Some((
            (monitor.0 - theme::WORK_MARGIN_W).max(1),
            (monitor.1 - theme::WORK_MARGIN_H).max(1),
        ))
    }
}

/// Prints what the sizing decided when `LANTERNA_LOG_SIZE` is set (used to check it on a real screen).
pub(super) fn log_size(message: std::fmt::Arguments) {
    if std::env::var_os("LANTERNA_LOG_SIZE").is_some() {
        eprintln!("lanterna: window size: {message}");
    }
}

/// Size of the monitor the window is on, in logical pixels.
pub(crate) fn monitor_size(window: &adw::ApplicationWindow) -> Option<(i32, i32)> {
    let surface = window.surface()?;
    let monitor = surface.display().monitor_at_surface(&surface)?;
    let g = monitor.geometry();
    Some((g.width(), g.height()))
}

thread_local! {
    /// The sizing of the window, for the parts that end a state of it (Picture-in-Picture).
    pub(crate) static SIZING: std::cell::RefCell<std::rc::Weak<Sizing>> = const { std::cell::RefCell::new(std::rc::Weak::new()) };
}
