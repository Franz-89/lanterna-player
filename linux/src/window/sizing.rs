//! Sizing of the window around the video: scale, fit to the screen and the hold of the chosen size.

use super::*;
use crate::audio_mode::is_audio;

/// Client size that shows a video of `video` pixels at `fraction` of the available area, keeping
/// its aspect ratio. `available` is the largest size the screen allows.
pub fn fit_client_size(
    video: (u32, u32),
    available: (i32, i32),
    fraction: f32,
    min: (i32, i32),
) -> (i32, i32) {
    let (vw, vh) = (video.0.max(1) as f32, video.1.max(1) as f32);
    let k = ((available.0 as f32 * fraction) / vw).min((available.1 as f32 * fraction) / vh);
    let mut w = (vw * k).round() as i32;
    let mut h = (vh * k).round() as i32;
    // Very small windows: raise to the minimum on the limiting side while keeping the aspect.
    if w < min.0 || h < min.1 {
        let up = (min.0 as f32 / vw).max(min.1 as f32 / vh);
        w = (vw * up).round() as i32;
        h = (vh * up).round() as i32;
    }
    (w.min(available.0.max(1)), h.min(available.1.max(1)))
}

/// Scale of a window-size choice in logical pixels per video pixel, or `None` for Custom (the window
/// stays as the user left it). Original is one video pixel per physical screen pixel, so it is
/// `1 / device_scale` logical pixels (a 1080p video takes 960 logical pixels on a 200 % screen).
pub fn size_scale(mode: WindowSize, device_scale: f64) -> Option<f64> {
    let physical = match mode {
        WindowSize::Half => 0.5,
        WindowSize::Original => 1.0,
        WindowSize::Double => 2.0,
        WindowSize::Custom => return None,
    };
    Some(physical / sane_scale(device_scale))
}

pub(super) fn sane_scale(device_scale: f64) -> f64 {
    if device_scale.is_finite() && device_scale > 0.0 {
        device_scale
    } else {
        1.0
    }
}

/// The whole logical size whose buffer (`size * device_scale`, rounded) is nearest to the `exact`
/// logical size's: on a 150 % screen 1067 logical would give 1601 device pixels for a 1600 px
/// video, so 1066 (1599) is taken instead, and sizes with an exact mapping (1920 -> 1280) keep it.
pub(super) fn snap_to_device(exact: f64, device_scale: f64) -> i32 {
    let wanted = (exact * device_scale).round();
    let low = (wanted / device_scale).floor();
    let miss = |logical: f64| ((logical * device_scale).round() - wanted).abs();
    let best = if miss(low + 1.0) < miss(low) {
        low + 1.0
    } else {
        low
    };
    best as i32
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
    let device_scale = sane_scale(device_scale);
    let (vw, vh) = (f64::from(video.0.max(1)), f64::from(video.1.max(1)));
    let (aw, ah) = (available.0.max(0), available.1.max(0));
    let minimum = (f64::from(min.0) / vw).max(f64::from(min.1) / vh);
    let maximum = (f64::from(aw) / vw).min(f64::from(ah) / vh);
    let limited = scale.max(minimum).min(maximum);
    if (limited - scale).abs() > f64::EPSILON {
        // Held by the minimum or the area: the nearest whole logical size, not device-exact.
        return ((vw * limited).round() as i32, (vh * limited).round() as i32);
    }
    (
        snap_to_device(vw * limited, device_scale).min(aw.max(1)),
        snap_to_device(vh * limited, device_scale).min(ah.max(1)),
    )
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

/// Sizes the window to each video that loads, following the "Window size" setting.
pub struct Sizing {
    /// Window size at its first paint; a different size later means the user resized it.
    pub(crate) at_first_paint: Cell<Option<(i32, i32)>>,
    /// A size was restored from the last run: the user's own.
    pub(crate) restored: bool,
    /// The size last asked by the sizing itself.
    pub(crate) last_asked: Cell<Option<(i32, i32)>>,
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
}

impl Sizing {
    /// A file loaded: sizes the window for it. `video` is the displayed size in pixels (0 for a
    /// file without video).
    pub fn load(&self, window: &adw::ApplicationWindow, video: (u32, u32), mode: WindowSize) {
        self.video.set(Some(video).filter(|v| v.0 > 0 && v.1 > 0));
        self.mode.set(mode);
        self.apply(window);
    }

    /// The picture was turned: the open video is sized again for its new shape, as for a new file.
    /// A window the user sized themselves (Custom) keeps its size, as on Windows.
    pub fn rotated(&self, window: &adw::ApplicationWindow, video: (u32, u32), mode: WindowSize) {
        self.video.set(Some(video).filter(|v| v.0 > 0 && v.1 > 0));
        self.mode.set(mode);
        if mode == WindowSize::Custom {
            // The window stays as it is, and no earlier fit is left waiting for a normal window.
            self.deferred.set(false);
        } else {
            self.apply(window);
        }
    }

    /// Picture-in-Picture ended: a fit that waited for the normal window runs now (unless the
    /// window comes back maximized, which runs it when that ends).
    pub(crate) fn pip_left(&self, window: &adw::ApplicationWindow) {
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
        let Some(video) = self.video.get() else {
            self.deferred.set(false);
            return;
        };
        if is_pip() {
            // The new shape is used when the normal window is back.
            self.deferred.set(true);
            return;
        }
        if is_audio() {
            self.deferred.set(false);
            return;
        }
        if window.is_maximized() || window.is_fullscreen() {
            self.deferred.set(true);
            log_size(format_args!("deferred until the window is normal"));
            return;
        }
        self.deferred.set(false);
        let min = (theme::MIN_CLIENT_W, theme::MIN_CLIENT_H);
        let device_scale = sane_scale(window.surface().map_or(1.0, |s| s.scale()));
        let target = match size_scale(self.mode.get(), device_scale) {
            None => {
                if self.shaped_by_user(window) {
                    return;
                }
                let Some(area) = monitor_size(window) else {
                    return;
                };
                fit_client_size(video, area, theme::FIT_FRACTION, min)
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

    /// The user has resized the window, or a size saved from an earlier run is in place.
    fn shaped_by_user(&self, window: &adw::ApplicationWindow) -> bool {
        if self.user_shaped.get() || self.restored {
            return true;
        }
        let current = (window.width(), window.height());
        let ours = [self.at_first_paint.get(), self.last_asked.get()];
        // Before the first paint nothing is known: the window is as it was built.
        let known = ours.iter().flatten().any(|size| *size == current);
        if self.at_first_paint.get().is_some() && !known {
            self.user_shaped.set(true);
        }
        self.user_shaped.get()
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
