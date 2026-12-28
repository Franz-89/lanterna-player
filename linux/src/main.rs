//! Lanterna for Linux. Usage: `lanterna [file] [--measure]`, or a command of `lanterna --help`.

mod a11y;
mod app;
mod audio_mode;
mod cast;
mod controls;
mod dialogs;
mod draw;
mod empty_state;
mod i18n;
mod image_mode;
mod input;
mod media_session;
mod menus;
mod model_mode;
mod panels;
mod pip;
mod platform;
mod remote;
mod series;
mod speech;
mod theme;
mod tracks;
mod transcript;
mod video;
mod view360;
mod window;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use crate::app::controller::{Bridge, Controller, Update};
use crate::app::startup::{Event, Startup};
use crate::app::{controller, session_end, startup};
use crate::platform::{inhibit, logging, portal, timing};
use crate::video::VideoView;
use adw::prelude::*;
use gtk::{gio, glib};
use lanterna_core::common::window_fit::window_video_size;
use lanterna_core::media::address;
use lanterna_core::media::profile::WindowLayout;
use lanterna_core::{MediaProfile, media::formats};

/// Longest a `--measure` run with a file may take before it reports and quits.
const MEASURE_WATCHDOG: Duration = Duration::from_secs(30);

/// How long an audio file's window gets to be drawn before `--measure` reports.
const MEASURE_AUDIO_SETTLE: Duration = Duration::from_millis(400);

/// How long after the window is painted the desktop integrations start if no video frame came.
const DESKTOP_FALLBACK: Duration = Duration::from_secs(2);

const APP_ID: &str = "io.github.franz_89.lanterna-player";

/// What the running application shares between its signal handlers (main thread only).
#[derive(Clone)]
struct Session {
    startup: Rc<Startup>,
    controller: Rc<Controller>,
    video: Rc<RefCell<Option<VideoView>>>,
    /// Media controls and sleep inhibition, started once the first frame is up.
    desktop: Rc<RefCell<Option<Desktop>>>,
}

/// The parts that connect the player to the desktop session.
struct Desktop {
    mpris: media_session::Mpris,
    inhibitor: inhibit::Inhibitor,
}

/// Starts the desktop integrations (once). Not part of the start-up path: it runs after the first
/// frame, so registering on the session bus never delays it.
fn start_desktop(app: &adw::Application, session: &Session) {
    if session.desktop.borrow().is_some() {
        return;
    }
    let Some(window) = app.active_window() else {
        return;
    };
    let desktop = Desktop {
        mpris: media_session::Mpris::start(&session.controller, &window),
        inhibitor: inhibit::Inhibitor::start(app.upcast_ref(), &window, &session.controller),
    };
    *session.desktop.borrow_mut() = Some(desktop);
}

/// What the commands of a terminal take from this program.
fn command_host() -> lanterna_cli::Host {
    lanterna_cli::Host {
        libmpv: startup::libmpv_path(),
        ffmpeg: cast::find_ffmpeg(),
        open: Box::new(|files| {
            std::process::Command::new(std::env::current_exe()?)
                .args(files)
                .spawn()
                .map(drop)
        }),
    }
}

