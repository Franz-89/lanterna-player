//! Lanterna for Linux. Usage: `lanterna [file] [--measure]`.

mod theme;
mod timing;
mod window;

use adw::prelude::*;
use gtk::{gio, glib};

const APP_ID: &str = "io.github.franz_89.Lanterna";

fn main() -> glib::ExitCode {
    timing::init();

    // `--measure` is ours: strip it before GApplication parses the command line.
    let mut measure = false;
    let args: Vec<String> = std::env::args()
        .filter(|arg| {
            let is_measure = arg == "--measure";
            measure |= is_measure;
            !is_measure
        })
        .collect();
    let has_file = args.len() > 1;

    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .build();
    app.connect_startup(|_| window::setup_style());
    app.connect_activate(move |app| show(app, None, measure, has_file));
    app.connect_open(move |app, files, _| show(app, files.first(), measure, has_file));
    app.run_with_args(&args)
}

/// Shows the window, creating it on first use; later calls (a second launch handing over a file)
/// reuse it.
fn show(app: &adw::Application, file: Option<&gio::File>, measure: bool, has_file: bool) {
    let title = window::title_for(file);
    if let Some(existing) = app.active_window() {
        existing.set_title(Some(&title));
        existing.present();
        return;
    }
    let quit_app = app.clone();
    window::build(app, &title, move || {
        timing::mark_window();
        if measure {
            timing::emit();
            if !has_file {
                quit_app.quit();
            }
        }
    });
}
