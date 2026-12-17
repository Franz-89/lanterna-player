//! The application window: the video surface with a transparent header bar laid over it.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, glib};

use crate::theme;

pub const APP_TITLE: &str = "Lanterna";

/// Loads the stylesheet for the whole display and forces the dark style.
pub fn setup_style() {
    adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceDark);
    let Some(display) = gdk::Display::default() else { return };
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&theme::stylesheet());
    gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
}

/// Title shown for a file: its name, or the application name when there is none.
pub fn title_for(file: Option<&gtk::gio::File>) -> String {
    file.and_then(|f| f.basename())
        .map_or_else(|| APP_TITLE.to_owned(), |name| name.to_string_lossy().into_owned())
}

/// Creates and presents the window around `video`. `on_first_paint` runs once, right after the
/// window's first frame has been painted; the video is added to the window just after it.
pub fn build(
    app: &adw::Application,
    title: &str,
    video: &impl IsA<gtk::Widget>,
    on_first_paint: impl Fn() + 'static,
) -> adw::ApplicationWindow {
    let header = adw::HeaderBar::new();
    header.add_css_class("lanterna-header");
    header.set_valign(gtk::Align::Start);

    // The video surface joins the window only after the first paint: realizing it makes GTK build
    // its GL pipeline and draw a first GL frame, which in the VM kept the first paint waiting for
    // more than half a second. A black window shows meanwhile.
    let video: gtk::Widget = video.clone().upcast();
    let overlay = gtk::Overlay::new();
    overlay.add_overlay(&header);

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title(title)
        .default_width(960)
        .default_height(540)
        .content(&overlay)
        .build();
    window.add_css_class("lanterna");
    setup_fullscreen(&window, &header, &overlay);

    let fired = Rc::new(Cell::new(false));
    let on_first_paint = Rc::new(on_first_paint);
    let attach_overlay = overlay.clone();
    window.connect_map(move |window| {
        let Some(clock) = window.frame_clock() else { return };
        let (fired, on_first_paint) = (fired.clone(), on_first_paint.clone());
        let (overlay, video) = (attach_overlay.clone(), video.clone());
        clock.connect_after_paint(move |_| {
            if !fired.replace(true) {
                // Defer so the handler is not running inside the frame clock's own dispatch.
                let on_first_paint = on_first_paint.clone();
                let (overlay, video) = (overlay.clone(), video.clone());
                glib::idle_add_local_once(move || {
                    on_first_paint();
                    overlay.set_child(Some(&video));
                });
            }
        });
    });
    window.present();
    window
}

/// Fullscreen as on Windows: F11, F and Enter toggle it, Escape leaves it, and a double click on
/// the video toggles it. The header bar is hidden while fullscreen.
fn setup_fullscreen(window: &adw::ApplicationWindow, header: &adw::HeaderBar, surface: &gtk::Overlay) {
    let toggle = |window: &adw::ApplicationWindow| {
        if window.is_fullscreen() {
            window.unfullscreen();
        } else {
            window.fullscreen();
        }
    };

    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed({
        let window = window.downgrade();
        move |_, key, _, state| {
            let Some(window) = window.upgrade() else { return glib::Propagation::Proceed };
            if state.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK) {
                return glib::Propagation::Proceed;
            }
            match key {
                gdk::Key::F11 | gdk::Key::f | gdk::Key::F | gdk::Key::Return | gdk::Key::KP_Enter => toggle(&window),
                gdk::Key::Escape if window.is_fullscreen() => window.unfullscreen(),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        }
    });
    window.add_controller(keys);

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
