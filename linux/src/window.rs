//! The application window: the video surface with a transparent header bar laid over it.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, glib};
use lanterna_core::WindowGeometry;

use crate::theme;
use crate::ui::{Empty, Layer, Parts};

pub const APP_TITLE: &str = "Lanterna";

/// Loads the stylesheet for the whole display and forces the dark style.
pub fn setup_style() {
    adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceDark);
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&theme::stylesheet());
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

/// Title of a loaded file: the one in its tags when it has one, else its name (what the window
/// shows, and what the media controls show).
pub fn media_title(info: &lanterna_core::MediaInfo) -> String {
    info.title
        .clone()
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| title_for(Some(&gtk::gio::File::for_path(&info.path))))
}

/// Title shown for a file: its name, or the application name when there is none.
pub fn title_for(file: Option<&gtk::gio::File>) -> String {
    file.and_then(|f| f.basename()).map_or_else(
        || APP_TITLE.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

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

/// Window geometry to remember, read when the window closes.
pub fn capture_geometry(window: &adw::ApplicationWindow) -> WindowGeometry {
    // The default size is the last size of the window while it was neither maximized nor fullscreen.
    geometry_to_save(window.default_size(), window.is_maximized())
}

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

/// Fits the window to the first video, once, unless the user got there first.
pub struct Sizing {
    /// Window size at its first paint; a different size later means the user resized it.
    at_first_paint: Cell<Option<(i32, i32)>>,
    restored: bool,
    done: Cell<bool>,
}

impl Sizing {
    /// Resizes `window` so the video (`video` pixels) fills 70 % of the monitor, once. Nothing
    /// happens for a restored size, a resized, maximized or fullscreen window, or a file without video.
    pub fn fit_to_video(&self, window: &adw::ApplicationWindow, video: (u32, u32)) {
        if video.0 == 0 || video.1 == 0 || self.done.replace(true) {
            return;
        }
        if self.restored || window.is_maximized() || window.is_fullscreen() {
            return;
        }
        if self
            .at_first_paint
            .get()
            .is_some_and(|first| first != (window.width(), window.height()))
        {
            return;
        }
        let Some(area) = monitor_size(window) else {
            return;
        };
        let min = (theme::MIN_CLIENT_W, theme::MIN_CLIENT_H);
        let (w, h) = fit_client_size(video, area, theme::FIT_FRACTION, min);
        window.set_default_size(w, h);
    }
}

/// Size of the monitor the window is on, in logical pixels. GDK on Wayland offers no work area
/// (panels excluded), so the whole monitor is used.
fn monitor_size(window: &adw::ApplicationWindow) -> Option<(i32, i32)> {
    let surface = window.surface()?;
    let monitor = surface.display().monitor_at_surface(&surface)?;
    let g = monitor.geometry();
    Some((g.width(), g.height()))
}

/// Creates and presents the window around `video`. `on_first_paint` runs once, right after the
/// window's first frame has been painted; the video is added to the window just after it. The
/// returned parts are what the controls attach to.
pub fn build(
    app: &adw::Application,
    title: &str,
    video: &impl IsA<gtk::Widget>,
    initial: Initial,
    has_file: bool,
    on_first_paint: impl Fn() + 'static,
) -> (adw::ApplicationWindow, Rc<Sizing>, Parts) {
    let header = adw::HeaderBar::new();
    header.add_css_class("lanterna-header");
    header.set_valign(gtk::Align::Start);

    // The video surface joins the window only after the first paint: realizing it makes GTK build
    // its GL pipeline and draw a first GL frame, which in the VM kept the first paint waiting for
    // more than half a second. A black window shows meanwhile.
    let video: gtk::Widget = video.clone().upcast();
    let overlay = gtk::Overlay::new();
    // The controls layer goes under the header bar, which fades with it.
    // The empty state (no file yet) is under the controls layer, which draws its error messages.
    let empty = Empty::new();
    empty.set_shown(!has_file);
    overlay.add_overlay(&empty);
    let layer = Layer::new();
    overlay.add_overlay(&layer);
    overlay.add_overlay(&header);

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title(title)
        .default_width(initial.width)
        .default_height(initial.height)
        .maximized(initial.maximized)
        .content(&overlay)
        .build();
    window.set_size_request(theme::MIN_CLIENT_W, theme::MIN_CLIENT_H);
    window.add_css_class("lanterna");
    let sizing = Rc::new(Sizing {
        at_first_paint: Cell::new(None),
        restored: initial.restored,
        done: Cell::new(false),
    });
    setup_fullscreen(&window, &header, &overlay);

    let fired = Rc::new(Cell::new(false));
    let on_first_paint = Rc::new(on_first_paint);
    let attach_overlay = overlay.clone();
    let reveal_empty = empty.clone();
    let paint_sizing = sizing.clone();
    window.connect_map(move |window| {
        let Some(clock) = window.frame_clock() else {
            return;
        };
        let (window, sizing) = (window.clone(), paint_sizing.clone());
        let (fired, on_first_paint) = (fired.clone(), on_first_paint.clone());
        let (overlay, video) = (attach_overlay.clone(), video.clone());
        let empty = reveal_empty.clone();
        clock.connect_after_paint(move |_| {
            if !fired.replace(true) {
                // Defer so the handler is not running inside the frame clock's own dispatch.
                let on_first_paint = on_first_paint.clone();
                let (overlay, video) = (overlay.clone(), video.clone());
                let empty = empty.clone();
                let (window, sizing) = (window.clone(), sizing.clone());
                glib::idle_add_local_once(move || {
                    sizing
                        .at_first_paint
                        .set(Some((window.width(), window.height())));
                    on_first_paint();
                    overlay.set_child(Some(&video));
                    empty.reveal();
                });
            }
        });
    });
    window.present();
    (
        window,
        sizing,
        Parts {
            overlay,
            header,
            layer,
            empty,
        },
    )
}

/// Fullscreen as on Windows: a double click on the video toggles it (the keys are in the input map)
/// and the header bar is hidden while fullscreen.
fn setup_fullscreen(
    window: &adw::ApplicationWindow,
    header: &adw::HeaderBar,
    surface: &gtk::Overlay,
) {
    let toggle = |window: &adw::ApplicationWindow| {
        if window.is_fullscreen() {
            window.unfullscreen();
        } else {
            window.fullscreen();
        }
    };

    let clicks = gtk::GestureClick::new();
    clicks.set_button(gdk::BUTTON_PRIMARY);
    clicks.connect_pressed({
        let window = window.downgrade();
        move |_, presses, _, _| {
            if presses == 2
                && let Some(window) = window.upgrade()
            {
                toggle(&window);
            }
        }
    });
    surface.add_controller(clicks);

    window.connect_fullscreened_notify({
        let header = header.clone();
        move |window| header.set_visible(!window.is_fullscreen())
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: (i32, i32) = (480, 270);

    #[test]
    fn fits_a_video_to_seventy_percent() {
        // 1080p on a 1920x1080 monitor: 70 % of each side.
        assert_eq!(
            fit_client_size((1920, 1080), (1920, 1080), 0.7, MIN),
            (1344, 756)
        );
        // Portrait video: 425 wide would be under the minimum, so it is raised to 480 (as on Windows).
        assert_eq!(
            fit_client_size((1080, 1920), (1920, 1080), 0.7, MIN),
            (480, 853)
        );
        // Ultra wide video: limited by the width.
        assert_eq!(
            fit_client_size((2560, 1080), (1920, 1080), 0.7, MIN),
            (1344, 567)
        );
    }

    #[test]
    fn small_video_is_not_enlarged_beyond_the_screen_share_but_not_below_the_minimum() {
        // A 320x180 clip still opens at 70 % of the screen (the fit scales up).
        assert_eq!(
            fit_client_size((320, 180), (1920, 1080), 0.7, MIN),
            (1344, 756)
        );
        // A tiny screen: raised to the minimum on the limiting side, then capped by the screen.
        assert_eq!(
            fit_client_size((1920, 1080), (600, 340), 0.7, MIN),
            (480, 270)
        );
        assert_eq!(
            fit_client_size((1920, 1080), (400, 200), 0.7, MIN),
            (400, 200)
        );
    }

    #[test]
    fn uses_the_saved_size_when_usable() {
        let saved = WindowGeometry {
            x: 0,
            y: 0,
            width: 800,
            height: 450,
            maximized: true,
        };
        assert_eq!(
            initial_size(Some(&saved), None),
            Initial {
                width: 800,
                height: 450,
                maximized: true,
                restored: true
            }
        );
        let default = Initial {
            width: 1280,
            height: 720,
            maximized: false,
            restored: false,
        };
        assert_eq!(initial_size(None, None), default);
        // Below the minimum, or absurd: ignored.
        assert_eq!(
            initial_size(
                Some(&WindowGeometry {
                    width: 479,
                    ..saved
                }),
                None
            ),
            default
        );
        assert_eq!(
            initial_size(
                Some(&WindowGeometry {
                    height: 269,
                    ..saved
                }),
                None
            ),
            default
        );
        assert_eq!(
            initial_size(
                Some(&WindowGeometry {
                    width: 100_000,
                    ..saved
                }),
                None
            ),
            default
        );
        assert!(
            initial_size(
                Some(&WindowGeometry {
                    width: 480,
                    height: 270,
                    ..saved
                }),
                None
            )
            .restored
        );
        // A small screen shrinks the default, keeping 16:9; a big one leaves it alone.
        let small = initial_size(None, Some((1280, 800)));
        assert_eq!(
            (small.width, small.height, small.restored),
            (896, 504, false)
        );
        assert_eq!(initial_size(None, Some((3840, 2160))), default);
    }

    #[test]
    fn saves_size_without_a_position() {
        let g = geometry_to_save((1000, 600), false);
        assert_eq!(
            (g.x, g.y, g.width, g.height, g.maximized),
            (0, 0, 1000, 600, false)
        );
        assert_eq!(geometry_to_save((0, -5), true).width, 1);
    }
}
