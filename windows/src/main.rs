//! Lanterna for Windows: a native video player built on `lanterna-core` (libmpv), with an
//! interface drawn on DirectComposition / Direct2D / DirectWrite.
//!
//! Usage: `lanterna.exe [file ...]`. Developer switches: `--measure` (print startup timings and
//! quit), `--profile-dir <dir>` (keep settings, resume data and caches there), `--verbose`
//! (log everything), `--mpv-opt key=value`, `--dpi <n>` (draw at another scale). Debug builds
//! also take `--models-dir <dir>` (where the speech models go; with `--profile-dir` alone they
//! and the generated subtitles stay inside the profile).

#![windows_subsystem = "windows"]

mod app;
mod cast;
mod confirm;
mod credential;
mod dialogs;
mod download;
mod engine;
mod firewall;
mod input;
mod logging;
mod look360;
mod menu;
mod single;
mod smtc;
mod speech;
mod taskbar;
mod timing;
mod ui;
mod uia;
mod update;
mod util;
mod window;
mod wndproc;

use std::path::PathBuf;
use std::sync::Arc;

use lanterna_core::{Dirs, Settings, default_dirs};
use lanterna_kit::{strings, theme};
use windows::Win32::Foundation::HINSTANCE;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Shell::DragAcceptFiles;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, SW_SHOW, SW_SHOWMAXIMIZED, SetForegroundWindow, SetTimer, ShowWindow, TranslateMessage,
};
use windows::Win32::Graphics::Gdi::UpdateWindow;

use crate::app::{App, AppInit, Options, TIMER_MEASURE_LIMIT};
use crate::engine::{BootParams, CoreEvent, Engine, Events};

#[derive(Default)]
struct Args {
    files: Vec<PathBuf>,
    measure: bool,
    verbose: bool,
    profile_dir: Option<PathBuf>,
    /// Debug builds: the folder of the speech models (so a test never touches the real one).
    #[cfg(debug_assertions)]
    models_dir: Option<PathBuf>,
    mpv_options: Vec<(String, String)>,
    dpi: Option<u32>,
    /// Debug builds: show the confirmation dialogs and quit.
    #[cfg(debug_assertions)]
    debug_ask: bool,
    /// Debug builds: interface language of `--debug-ask`.
    #[cfg(debug_assertions)]
    debug_lang: Option<String>,
}

impl Args {
    fn parse(args: impl Iterator<Item = std::ffi::OsString>) -> Args {
        let mut out = Args::default();
        let mut it = args;
        while let Some(a) = it.next() {
            match a.to_string_lossy().as_ref() {
                "--measure" => out.measure = true,
                "--verbose" => out.verbose = true,
                #[cfg(debug_assertions)]
                "--debug-ask" => out.debug_ask = true,
                #[cfg(debug_assertions)]
                "--debug-lang" => out.debug_lang = it.next().and_then(|v| v.into_string().ok()),
                "--profile-dir" => out.profile_dir = it.next().map(PathBuf::from),
                #[cfg(debug_assertions)]
                "--models-dir" => out.models_dir = it.next().map(PathBuf::from),
                "--dpi" => out.dpi = it.next().and_then(|v| v.to_string_lossy().parse().ok()).filter(|d| (48..=480).contains(d)),
                "--mpv-opt" => {
                    if let Some(kv) = it.next().and_then(|v| v.into_string().ok())
                        && let Some((k, v)) = kv.split_once('=')
                    {
                        out.mpv_options.push((k.to_string(), v.to_string()));
                    }
                }
                s if s.starts_with("--") => {}
                _ => out.files.push(PathBuf::from(a)),
            }
        }
        out
    }
}

fn main() {
    timing::init();
    // Names the process for the taskbar and the media flyout; must match the Start menu shortcut.
    unsafe {
        let id = util::wide(util::APP_USER_MODEL_ID);
        let _ = windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(windows::core::PCWSTR(id.as_ptr()));
    }
    let args = Args::parse(std::env::args_os().skip(1));
    #[cfg(debug_assertions)]
    if args.debug_ask {
        strings::set_language(util::interface_language(args.debug_lang.as_deref()).0);
        confirm::debug_show();
        return;
    }
    // A second launch hands its selection to the running window before loading anything.
    let instance_key = single::instance_key(args.profile_dir.as_deref());
    let _instance = if args.measure {
        None
    } else {
        match single::claim(instance_key, &args.files) {
            single::Role::HandedOff => return,
            single::Role::Primary(guard) => guard,
        }
    };
    // Start loading libmpv on a background thread before anything else; the window is created
    // meanwhile and the player is built from the same thread once the window exists.
    let libmpv = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("libmpv-2.dll")))
        .unwrap_or_else(|| PathBuf::from("libmpv-2.dll"));
    let events = Events::new();
    let (engine, boot_tx) = engine::start(libmpv.clone(), Arc::clone(&events));

    let dirs = match &args.profile_dir {
        Some(d) => Dirs { config_dir: d.clone(), data_dir: d.clone() },
        None => default_dirs(),
    };
    logging::init(dirs.data_dir.clone(), args.verbose);
    let language = util::os_language();
    let settings = Settings::load_with_language(&dirs.config_dir, language.as_deref()).unwrap_or_else(|e| {
        log::warn!("cannot load settings: {e}");
        Settings::for_language(language.as_deref())
    });
    // Before any window, menu or text exists: setting, installer value, Windows languages, English.
    let (lang, source) = util::interface_language(settings.ui_language.as_deref());
    strings::set_language(lang);
    log::info!("interface language: {} (from {})", lang.code(), source.label());

    if let Err(e) = run(args, dirs, settings, libmpv, engine, events, boot_tx) {
        log::error!("fatal: {e}");
    }
}

