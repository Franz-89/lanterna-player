//! The application window: a black surface with a transparent header bar laid over it.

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

/// Creates and presents the window. `on_first_paint` runs once, right after the window's first
/// frame has been painted.
pub fn build(app: &adw::Application, title: &str, on_first_paint: impl Fn() + 'static) -> adw::ApplicationWindow {
    let surface = gtk::Box::new(gtk::Orientation::Vertical, 0);
    surface.add_css_class("lanterna-surface");
    surface.set_hexpand(true);
    surface.set_vexpand(true);

    let header = adw::HeaderBar::new();
    header.add_css_class("lanterna-header");
    header.set_valign(gtk::Align::Start);

    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&surface));
    overlay.add_overlay(&header);

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title(title)
        .default_width(960)
        .default_height(540)
        .content(&overlay)
        .build();
    window.add_css_class("lanterna");

    let fired = Rc::new(Cell::new(false));
    let on_first_paint = Rc::new(on_first_paint);
    window.connect_map(move |window| {
        let Some(clock) = window.frame_clock() else { return };
        let (fired, on_first_paint) = (fired.clone(), on_first_paint.clone());
        clock.connect_after_paint(move |_| {
            if !fired.replace(true) {
                // Defer so the handler is not running inside the frame clock's own dispatch.
                let on_first_paint = on_first_paint.clone();
                glib::idle_add_local_once(move || on_first_paint());
            }
        });
    });
    window.present();
    window
}
