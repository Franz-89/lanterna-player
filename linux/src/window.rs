//! The application window: the video surface with a transparent header bar laid over it.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, glib};
use lanterna_core::media::address;
use lanterna_core::media::profile::SessionKind;
use lanterna_core::settings::WindowSize;
use lanterna_core::{MediaInfo, MediaProfile, WindowGeometry};

use crate::app::state::Parts;
use crate::controls::layer::Layer;
use crate::empty_state::widget::Empty;
use crate::theme;

mod geometry;
mod sizing;

use crate::audio_mode::HEADER_MIN_H;
use crate::audio_mode::audio_primed;
use crate::audio_mode::audio_window_size;
use crate::pip::is_pip;
pub(crate) use geometry::*;
pub(crate) use sizing::*;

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
        .unwrap_or_else(|| address::display_name(Path::new(&info.path)))
}

/// The title of the window (and of the cast) for a file: a music file adds its artist.
pub fn window_title(info: &MediaInfo, profile: MediaProfile) -> String {
    let title = media_title(info);
    match profile.session {
        SessionKind::Music => crate::i18n::audio_window_title(&title, info.artist.as_deref()),
        SessionKind::Video | SessionKind::Picture => title,
    }
}

/// The address a GIO file stands for when it is a direct HTTP or HTTPS one (a link from a browser,
/// a launcher or `lanterna https://...`): such a file has no path, only the URI.
pub fn address_of(file: &gtk::gio::File) -> Option<PathBuf> {
    if file.path().is_some() {
        return None;
    }
    let uri = file.uri();
    address::parse(&uri).ok().map(PathBuf::from)
}

/// Title shown for a file: its name, or the application name when there is none. An address is
/// named by its last path segment, never by its user info or query.
pub fn title_for(file: Option<&gtk::gio::File>) -> String {
    if let Some(address) = file.and_then(address_of) {
        return address::display_name(&address);
    }
    file.and_then(|f| f.basename()).map_or_else(
        || APP_TITLE.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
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
    header.set_show_title(has_file);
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
    // A music file starts as the compact window: its own minimum, not the video one.
    if audio_primed() {
        window.set_size_request(
            theme::AUDIO_WINDOW_MIN_W as i32,
            audio_window_size(0, HEADER_MIN_H, None).1,
        );
    } else {
        window.set_size_request(theme::MIN_CLIENT_W, theme::MIN_CLIENT_H);
    }
    window.add_css_class("lanterna");
    let sizing = Rc::new(Sizing {
        at_first_paint: Cell::new(None),
        restored: initial.restored,
        last_asked: Cell::new(None),
        asked_from: Cell::new(None),
        user_shaped: Cell::new(false),
        video: Cell::new(None),
        mode: Cell::new(WindowSize::default()),
        deferred: Cell::new(false),
        bounds: Cell::new(None),
        widget: video.clone(),
        hold: Rc::new(Cell::new(0)),
        profile: Cell::new(MediaProfile::default()),
        keep_window: Cell::new(false),
        from_compact: Cell::new(false),
        forced_pending: Cell::new(false),
    });
    SIZING.with(|s| *s.borrow_mut() = Rc::downgrade(&sizing));
    // The compositor's own idea of the largest window, for the sizing.
    window.connect_realize({
        let sizing = Rc::downgrade(&sizing);
        move |window| {
            if let Some(toplevel) = window.surface().and_downcast::<gdk::Toplevel>() {
                let sizing = sizing.clone();
                toplevel.connect_compute_size(move |_, size| {
                    if let Some(sizing) = sizing.upgrade() {
                        let bounds = size.bounds();
                        sizing
                            .bounds
                            .set(Some(bounds).filter(|b| b.0 > 0 && b.1 > 0));
                    }
                });
            }
        }
    });
    // A fit that waited for the window to be normal runs once it is.
    let when_normal = |sizing: &Rc<Sizing>| {
        let sizing = Rc::downgrade(sizing);
        move |window: &adw::ApplicationWindow| {
            if let Some(sizing) = sizing.upgrade()
                && sizing.deferred.get()
                && !window.is_maximized()
                && !window.is_fullscreen()
            {
                let window = window.clone();
                // After the compositor's own answer to the change of state.
                glib::idle_add_local_once(move || sizing.apply(&window));
            }
        }
    };
    window.connect_fullscreened_notify({
        let sizing = Rc::downgrade(&sizing);
        move |_| {
            if let Some(sizing) = sizing.upgrade() {
                sizing.full_screen_changed();
            }
        }
    });
    window.connect_fullscreened_notify(when_normal(&sizing));
    window.connect_maximized_notify(when_normal(&sizing));
    setup_fullscreen(&window, &header, &overlay);

    let fired = Rc::new(Cell::new(false));
    let on_first_paint = Rc::new(on_first_paint);
    let attach_overlay = overlay.clone();
    let reveal_empty = empty.clone();
    let paint_sizing = sizing.clone();
    let hooked = Cell::new(false);
    window.connect_map(move |window| {
        // Every map would add one more handler to the same clock: the first paint happens once.
        if hooked.get() {
            return;
        }
        let Some(clock) = window.frame_clock() else {
            return;
        };
        hooked.set(true);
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
                    sizing.at_first_paint.set(Some(window.default_size()));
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
                if is_pip() {
                    // As on Windows, a double click on the compact window brings the big one back.
                    let _ = gtk::prelude::WidgetExt::activate_action(&window, "player.pip", None);
                } else {
                    toggle(&window);
                }
            }
        }
    });
    surface.add_controller(clicks);

    window.connect_fullscreened_notify({
        let header = header.clone();
        move |window| header.set_visible(!window.is_fullscreen() && !is_pip())
    });
}

#[cfg(test)]
mod tests;