fn main() -> glib::ExitCode {
    // A command typed in a terminal runs with no window: nothing of the desktop is touched, so it
    // works over ssh and with no display.
    let mut typed = std::env::args_os().skip(1).peekable();
    if typed
        .peek()
        .is_some_and(|first| lanterna_cli::is_command(first))
    {
        std::process::exit(lanterna_cli::run(typed.collect(), command_host()));
    }

    timing::init();
    logging::init();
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
    // A file argument is a path or a URI (the desktop file passes `%U`, so a file manager sends
    // `file://...`). Only local files can be played: any other URI is reported once the window exists.
    // Several files are one playlist, in the order given.
    let given: Vec<Option<PathBuf>> = args
        .iter()
        .skip(1)
        .filter(|arg| !arg.starts_with('-'))
        .map(|arg| {
            // An existing file wins over URI parsing: `a:b.mkv` is a name, not a scheme.
            if Path::new(arg).exists() {
                Some(PathBuf::from(arg))
            } else if let Ok(address) = address::parse(arg) {
                // A direct HTTP or HTTPS address plays as it is: the core knows it by its text.
                Some(PathBuf::from(address))
            } else {
                gio::File::for_commandline_arg(arg).path()
            }
        })
        .collect();
    let has_file = !given.is_empty();
    // In the Flatpak a file from "Open with" arrives as a document portal path: use the real one.
    let files: Vec<PathBuf> = portal::host_paths(given.into_iter().flatten().collect());

    // The player thread starts here and creates the player once the window has painted.
    let (settings, config_dir, invalid_file) = controller::load_settings();
    // Before anything is built: every label is read in the active language.
    i18n::apply_setting(settings.ui_language.as_deref());
    let bridge = Bridge::new();
    let startup = Rc::new(Startup::begin(files, settings.clone(), bridge.listener()));
    let controller = Controller::new(
        bridge,
        {
            let startup = startup.clone();
            move |paths| startup.request_open(paths)
        },
        settings,
        config_dir,
        invalid_file,
        !measure,
    );

    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .build();
    let session = Session {
        startup: startup.clone(),
        controller: controller.clone(),
        video: Rc::default(),
        desktop: Rc::default(),
    };
    app.connect_startup(|_| {
        window::setup_style();
        // The window and the dash show the installed icon of the same name.
        gtk::Window::set_default_icon_name(APP_ID);
    });
    app.connect_activate({
        let session = session.clone();
        move |app| show(app, &session, &[], measure, has_file)
    });
    app.connect_open({
        let session = session.clone();
        move |app, files, _| show(app, &session, files, measure, has_file)
    });
    app.connect_shutdown(move |_| {
        // The TV stops before the process goes. On a normal close it has its own few seconds before
        // the cleanup deadline starts; when the session is ending that deadline already runs, so
        // the TV gets less and the resume position is still saved in time.
        // The phone remote goes first: nothing listens on the network once the window is closed.
        app::state::stop_remote();
        app::state::stop_cast(session_end::deadline_armed());
        // Whatever started the exit, the cleanup below has a deadline until it is done. It runs
        // before the speech cleanup too: a recognizer that does not die must not hold the exit.
        session_end::arm_deadline();
        // A conversion leaves nothing half written.
        app::state::stop_convert();
        // The recognizer of generated subtitles goes with the window.
        app::state::stop_speech();
        // The preview worker has its own mpv: stop it before anything else frees libmpv.
        app::state::stop_previews();
        if let Some(desktop) = session.desktop.take() {
            desktop.mpris.shutdown();
            desktop.inhibitor.shutdown();
        }
        // Free the renderer while the GL context still exists, then stop the player.
        if let Some(video) = session.video.take() {
            video.release();
        }
        // Before the player: the start-up thread must not create or open anything from here on.
        session.startup.quit();
        session.controller.shutdown();
        session_end::cleanup_done();
    });

    // Another instance already running means this process only forwards its file and exits.
    if app.register(gio::Cancellable::NONE).is_ok() {
        startup.decide(!app.is_remote());
        // Only the instance that stays alive persists anything: a forwarding one has stale data.
        if !app.is_remote() {
            session_end::install(&app, &controller);
        }
    }
    app.run_with_args(&args)
}