/// Runs the saved-keys cleanup. Only a successful cleanup of the real legacy namespace (`real`) is
/// remembered in the settings: a test-prefix run must not stop a later real cleanup.
fn run_credential_cleanup(events: &Events, real: bool, cleanup: impl FnOnce() -> Result<usize, u32>) {
    match cleanup() {
        Ok(count) => {
            log::info!("credentials cleanup: removed {count} legacy key(s)");
            if real {
                events.push(CoreEvent::CredentialsCleaned);
            }
        }
        Err(code) => {
            log::warn!("credentials cleanup failed (win32 error {code}); will retry on next start");
        }
    }
}

fn run(
    args: Args,
    dirs: Dirs,
    settings: Settings,
    libmpv: PathBuf,
    engine: Engine,
    events: Arc<Events>,
    boot_tx: std::sync::mpsc::Sender<BootParams>,
) -> windows::core::Result<()> {
    // SAFETY: standard Win32 start-up on the main thread; all handles are owned by this thread.
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None)?.into();
        // UI Automation providers and the shell integrations expect an apartment on the UI thread.
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        taskbar::register_messages();
        window::register_classes(hinst, Some(wndproc::wndproc))?;
        let placement = window::initial_placement(settings.window.as_ref(), GetDpiForSystem());
        let (hwnd, container) = window::create_windows(hinst, &placement)?;
        single::tag_window(hwnd, single::instance_key(args.profile_dir.as_deref()));
        events.set_hwnd(hwnd);
        let starts_with_media = !args.files.is_empty();
        let _ = boot_tx.send(BootParams {
            wid: container.0 as i64,
            settings: settings.clone(),
            config_dir: dirs.config_dir.clone(),
            data_dir: dirs.data_dir.clone(),
            files: args.files,
            mpv_options: args.mpv_options.clone(),
        });

        let measure = args.measure;
        // A debug build without a test prefix gets an empty prefix and cleans nothing.
        let prefix = credential::legacy_prefix();
        if !settings.credentials_cleaned && !measure && !prefix.is_empty() {
            let cleanup_events = Arc::clone(&events);
            let real = prefix == credential::LEGACY_TARGET;
            let spawned = std::thread::Builder::new().name("lanterna-cred-cleanup".into()).spawn(move || {
                run_credential_cleanup(&cleanup_events, real, || credential::delete_legacy_credentials(&prefix));
            });
            if let Err(e) = spawned {
                log::warn!("cannot start credentials cleanup thread: {e}");
            }
        }
        #[cfg(debug_assertions)]
        let models_override = args.models_dir.clone();
        #[cfg(not(debug_assertions))]
        let models_override = None;
        let speech_dirs = speech::Dirs::resolve(&dirs.data_dir, args.profile_dir.is_some(), models_override);
        let win = window::WindowState::new(settings.window.is_some());
        app::install(App::new(AppInit {
            hwnd,
            container,
            opts: Options { starts_with_media, measure, dpi_override: args.dpi },
            settings,
            config_dir: dirs.config_dir,
            data_dir: dirs.data_dir,
            speech_dirs,
            libmpv,
            engine,
            events,
            win,
        }));

        let _ = ShowWindow(hwnd, if placement.maximized { SW_SHOWMAXIMIZED } else { SW_SHOW });
        let _ = UpdateWindow(hwnd);
        timing::mark_window();
        DragAcceptFiles(hwnd, true);
        let _ = app::with_app(App::init_ui);
        if measure {
            SetTimer(Some(hwnd), TIMER_MEASURE_LIMIT, 25_000, None);
        }
        let _ = SetForegroundWindow(hwnd);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let exit_update = app::take().map(|app| {
            let info = app.exit_update_info();
            drop(app);
            info
        });
        if com {
            CoUninitialize();
        }
        if let Some((data_dir, enabled, false)) = exit_update {
            update::install_on_exit(&data_dir, enabled);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_all_media_arguments_in_order() {
        let args = Args::parse(["z.mp4", "--dpi", "192", "a file.mkv", "b.flac"].map(Into::into).into_iter());
        assert_eq!(args.files, ["z.mp4", "a file.mkv", "b.flac"].map(PathBuf::from));
        assert_eq!(args.dpi, Some(192));
    }

    #[test]
    fn credential_cleanup_sends_event_only_on_success() {
        let events = Events::new();
        run_credential_cleanup(&events, true, || Err(5));
        assert!(events.drain().is_empty());

        run_credential_cleanup(&events, true, || Ok(2));
        assert!(matches!(events.drain().as_slice(), [CoreEvent::CredentialsCleaned]));

        run_credential_cleanup(&events, false, || Ok(1));
        assert!(events.drain().is_empty(), "a test-prefix cleanup is never remembered");
    }
}
