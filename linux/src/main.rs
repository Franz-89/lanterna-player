//! Lanterna for Linux. Usage: `lanterna [file] [--measure]`.

mod gl;
mod startup;
mod theme;
mod timing;
mod video;
mod window;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gio, glib};
use lanterna_core::Player;

use crate::startup::{Event, Startup};
use crate::video::VideoView;

/// Longest a `--measure` run with a file may take before it reports and quits.
const MEASURE_WATCHDOG: Duration = Duration::from_secs(30);

const APP_ID: &str = "io.github.franz_89.Lanterna";

/// What the running application shares between its signal handlers (main thread only).
#[derive(Clone)]
struct Session {
    startup: Rc<Startup>,
    player: Rc<RefCell<Option<Arc<Player>>>>,
    video: Rc<RefCell<Option<VideoView>>>,
}

fn main() -> glib::ExitCode {
    timing::init();
    set_locale();

    // `--measure` is ours: strip it before GApplication parses the command line.
    let mut measure = false;
    let args: Vec<String> = std::env::args()
        .filter(|arg| {
            let is_measure = arg == "--measure";
            measure |= is_measure;
            !is_measure
        })
        .collect();
    let file = args.iter().skip(1).find(|arg| !arg.starts_with('-')).map(PathBuf::from);
    let has_file = file.is_some();

    // The player thread starts here and creates the player once the window has painted.
    let startup = Rc::new(Startup::begin(file));

    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .build();
    let session = Session {
        startup: startup.clone(),
        player: Rc::default(),
        video: Rc::default(),
    };
    app.connect_startup(|_| window::setup_style());
    app.connect_activate({
        let session = session.clone();
        move |app| show(app, &session, None, measure, has_file)
    });
    app.connect_open({
        let session = session.clone();
        move |app, files, _| show(app, &session, files.first(), measure, has_file)
    });
    app.connect_shutdown(move |_| {
        // Free the renderer while the GL context still exists, then stop the player.
        if let Some(video) = session.video.take() {
            video.release();
        }
        // Before the player: the start-up thread must not create or open anything from here on.
        session.startup.quit();
        if let Some(player) = session.player.take() {
            player.shutdown();
        }
    });

    // Another instance already running means this process only forwards its file and exits.
    if app.register(gio::Cancellable::NONE).is_ok() {
        startup.decide(!app.is_remote());
    }
    app.run_with_args(&args)
}

/// libmpv refuses to run unless numbers are formatted the C way, and GTK would otherwise reset the
/// locale from the environment when it starts (possibly while the player thread is creating mpv).
fn set_locale() {
    // SAFETY: called first in `main`, before any other thread exists; the strings are NUL-terminated.
    unsafe {
        libc::setlocale(libc::LC_ALL, c"".as_ptr());
        libc::setlocale(libc::LC_NUMERIC, c"C".as_ptr());
    }
    gtk::disable_setlocale();
}

/// In measure mode a failure means nothing will ever draw: report what was reached and stop.
fn fail_measure(app: &adw::Application, measure: bool) {
    if measure {
        timing::emit();
        app.quit();
    }
}

/// Shows the window, creating it on first use; later calls (a second launch handing over a file)
/// reuse it.
fn show(app: &adw::Application, session: &Session, file: Option<&gio::File>, measure: bool, has_file: bool) {
    let title = window::title_for(file);
    if let Some(existing) = app.active_window() {
        existing.set_title(Some(&title));
        existing.present();
        if let Some(path) = file.and_then(|f| f.path()) {
            session.startup.request_open(path);
        }
        return;
    }

    let quit_app = app.clone();
    let fail_app = app.clone();
    let startup = session.startup.clone();
    let video = VideoView::new(
        move || {
            if timing::mark_first_frame() && measure {
                // Off this render: the frame is still being presented.
                let app = quit_app.clone();
                glib::idle_add_local_once(move || {
                    timing::emit();
                    app.quit();
                });
            }
        },
        move || startup.renderer_attached(),
        move |_| fail_measure(&fail_app, measure),
    );
    *session.video.borrow_mut() = Some(video.clone());

    let startup_thread = session.startup.clone();
    let quit_app = app.clone();
    let window = window::build(app, &title, video.widget(), move || {
        timing::mark_window();
        if measure && !has_file {
            // Nothing to play: report and leave without ever creating the player.
            timing::emit();
            quit_app.quit();
        } else {
            startup_thread.window_painted();
        }
    });

    if measure && has_file {
        // The measure must end even when no frame is ever drawn (no GL, a file that fails to
        // load, audio only, ...): report what was reached.
        let watchdog_app = app.clone();
        glib::timeout_add_local_once(MEASURE_WATCHDOG, move || {
            eprintln!("lanterna: --measure timed out");
            timing::emit();
            watchdog_app.quit();
        });
    }

    let session = session.clone();
    let quit_app = app.clone();
    startup::connect(move |event| match event {
        Event::Ready(player) => {
            *session.player.borrow_mut() = Some(player.clone());
            video.set_player(player);
        }
        Event::FileLoaded(info) => {
            let name = info.title.filter(|t| !t.is_empty()).unwrap_or_else(|| {
                window::title_for(Some(&gio::File::for_path(&info.path)))
            });
            window.set_title(Some(&name));
        }
        Event::StartupFailed(message) | Event::Error(message) => {
            eprintln!("lanterna: {message}");
            fail_measure(&quit_app, measure);
        }
    });
}