/// Runs `handler` on the main loop whenever the process gets `signal`. The glib bindings do not
/// wrap `g_unix_signal_add`, so it is called directly; the handler lives as long as the process.
pub(crate) fn on_unix_signal(signal: i32, handler: impl Fn() + 'static) {
    unsafe extern "C" fn trampoline(data: *mut std::ffi::c_void) -> std::ffi::c_int {
        // SAFETY: `data` is the leaked `Box<Box<dyn Fn()>>` made below, never freed; the source
        // is attached to the default context, so this runs on the main thread that created it.
        let handler = unsafe { &*(data as *const Box<dyn Fn()>) };
        handler();
        1 // G_SOURCE_CONTINUE
    }
    unsafe extern "C" {
        fn g_unix_signal_add(
            signum: std::ffi::c_int,
            handler: unsafe extern "C" fn(*mut std::ffi::c_void) -> std::ffi::c_int,
            user_data: *mut std::ffi::c_void,
        ) -> std::ffi::c_uint;
    }
    let data = Box::into_raw(Box::new(Box::new(handler) as Box<dyn Fn()>));
    // SAFETY: the symbol is in libglib, which is linked; `data` stays valid for the process lifetime.
    unsafe { g_unix_signal_add(signal, trampoline, data.cast()) };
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
fn show(
    app: &adw::Application,
    session: &Session,
    files: &[gio::File],
    measure: bool,
    has_file: bool,
) {
    let file = files.first();
    let title = window::title_for(file);
    if let Some(existing) = app.active_window() {
        // The title follows the file once it has loaded (a file that fails must not rename the window).
        existing.present();
        open_forwarded(&session.controller, files);
        return;
    }

    let quit_app = app.clone();
    let fail_app = app.clone();
    let (desktop_app, desktop_session) = (app.clone(), session.clone());
    let (attach_startup, attach_controller) = (session.startup.clone(), session.controller.clone());
    let video = VideoView::new(
        move || {
            app::state::first_frame_shown();
            if !measure {
                let (app, session) = (desktop_app.clone(), desktop_session.clone());
                glib::idle_add_local_once(move || start_desktop(&app, &session));
            }
            if timing::mark_first_frame() && measure {
                // Off this render: the frame is still being presented.
                let app = quit_app.clone();
                glib::idle_add_local_once(move || {
                    timing::emit();
                    app.quit();
                });
            }
        },
        move || {
            if let Some(paths) = attach_startup.renderer_attached() {
                attach_controller.open_now(paths);
            }
        },
        move |_| fail_measure(&fail_app, measure),
    );
    *session.video.borrow_mut() = Some(video.clone());

    let startup_thread = session.startup.clone();
    let quit_app = app.clone();
    let initial = window::initial_size(
        session.controller.settings().window.as_ref(),
        window::first_monitor_size(),
    );
    // A music file opens the small player window at once, so the window does not open as a big
    // video window and shrink. A video opened later gets the size the window would have had.
    let remembered_width = audio_mode::set_audio_dir(session.controller.config_dir());
    let initial = if file.and_then(|f| f.path()).is_some_and(|p| {
        MediaProfile::for_kind(formats::playback_kind_of_path(&p)).layout == WindowLayout::Compact
    }) {
        audio_mode::prime_audio(&initial, remembered_width);
        audio_mode::audio_initial(remembered_width, window::first_monitor_size())
    } else {
        initial
    };
    let (late_app, late_session) = (app.clone(), session.clone());
    let (window, sizing, parts) =
        window::build(app, &title, video.widget(), initial, has_file, move || {
            timing::mark_window();
            if !measure {
                // Nothing may ever draw a frame (the empty state): start the integrations anyway.
                let (app, session) = (late_app.clone(), late_session.clone());
                glib::timeout_add_local_once(DESKTOP_FALLBACK, move || {
                    start_desktop(&app, &session)
                });
            }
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

    // The controller keeps the controls alive, so the handle is not needed yet.
    let _controls =
        app::state::Controls::attach(&window, parts, &session.controller, video.clone());

    window.connect_close_request({
        let controller = session.controller.clone();
        move |window| {
            audio_mode::persist_audio_width();
            controller.save_on_close(window::capture_geometry(window));
            glib::Propagation::Proceed
        }
    });

    let controller = session.controller.clone();
    let size_controller = controller.clone();
    // Counts the sizings of the window: an answer of mpv that comes after a newer one is stale.
    let size_serial = Rc::new(Cell::new(0u64));
    controller.subscribe({
        let (window, quit_app) = (window.clone(), app.clone());
        move |_, update| match update {
            Update::Loaded(info) => {
                // Turned by the file's own rotation and the one remembered for it.
                let video = (info.video_width, info.video_height);
                let is_360 = info.projection.is_360();
                let coded = window_video_size(video, info.video_rotation, None, is_360);
                let serial = size_serial.get() + 1;
                size_serial.set(serial);
                let profile = MediaProfile::for_info(info);
                sizing.begin_file(profile);
                sizing.load(&window, coded, size_controller.settings().window_size);
                if !is_360 {
                    // mpv knows the displayed picture (pixel aspect ratio applied) only once the
                    // decoder is set up, a moment after the file loads: it is asked off the main
                    // loop, and the window is sized again when it differs from the coded size.
                    let (window, sizing, controller) =
                        (window.clone(), sizing.clone(), size_controller.clone());
                    let current = size_serial.clone();
                    let rotation = info.video_rotation;
                    let tries = if coded.0 > 0 && coded.1 > 0 {
                        DISPLAYED_POLLS
                    } else {
                        1
                    };
                    displayed_size_soon(
                        &size_controller,
                        info.path.clone(),
                        tries,
                        Rc::new(move |size| {
                            let shown = window_video_size(video, rotation, Some(size), false);
                            if current.get() == serial && shown != coded {
                                sizing.load(&window, shown, controller.settings().window_size);
                            }
                        }),
                    );
                }
                window.set_title(Some(&window::window_title(info, profile)));
                if measure && !profile.picture {
                    // No video frame ever comes: the compact window being drawn ends the run.
                    let quit_app = quit_app.clone();
                    glib::timeout_add_local_once(MEASURE_AUDIO_SETTLE, move || {
                        if timing::mark_first_frame() {
                            timing::emit();
                        }
                        quit_app.quit();
                    });
                }
            }
            Update::Settings => {
                sizing.mode_changed(&window, size_controller.settings().window_size)
            }
            Update::Rotated { effective, .. } => {
                // The picture changed shape: the window follows, from the size mpv reports for it
                // or, while it does not, from the size of the file turned by the new rotation.
                let Some(info) = size_controller.media() else {
                    return;
                };
                let (video, effective, is_360) = (
                    (info.video_width, info.video_height),
                    *effective,
                    info.projection.is_360(),
                );
                let serial = size_serial.get() + 1;
                size_serial.set(serial);
                let coded = window_video_size(video, effective, None, is_360);
                sizing.rotated(&window, coded, size_controller.settings().window_size);
                if !is_360 {
                    let (window, sizing, controller) =
                        (window.clone(), sizing.clone(), size_controller.clone());
                    let current = size_serial.clone();
                    displayed_size_soon(
                        &size_controller,
                        info.path.clone(),
                        1,
                        Rc::new(move |size| {
                            let shown = window_video_size(video, effective, Some(size), false);
                            if current.get() == serial && shown != coded {
                                sizing.rotated(&window, shown, controller.settings().window_size);
                            }
                        }),
                    );
                }
            }
            Update::Failed(message)
            | Update::Error(message)
            | Update::OpenFailed { message, .. }
            | Update::PlayFailed { message, .. } => {
                eprintln!("lanterna: {message}");
                fail_measure(&quit_app, measure);
            }
            _ => {}
        }
    });
    // A first launch with a file that is not local (the player opens local ones by itself).
    // The command line already handed the addresses to the player.
    let unsupported: Vec<gio::File> = files
        .iter()
        .filter(|f| f.path().is_none() && window::address_of(f).is_none())
        .cloned()
        .collect();
    if !unsupported.is_empty() {
        open_forwarded(&controller, &unsupported);
    }
    startup::connect(move |event| match event {
        Event::Ready(player) => {
            // The controller first: attaching the renderer opens the first file through its queue.
            controller.set_player(player.clone());
            video.set_player(player);
        }
        Event::StartupFailed(message) => controller.set_failed(message),
    });
}

/// Opens the files handed over by the desktop (several are one playlist) and the HTTP and HTTPS
/// addresses. Another kind of URI (a network share without a mounted path) shows the same "cannot
/// open" message as a bad file.
fn open_forwarded(controller: &Rc<Controller>, files: &[gio::File]) {
    let mut local = Vec::new();
    for file in files {
        match file.path() {
            Some(path) => local.push(path),
            None => match window::address_of(file) {
                Some(address) => local.push(address),
                None => controller.report_open_refused(format!(
                    "cannot open {}: not a local file",
                    file.uri_scheme().unwrap_or_default()
                )),
            },
        }
    }
    panels::photo_edit::open_from_desktop(controller, local);
}

/// How often and how long to wait for mpv to know the displayed size of a new file.
const DISPLAYED_POLL: Duration = Duration::from_millis(25);
const DISPLAYED_POLLS: u32 = 60;

/// Asks, off the main loop, for the displayed size of the file at `path` (mpv's size with the
/// pixel aspect ratio applied, turned by the file's rotation and the user's) until mpv knows it,
/// at most `tries` times, one answer at a time; then `found` runs with it. Nothing runs when
/// another file took over or mpv never says.
fn displayed_size_soon(
    controller: &Rc<Controller>,
    path: String,
    tries: u32,
    found: Rc<dyn Fn((u32, u32))>,
) {
    let asked = controller.clone();
    controller.read_properties(&["video-params/dw", "video-params/dh"], move |values| {
        let Some(info) = asked.media().filter(|m| m.path == path) else {
            return;
        };
        let rotation = info.video_rotation.to_string();
        let value = |i: usize| values.get(i).and_then(|v| v.as_deref());
        match parse_displayed(value(0), value(1), Some(&rotation)) {
            Some(size) => found(size),
            None if tries > 1 => {
                glib::timeout_add_local_once(DISPLAYED_POLL, move || {
                    displayed_size_soon(&asked, path, tries - 1, found)
                });
            }
            None => {}
        }
    });
}

/// `dw` and `dh` of mpv's `video-params` when both are whole numbers above zero, swapped when
/// `rotate` (degrees, clockwise; none counts as 0) is a quarter turn.
fn parse_displayed(dw: Option<&str>, dh: Option<&str>, rotate: Option<&str>) -> Option<(u32, u32)> {
    let number = |v: Option<&str>| v?.trim().parse::<u32>().ok().filter(|n| *n > 0);
    let (w, h) = (number(dw)?, number(dh)?);
    let turns = rotate
        .and_then(|r| r.trim().parse::<i64>().ok())
        .unwrap_or(0)
        .div_euclid(90);
    Some(if turns % 2 == 1 { (h, w) } else { (w, h) })
}

#[cfg(test)]
mod tests;
