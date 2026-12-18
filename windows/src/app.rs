//! Application state and behaviour. The window procedure (`wndproc.rs`) translates Win32
//! messages into calls on [`App`]; everything here runs on the UI thread.

use std::cell::{Cell, OnceCell, RefCell};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use lanterna_core::{EndReason, MediaInfo, PlaybackState, Projection, ProjectionOverride, Repeat, SeekPrecision, Settings, TrackKind, ViewState};
use lanterna_core::formats::MediaKind;
use lanterna_core::settings::WindowSize;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::ExitProcess;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetDoubleClickTime, GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VIRTUAL_KEY,
    VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, IsIconic, KillTimer, MoveWindow, PostMessageW, SM_CXDRAG, SM_CYDRAG, SW_HIDE, SWP_NOACTIVATE, SWP_NOZORDER,
    SetTimer, SetWindowPos, SetWindowTextW, ShowWindow, WM_APP, WM_CLOSE,
};
use windows::core::PCWSTR;

use crate::dialogs::{self, PickKind};
use crate::engine::{CoreEvent, Engine, Events};
use crate::input::{self, Command, Mods};
use crate::look360::{Inertia, Sample};
use crate::menu::{self, Aspect};
use crate::strings::{self, Key};
use crate::theme;
use crate::timing;
use crate::ui::anim::{Animator, Target};
use crate::ui::bottom_bar::BarView;
use crate::ui::thumb::{CoverArt, ThumbRequest, ThumbResult, ThumbWorker};
use crate::ui::widgets::WidgetId;
use crate::ui::{TooltipView, Ui};
use crate::util::{fmt_time, wide};
use crate::window::{self, WindowState};

mod integrations;
mod language;
mod osd;
mod audio;
mod cast_ui;
mod look_ui;
mod menu_ui;
mod preferences;
mod playlist_ui;
mod recent_ui;
mod pip;
mod about_ui;
mod settings_ui;
mod shortcuts_ui;
mod speech_ui;
mod auto_translate_ui;
mod translate_ui;
mod uia_bridge;

use self::osd::Osd;
pub(crate) use self::preferences::AbLoop;

fn video_dimensions(info: &MediaInfo) -> (u32, u32) {
    if matches!(info.video_rotation, 90 | 270) {
        (info.video_height, info.video_width)
    } else {
        (info.video_width, info.video_height)
    }
}

/// A file was chosen in the open dialog.
pub const WM_FILE_PICKED: u32 = WM_APP + 2;
/// A thumbnail is ready.
pub const WM_THUMB: u32 = WM_APP + 3;
/// Another instance asked this one to open a file or come forward.
pub const WM_EXTERNAL_REQUEST: u32 = WM_APP + 4;
/// The context menu was requested; it is shown from the message loop, outside any state borrow.
pub const WM_MENU_REQUEST: u32 = WM_APP + 6;
pub const WM_RECENT_THUMBS: u32 = WM_APP + 8;

pub const TIMER_ANIM: usize = 1;
pub const TIMER_IDLE: usize = 2;
pub const TIMER_CLICK: usize = 3;
pub const TIMER_OSD: usize = 4;
pub const TIMER_THUMB: usize = 5;
pub const TIMER_MEASURE: usize = 6;
pub const TIMER_MEASURE_LIMIT: usize = 7;
pub const TIMER_INTEGRATE: usize = 8;
pub const TIMER_UPDATE: usize = 9;
/// First and then periodic search for TVs.
pub const TIMER_CAST_SEARCH: usize = 10;
/// Once a second while casting: hints and stop detection.
pub const TIMER_CAST_TICK: usize = 11;
/// A quiet moment after the last audio or subtitle track change: the TV is loaded again then.
pub const TIMER_CAST_RECAST: usize = 12;
pub const TIMER_WORKING: usize = 13;

/// Frame interval while something animates.
const ANIM_INTERVAL_MS: u32 = 16;
const WORKING_INTERVAL_MS: u32 = 33;

pub struct Options {
    pub starts_with_media: bool,
    pub measure: bool,
    pub dpi_override: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Drag {
    None,
    Seek,
    Volume,
}

#[derive(Clone, Copy)]
struct VideoFit {
    size: (u32, u32),
    center_on_monitor: bool,
}

/// Left button pressed on the video, not yet a click or a window drag.
#[derive(Debug, Clone, Copy)]
struct VideoPress {
    x: i32,
    y: i32,
}

/// A drag that looks around a 360 video.
#[derive(Debug)]
struct LookDrag {
    /// Last pointer position handled.
    last: (i32, i32),
    /// Recent movements, for the release speed.
    samples: Vec<Sample>,
}

/// Everything `App::new` needs from `main`.
pub struct AppInit {
    pub hwnd: HWND,
    pub container: HWND,
    pub opts: Options,
    pub settings: Settings,
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub speech_dirs: crate::speech::Dirs,
    pub libmpv: PathBuf,
    pub engine: Engine,
    pub events: Arc<Events>,
    pub win: WindowState,
}

pub struct App {
    pub hwnd: HWND,
    container: HWND,
    opts: Options,
    settings: Settings,
    config_dir: PathBuf,
    data_dir: PathBuf,
    libmpv: PathBuf,
    thumb_dir: PathBuf,
    registry_auto_update: OnceCell<Option<bool>>,
    startup_version_checked: bool,
    update_checked: bool,
    /// State of the manual check for updates (settings panel).
    update_check: crate::ui::settings_panel::UpdateCheckStatus,
    /// A manual check downloaded an installer: it runs on exit even with automatic updates off.
    manual_update_ready: bool,
    engine: Engine,
    events: Arc<Events>,
    ui: Option<Ui>,
    rebuild_pending: bool,
    needs_commit: bool,
    dirty_bar: bool,
    dirty_empty: bool,
    scale: f32,
    anim: Animator,
    anim_timer: bool,
    working_timer: bool,
    win: WindowState,
    audio_resize_start: Option<u32>,
    center_first_video: bool,
    /// A fit inherited from an audio-to-video transition that waits for the window to restore.
    video_fit_pending: Option<VideoFit>,
    integrations: integrations::Integrations,
    language_updates: language::LanguageUpdates,
    /// The TVs found and the cast mode.
    cast: crate::cast::CastState,
    /// Generated subtitles: the run in progress and the track it feeds.
    speech: speech_ui::SpeechUi,
    auto: auto_translate_ui::AutoUi,
    translate: translate_ui::TranslateUi,

    // context menu, overlays and window modes
    pending_menu: Option<menu::Anchor>,
    menu_open: bool,
    repeat: Repeat,
    ab_loop: AbLoop,
    shuffled: bool,
    fill_screen: bool,
    devices: preferences::Devices,
    recent: recent_ui::History,
    aspect: Aspect,
    topmost: bool,
    /// A side panel is open (the settings, or the About panel when `about_open`).
    settings_open: bool,
    about_open: bool,
    /// The keyboard shortcuts panel takes the overlay slot (F1).
    shortcuts_open: bool,
    playlist_open: bool,
    dirty_settings: bool,
    /// Name of the subtitle file loaded from disk (its track is not in the file's own track list).

    // playback model
    st: PlaybackState,
    file_prefs: lanterna_core::FilePrefs,
    info: Option<MediaInfo>,
    has_media: bool,
    loading: bool,
    engine_ready: bool,
    folder: Option<(usize, usize)>,
    show_remaining: bool,
    title: String,

    // controls and pointer
    controls_visible: bool,
    /// Last subtitle inset sent to mpv: (inset px, window height px).
    sub_inset: (Option<u32>, u32),
    last_activity: Instant,
    mouse: (i32, i32),
    mouse_inside: bool,
    leave_tracked: bool,
    hover: Option<WidgetId>,
    pressed: Option<WidgetId>,
    drag: Drag,
    press: Option<VideoPress>,
    ignore_next_up: bool,
    focus: Option<WidgetId>,
    scrub: Option<f64>,
    seek_shown: Option<(f64, Instant)>,
    osd_alpha: f32,
    osd_message: Option<Osd>,
    glyph_progress: f32,

    // thumbnails
    thumbs: Option<ThumbWorker>,
    cover: Option<Arc<CoverArt>>,
    thumb_wanted: Option<f64>,
    thumb_shown_for: Option<f64>,
    last_tooltip: Option<TooltipView>,

    // 360 video
    projection: Projection,
    /// The manual 360 choice of the menu for the current file.
    proj_choice: Option<ProjectionOverride>,
    look: Option<LookDrag>,
    inertia: Option<Inertia>,
    inertia_t: Instant,
    /// Start and end of the running animated reset of the view.
    view_reset: Option<(ViewState, ViewState)>,
    /// The left button went down on the orient.
    orient_pressed: bool,
    /// Origin of the seconds in drag samples.
    epoch: Instant,

    shutting_down: bool,
    closing_engine: bool,
    closing_recent: bool,
    /// Set by input handling; the window procedure starts the (modal) window drag after the handler returns.
    pub pending_window_drag: Option<(i32, i32)>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static DEFERRED: Cell<u32> = const { Cell::new(0) };
}

/// Work that arrived while the application state was borrowed and runs right after.
pub const DEFER_SIZE: u32 = 1;

/// Why [`with_app`] could not run its closure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unavailable {
    NotInstalled,
    /// A handler is running further up the stack (a message sent to ourselves).
    Busy,
}

pub fn install(app: App) {
    APP.with(|a| *a.borrow_mut() = Some(app));
}

pub fn take() -> Option<App> {
    APP.with(|a| a.borrow_mut().take())
}

pub fn defer(flag: u32) {
    DEFERRED.with(|d| d.set(d.get() | flag));
}

/// Runs `f` on the application state. Re-entrant calls are refused instead of aliasing the state.
/// `ENDSESSION_CLOSEAPP`: a Restart Manager request to close the application.
pub const ENDSESSION_CLOSEAPP: u32 = 0x1;

/// What to do when `WM_ENDSESSION` says the session is ending.
#[derive(Debug, PartialEq, Eq)]
pub enum EndSessionAction {
    /// Save everything; the system ends the process itself.
    Save,
    /// Save everything, then close the window as usual (Restart Manager).
    SaveAndClose,
}

pub fn end_session_action(flags: u32) -> EndSessionAction {
    if flags & ENDSESSION_CLOSEAPP != 0 { EndSessionAction::SaveAndClose } else { EndSessionAction::Save }
}

pub fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Result<R, Unavailable> {
    APP.with(|cell| {
        let mut guard = cell.try_borrow_mut().map_err(|_| Unavailable::Busy)?;
        let app = guard.as_mut().ok_or(Unavailable::NotInstalled)?;
        let result = f(app);
        loop {
            let flags = DEFERRED.with(|d| d.replace(0));
            if flags == 0 {
                break;
            }
            if flags & DEFER_SIZE != 0 {
                app.on_size();
            }
        }
        Ok(result)
    })
}

fn is_device_lost(code: windows::core::HRESULT) -> bool {
    // DXGI_ERROR_DEVICE_REMOVED, DEVICE_HUNG, DEVICE_RESET and D2DERR_RECREATE_TARGET.
    matches!(code.0 as u32, 0x887A0005 | 0x887A0006 | 0x887A0007 | 0x8899000C)
}

fn local_timestamp() -> String {
    // SAFETY: no arguments; returns a plain struct.
    let t = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

fn sanitize_file_name(s: &str) -> String {
    let cleaned: String = s.chars().map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '_' } else { c }).collect();
    let trimmed = cleaned.trim().trim_end_matches('.').to_string();
    trimmed.chars().take(60).collect::<String>().trim().to_string()
}

impl App {
    pub fn new(init: AppInit) -> App {
        let AppInit { hwnd, container, opts, settings, config_dir, data_dir, speech_dirs, libmpv, engine, events, win } = init;
        let loading = opts.starts_with_media;
        let dpi = opts.dpi_override.unwrap_or_else(|| window::dpi_of(hwnd));
        let center_first_video = settings.window.is_none();
        App {
            hwnd,
            container,
            opts,
            settings,
            config_dir,
            data_dir: data_dir.clone(),
            libmpv,
            thumb_dir: data_dir.join("thumbnails"),
            registry_auto_update: OnceCell::new(),
            startup_version_checked: false,
            update_checked: false,
            update_check: crate::ui::settings_panel::UpdateCheckStatus::Idle,
            manual_update_ready: false,
            engine,
            events,
            ui: None,
            rebuild_pending: false,
            needs_commit: false,
            dirty_bar: true,
            dirty_empty: true,
            scale: dpi as f32 / 96.0,
            anim: Animator::default(),
            anim_timer: false,
            working_timer: false,
            win,
            audio_resize_start: None,
            center_first_video,
            video_fit_pending: None,
            integrations: integrations::Integrations::default(),
            language_updates: language::LanguageUpdates::default(),
            cast: crate::cast::CastState::new(),
            speech: speech_ui::SpeechUi::new(speech_dirs),
            auto: auto_translate_ui::AutoUi::default(),
            translate: translate_ui::TranslateUi::new(),
            pending_menu: None,
            menu_open: false,
            repeat: Repeat::Off,
            ab_loop: AbLoop::Off,
            shuffled: false,
            fill_screen: false,
            devices: preferences::Devices::default(),
            recent: recent_ui::History::default(),
            aspect: Aspect::Auto,
            topmost: false,
            settings_open: false,
            about_open: false,
            shortcuts_open: false,
            playlist_open: false,
            dirty_settings: false,
            st: PlaybackState { speed: 1.0, ..PlaybackState::default() },
            file_prefs: lanterna_core::FilePrefs::default(),
            info: None,
            has_media: false,
            loading,
            engine_ready: false,
            folder: None,
            show_remaining: false,
            title: String::new(),
            controls_visible: false,
            sub_inset: (None, 0),
            last_activity: Instant::now(),
            mouse: (-1, -1),
            mouse_inside: false,
            leave_tracked: false,
            hover: None,
            pressed: None,
            drag: Drag::None,
            press: None,
            ignore_next_up: false,
            focus: None,
            scrub: None,
            seek_shown: None,
            osd_alpha: 0.0,
            osd_message: None,
            glyph_progress: 1.0,
            thumbs: None,
            cover: None,
            thumb_wanted: None,
            thumb_shown_for: None,
            last_tooltip: None,
            projection: Projection::flat(),
            proj_choice: None,
            look: None,
            inertia: None,
            inertia_t: Instant::now(),
            view_reset: None,
            orient_pressed: false,
            epoch: Instant::now(),
            shutting_down: false,
            closing_engine: false,
            closing_recent: false,
            pending_window_drag: None,
        }
    }

    // ------------------------------------------------------------------ startup and teardown

    /// Creates the UI layer. Called once the window is visible.
    pub fn init_ui(&mut self) {
        let client = window::client_size(self.hwnd);
        match Ui::new(self.hwnd, self.scale, client) {
            Ok(ui) => self.ui = Some(ui),
            Err(e) => {
                log::error!("cannot create the UI layer: {e}");
                return;
            }
        }
        self.after_geometry_change();
        if self.loading {
            self.show_controls();
        } else if !self.opts.measure {
            // If no file is opened, check for updates 10 s after startup.
            // (The search for TVs starts below in every case.)
            // SAFETY: plain timer call on our own window.
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_UPDATE, 10_000, None);
            }
        }
        if !self.opts.measure {
            self.schedule_cast_search();
        }
        self.redraw_all();
    }

    fn client(&self) -> (i32, i32) {
        window::client_size(self.hwnd)
    }

    fn rebuild_ui(&mut self) {
        log::warn!("graphics device lost, rebuilding the UI layer");
        self.rebuild_pending = false;
        self.ui = None;
        let client = self.client();
        match Ui::new(self.hwnd, self.scale, client) {
            Ok(ui) => self.ui = Some(ui),
            Err(e) => {
                log::error!("cannot rebuild the UI layer: {e}");
                return;
            }
        }
        self.after_geometry_change();
        if self.win.audio {
            self.sync_audio_labels();
            if let Some(ui) = &mut self.ui {
                ui.set_audio_cover(self.cover.clone());
            }
        }
        if self.empty_visible() {
            self.sync_recent_view();
        }
        self.redraw_all();
    }

    fn gfx_failed(&mut self, e: windows::core::Error) {
        log::warn!("graphics error: {e}");
        if is_device_lost(e.code()) {
            self.rebuild_pending = true;
        }
    }

    fn with_ui(&mut self, f: impl FnOnce(&mut Ui) -> windows::core::Result<()>) {
        if let Some(ui) = self.ui.as_mut() {
            self.needs_commit = true;
            if let Err(e) = f(ui) {
                self.gfx_failed(e);
            }
        }
    }

    pub fn close_requested(&mut self) {
        if self.shutting_down {
            return;
        }
        self.shutting_down = true;
        self.save_settings();
        // SAFETY: plain window calls on our own window.
        unsafe {
            for id in [
                TIMER_ANIM, TIMER_IDLE, TIMER_CLICK, TIMER_OSD, TIMER_THUMB, TIMER_MEASURE, TIMER_MEASURE_LIMIT, TIMER_INTEGRATE,
                TIMER_UPDATE, TIMER_CAST_SEARCH, TIMER_CAST_TICK, TIMER_CAST_RECAST, TIMER_WORKING,
            ] {
                let _ = KillTimer(Some(self.hwnd), id);
            }
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.thumbs = None;
        self.integrations = integrations::Integrations::default();
        self.cast_shutdown();
        self.speech_shutdown();
        self.translation_shutdown();
        self.closing_recent = self.stop_recent();
        self.closing_engine = self.engine_ready || self.has_media;
        if self.closing_engine {
            self.engine.shutdown();
        }
        if self.closing_engine || self.closing_recent {
            // Safety net: if mpv ever hangs while stopping, do not leave a zombie process.
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_secs(5));
                log::error!("shutdown watchdog fired");
                // SAFETY: terminating our own process.
                unsafe { ExitProcess(0) };
            });
        } else {
            self.destroy_window();
        }
    }

    /// Windows is ending the session (shutdown, restart, log off, or a Restart Manager close):
    /// saves the settings and the resume position synchronously, because the process can be killed
    /// as soon as the handler returns. No UI, no animation, and it never waits for later messages.
    pub fn end_session(&mut self, flags: u32) {
        let action = end_session_action(flags);
        let already = self.shutting_down;
        if !already {
            self.shutting_down = true;
            self.auto.question_withdrawn(false);
            self.save_settings();
            // SAFETY: plain window calls on our own window.
            unsafe {
                for id in [TIMER_ANIM, TIMER_IDLE, TIMER_CLICK, TIMER_OSD, TIMER_THUMB, TIMER_MEASURE, TIMER_MEASURE_LIMIT, TIMER_INTEGRATE, TIMER_UPDATE, TIMER_WORKING] {
                    let _ = KillTimer(Some(self.hwnd), id);
                }
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.thumbs = None;
            self.integrations = integrations::Integrations::default();
            self.closing_recent = self.stop_recent();
            self.closing_engine = self.engine_ready || self.has_media;
            if self.closing_engine {
                // The worker saves the resume position first, then stops mpv.
                self.engine.shutdown();
            }
        }
        // Wait (bounded) for the worker, so the position is on disk before we return.
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while (self.closing_engine || self.closing_recent) && std::time::Instant::now() < deadline {
            for event in self.events.drain() {
                match event {
                    CoreEvent::ShutdownDone => self.closing_engine = false,
                    CoreEvent::RecentStopped => self.closing_recent = false,
                    _ => {}
                }
            }
            if self.closing_engine || self.closing_recent {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        if action == EndSessionAction::SaveAndClose || already {
            self.destroy_window();
        }
    }

    fn destroy_window(&self) {
        // SAFETY: destroying our own window; WM_DESTROY posts the quit message.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }

    pub fn exit_update_info(&self) -> (PathBuf, bool, bool) {
        (self.data_dir.clone(), self.auto_update_enabled() || self.manual_update_ready, self.opts.measure)
    }

    fn registry_auto_update(&self) -> Option<bool> {
        *self.registry_auto_update.get_or_init(crate::update::read_registry_auto_update)
    }

    pub(super) fn auto_update_enabled(&self) -> bool {
        crate::update::is_enabled(self.settings.auto_update, self.registry_auto_update())
    }

    pub fn on_update_timer(&mut self) {
        // SAFETY: plain timer call.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_UPDATE);
        }
        self.trigger_update_tasks(true);
    }

    fn trigger_update_tasks(&mut self, check_feed: bool) {
        if self.opts.measure || self.shutting_down {
            return;
        }
        let need_version = !self.startup_version_checked;
        let need_feed = check_feed && !self.update_checked && self.auto_update_enabled();
        if check_feed {
            self.update_checked = true;
        }
        if need_version {
            self.startup_version_checked = true;
        }
        if !need_version && !need_feed {
            return;
        }
        let data_dir = self.data_dir.clone();
        let events = Arc::clone(&self.events);
        let spawned = std::thread::Builder::new().name("lanterna-update".into()).spawn(move || {
            if need_version && let Some(ver) = crate::update::check_startup_version(&data_dir) {
                events.push(CoreEvent::UpdateNotice(ver));
            }
            if need_feed {
                crate::update::check_and_download(&data_dir, false);
            }
        });
        if let Err(e) = spawned {
            log::warn!("cannot start update thread: {e}");
        }
    }

    fn save_settings(&mut self) {
        if self.opts.measure {
            return;
        }
        self.settings.volume = self.st.volume.round().clamp(0.0, 130.0) as u32;
        if !self.win.audio && self.video_fit_pending.is_none()
            && let Some(g) = window::capture_geometry(self.hwnd, &self.win)
        {
            self.settings.window = Some(g);
        }
        if let Err(e) = self.settings.save(&self.config_dir) {
            log::warn!("cannot save settings: {e}");
        }
        if let Some(width) = self.win.audio_width {
            let dir = self.config_dir.clone();
            self.engine.run("save audio width", move |_| Ok(window::save_audio_width(&dir, width)?));
        }
    }

    // ------------------------------------------------------------------ geometry

    pub fn on_size(&mut self) {
        // SAFETY: IsIconic is a plain query.
        if unsafe { IsIconic(self.hwnd) }.as_bool() {
            return;
        }
        if self.win.audio {
            if self.win.audio_size_pending {
                window::fit_to_audio(self.hwnd, &mut self.win);
            }
        } else {
            if self.video_fit_pending.is_some()
                && self.can_fit_video()
                && let Some(fit) = self.video_fit_pending.take()
            {
                self.apply_video_fit(fit);
            }
            let (w, h) = self.client();
            // SAFETY: moving our own child window.
            unsafe {
                let _ = MoveWindow(self.container, 0, 0, w, h, true);
            }
        }
        self.after_geometry_change();
        self.redraw_all();
    }

    fn can_fit_video(&self) -> bool {
        !self.win.fullscreen && !self.win.is_pip() && window::normal(self.hwnd)
    }

    fn apply_video_fit(&self, fit: VideoFit) {
        window::fit_to_video(self.hwnd, fit.size, self.settings.window_size, fit.center_on_monitor);
    }

    fn refit_current_video(&mut self) {
        if self.settings.window_size == WindowSize::Custom {
            self.video_fit_pending = None;
            return;
        }
        if self.win.audio {
            return;
        }
        let Some(info) = &self.info else { return };
        if info.video_width == 0 || info.video_height == 0 {
            return;
        }
        let fit = VideoFit { size: video_dimensions(info), center_on_monitor: false };
        if self.can_fit_video() {
            self.video_fit_pending = None;
            self.apply_video_fit(fit);
        } else {
            // PiP, fullscreen, maximized or minimized: the next return to a normal window uses the new shape.
            self.video_fit_pending = Some(fit);
            if self.win.is_pip() {
                window::refit_pip(self.hwnd, self.display_aspect());
            }
        }
    }

    fn after_geometry_change(&mut self) {
        let (scale, client) = (self.scale, self.client());
        if self.win.audio {
            self.sync_audio_layout();
        }
        if let Some(ui) = self.ui.as_mut() {
            self.needs_commit = true;
            if let Err(e) = ui.set_geometry(scale, client) {
                self.gfx_failed(e);
            }
        }
        if let Some(ui) = self.ui.as_mut() {
            ui.sync_settings_height();
        }
        self.dirty_bar = true;
        self.dirty_empty = true;
        self.dirty_settings = true;
        self.sync_sub_inset();
    }

    /// Keeps subtitles above the control bar while it is shown (including its fade-out) and puts
    /// them back once it is gone. Only talks to mpv when the wanted inset changes.
    fn sync_sub_inset(&mut self) {
        if self.win.audio {
            return;
        }
        let Some(ui) = self.ui.as_ref() else { return };
        let height = ui.client_px().1.max(0) as u32;
        let inset = (self.controls_visible || ui.controls_t() > 0.0).then(|| ui.bar_top_inset_px());
        if self.sub_inset == (inset, height) {
            return;
        }
        self.sub_inset = (inset, height);
        self.engine.run_keyed("subtitle inset", move |p| p.set_subtitle_bottom_inset(inset, height));
    }

    pub fn on_dpi_changed(&mut self, dpi: u32, suggested: RECT) {
        self.scale = self.opts.dpi_override.unwrap_or(dpi) as f32 / 96.0;
        let height = if self.win.audio && !self.win.fullscreen && window::normal(self.hwnd) {
            window::audio_outer_size(dpi, theme::AUDIO_MIN_W).1
        } else {
            suggested.bottom - suggested.top
        };
        // SAFETY: repositioning our own window to the rectangle Windows suggested.
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                suggested.left,
                suggested.top,
                suggested.right - suggested.left,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        // The resize above defers on_size; run it now so the scale applies even if the size did not change.
        self.on_size();
    }

    pub fn on_enter_size_move(&mut self) {
        if self.win.audio {
            // A maximized window dragged out to restore it is not a width the user chose.
            self.audio_resize_start = window::normal(self.hwnd).then(|| self.audio_width_dip());
        } else {
            self.win.user_shaped = true;
        }
    }

    pub fn on_exit_size_move(&mut self) {
        let width = self.audio_width_dip();
        if self.audio_resize_start.take().is_some_and(|start| start != width) {
            self.win.audio_width = Some(width);
        }
    }

    fn audio_width_dip(&self) -> u32 {
        (self.client().0 as f32 * 96.0 / window::dpi_of(self.hwnd) as f32).round() as u32
    }

    pub fn toggle_fullscreen(&mut self) {
        window::toggle_fullscreen(self.hwnd, &mut self.win);
        if self.win.audio {
            self.after_geometry_change();
        }
        self.sync_bar();
        self.activity();
    }

    // ------------------------------------------------------------------ drawing

    fn bar_view(&self) -> BarView {
        // While casting the bar shows the TV: its position, state and volume.
        let tv = self.cast.active.as_ref();
        let local_pos = self.scrub.or_else(|| self.seek_shown.map(|(t, _)| t)).unwrap_or(self.st.position);
        let pos = match tv {
            Some(a) => self.scrub.unwrap_or(a.machine.position()),
            None => local_pos,
        };
        BarView {
            has_media: self.has_media,
            position: pos,
            duration: self.view_duration(),
            buffered: if tv.is_some() { 0.0 } else { self.st.buffered },
            paused: tv.map_or(self.st.paused, |a| a.machine.phase() == crate::cast::Phase::Paused),
            volume: tv.map_or(self.st.volume, |a| a.volume),
            muted: tv.map_or(self.st.muted, |a| a.muted_from.is_some()),
            has_previous: self.can_step_file(false),
            has_next: self.can_step_file(true),
            subtitles_on: self.st.subtitle_track.is_some(),
            cast_available: self.cast_available(),
            casting: tv.is_some(),
            fullscreen: self.win.fullscreen,
            show_remaining: self.show_remaining,
            chapters: self.info.as_ref().map_or_else(Vec::new, |i| i.chapters.iter().map(|c| c.start).collect()),
            ab_loop: if tv.is_some() { AbLoop::Off } else { self.ab_loop },
        }
    }

    fn sync_bar(&mut self) {
        let view = self.bar_view();
        if self.ui.as_mut().is_some_and(|ui| ui.apply_bar_view(&view)) {
            self.dirty_bar = true;
        }
        let status = self.cast_status_text();
        if self.ui.as_mut().is_some_and(|ui| ui.set_status(&status)) {
            self.needs_commit = true;
        }
    }

    fn sync_working(&mut self) {
        let text = (self.has_media && !self.loading && !self.win.audio && !self.win.is_pip() && self.auto_working())
            .then(|| strings::text(Key::TranslateWorking));
        if let Some(ui) = self.ui.as_mut() {
            self.needs_commit |= ui.set_working(text);
        }
        // SAFETY: timer calls and the minimized-state query use our own window.
        unsafe {
            let visible = !self.shutting_down && self.ui.as_ref().is_some_and(Ui::working_visible)
                && !IsIconic(self.hwnd).as_bool();
            if visible && !self.working_timer {
                self.working_timer = SetTimer(Some(self.hwnd), TIMER_WORKING, WORKING_INTERVAL_MS, None) != 0;
            } else if !visible && self.working_timer {
                let _ = KillTimer(Some(self.hwnd), TIMER_WORKING);
                self.working_timer = false;
            }
        }
    }

    pub fn on_working_timer(&mut self) {
        if self.working_timer {
            if let Some(ui) = self.ui.as_mut() {
                ui.tick_working();
            }
            self.needs_commit = true;
            self.flush();
        }
    }

    fn empty_visible(&self) -> bool {
        !self.has_media && !self.loading && !self.shutting_down
    }

    fn controls_wanted(&self) -> bool {
        (self.has_media || self.loading) && !self.shutting_down
    }

    fn redraw_all(&mut self) {
        self.sync_bar();
        self.sync_orient();
        let (title, empty) = (self.title.clone(), self.empty_visible());
        let t = if self.controls_visible { 1.0 } else { self.ui.as_ref().map_or(0.0, Ui::controls_t) };
        self.with_ui(|ui| {
            ui.set_title(&title)?;
            ui.set_empty_visible(empty)?;
            ui.set_controls(t)
        });
        self.dirty_bar = true;
        self.dirty_empty = true;
        self.dirty_settings = true;
        self.flush();
    }

    /// Draws what changed and commits the composition once.
    pub fn flush(&mut self) {
        if self.rebuild_pending {
            self.rebuild_ui();
        }
        self.sync_working();
        let Some(ui) = self.ui.as_ref() else { return };
        let mut result = Ok(());
        let bar_visible = self.controls_visible || ui.controls_t() > 0.0;
        if self.dirty_bar && bar_visible {
            self.dirty_bar = false;
            result = result.and(ui.draw_bar());
            self.needs_commit = true;
        }
        if self.dirty_settings {
            self.dirty_settings = false;
            if ui.settings_open() {
                result = result.and(ui.draw_settings());
                self.needs_commit = true;
            }
        }
        if self.dirty_empty && self.empty_visible() {
            self.dirty_empty = false;
            result = result.and(ui.draw_empty());
            self.needs_commit = true;
        }
        if self.needs_commit {
            self.needs_commit = false;
            result = result.and(ui.commit());
        }
        if let Err(e) = result {
            self.gfx_failed(e);
        }
    }

    // ------------------------------------------------------------------ animation

    fn current_value(&self, target: Target) -> f32 {
        match target {
            Target::Controls => self.ui.as_ref().map_or(0.0, Ui::controls_t),
            Target::Osd => self.osd_alpha,
            Target::Glyph => self.glyph_progress,
            Target::Settings => self.ui.as_ref().map_or(0.0, Ui::settings_t),
            Target::ViewReset => 0.0,
            Target::Hover(id) => self
                .ui
                .as_ref()
                .and_then(|u| u.bar.widget(id).or_else(|| u.empty_widgets.iter().find(|w| w.id == id)))
                .map_or(0.0, |w| w.hover_t),
        }
    }

    fn animate(&mut self, target: Target, to: f32, dur: Duration) {
        let from = self.current_value(target);
        self.anim.start(target, from, to, dur, Instant::now());
        self.arm_anim_timer();
    }

    fn arm_anim_timer(&mut self) {
        if (self.anim.is_active() || self.inertia.is_some()) && !self.anim_timer {
            self.anim_timer = true;
            // SAFETY: plain timer call on our own window.
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_ANIM, ANIM_INTERVAL_MS, None);
            }
        }
    }

    pub fn on_anim_timer(&mut self) {
        let values = self.anim.tick(Instant::now());
        for (target, v) in values {
            match target {
                Target::Controls => self.with_ui(|ui| ui.set_controls(v)),
                Target::Osd => {
                    if v <= 0.0 && self.osd_alpha > 0.0 {
                        self.osd_message = None;
                    }
                    self.osd_alpha = v;
                    self.with_ui(|ui| ui.set_osd_opacity(v));
                }
                Target::Glyph => {
                    self.glyph_progress = v;
                    self.with_ui(|ui| if v >= 1.0 { ui.hide_glyph() } else { ui.set_glyph_progress(v) });
                }
                Target::Settings => {
                    self.with_ui(|ui| ui.set_settings_t(v));
                    if v <= 0.0 && !self.settings_open {
                        self.with_ui(Ui::close_settings);
                    }
                }
                Target::ViewReset => self.apply_view_reset(v),
                Target::Hover(id) => {
                    if let Some(w) = self.ui.as_mut().and_then(|u| u.widget_mut(id)) {
                        w.hover_t = v;
                    }
                    if id.is_empty_state() {
                        self.dirty_empty = true;
                    } else {
                        self.dirty_bar = true;
                    }
                }
            }
        }
        self.tick_inertia();
        if !self.controls_visible {
            self.sync_sub_inset();
        }
        if !self.anim.is_active() && self.inertia.is_none() {
            self.anim_timer = false;
            // SAFETY: plain timer call.
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_ANIM);
            }
        }
        self.flush();
    }

    // ------------------------------------------------------------------ OSD

    /// Shows a notice; warnings and errors stay longer than plain changes.
    fn osd(&mut self, message: impl Into<Osd>) {
        let message = message.into();
        let hold = message.severity().hold();
        self.osd_for(message, hold);
    }

    /// Like [`App::osd`], staying visible for `hold` before fading out.
    fn osd_for(&mut self, message: impl Into<Osd>, hold: Duration) {
        self.osd_message = Some(message.into());
        self.refresh_osd();
        self.animate(Target::Osd, 1.0, theme::OSD_FADE_IN);
        let hold = (theme::OSD_FADE_IN + hold).as_millis() as u32;
        // SAFETY: plain timer call; re-arming restarts the hold.
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_OSD, hold, None);
        }
        self.flush();
    }

    fn refresh_osd(&mut self) {
        if let Some(message) = &self.osd_message {
            let (text, severity) = (message.text(), message.severity());
            self.with_ui(|ui| ui.set_osd(&text, severity));
        }
    }

    pub fn on_osd_timer(&mut self) {
        // SAFETY: plain timer call.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_OSD);
        }
        self.animate(Target::Osd, 0.0, theme::OSD_FADE_OUT);
    }

    fn pop_glyph(&mut self, playing: bool) {
        if self.win.audio {
            return;
        }
        self.with_ui(|ui| ui.draw_glyph(playing));
        self.glyph_progress = 0.0;
        self.with_ui(|ui| ui.set_glyph_progress(0.0));
        self.animate(Target::Glyph, 1.0, theme::GLYPH_ANIM);
    }

    // ------------------------------------------------------------------ controls visibility

    fn show_cursor(&mut self) {
        if crate::wndproc::cursor_hidden() {
            crate::wndproc::set_cursor_hidden(self.hwnd, false);
        }
    }

    fn hide_cursor(&mut self) {
        if self.mouse_inside && !crate::wndproc::cursor_hidden() {
            crate::wndproc::set_cursor_hidden(self.hwnd, true);
        }
    }

    fn show_controls(&mut self) {
        if !self.controls_wanted() {
            return;
        }
        if self.win.audio {
            if !self.controls_visible || self.ui.as_ref().is_some_and(|u| u.controls_t() < 1.0) {
                self.controls_visible = true;
                self.dirty_bar = true;
                self.with_ui(|ui| ui.set_controls(1.0));
            }
            return;
        }
        if !self.controls_visible {
            self.controls_visible = true;
            self.dirty_bar = true;
            self.sync_sub_inset();
            self.animate(Target::Controls, 1.0, theme::FADE_IN);
        }
        self.schedule_idle();
    }

    fn hide_controls(&mut self) {
        if self.controls_visible {
            self.controls_visible = false;
            self.set_hover(None);
            self.update_tooltip();
            self.animate(Target::Controls, 0.0, theme::FADE_OUT);
        }
    }

    /// Any user activity: bring back the cursor and the controls and restart the idle countdown.
    pub fn activity(&mut self) {
        self.last_activity = Instant::now();
        self.show_cursor();
        self.show_controls();
        self.schedule_idle();
    }

    fn can_auto_hide(&self) -> bool {
        !self.win.audio
            && self.controls_visible
            && self.has_media
            && !self.st.paused
            && !self.st.eof_reached
            && !self.settings_open
            && !self.menu_open
    }

    fn pointer_on_controls(&self) -> bool {
        self.mouse_inside && self.controls_visible && self.ui.as_ref().is_some_and(|u| u.over_bar(self.mouse.0, self.mouse.1))
    }

    fn schedule_idle(&mut self) {
        if self.win.audio {
            return;
        }
        // SAFETY: plain timer calls on our own window.
        unsafe {
            if self.can_auto_hide() {
                let remaining = theme::HIDE_AFTER.saturating_sub(self.last_activity.elapsed()).max(Duration::from_millis(30));
                SetTimer(Some(self.hwnd), TIMER_IDLE, remaining.as_millis() as u32, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), TIMER_IDLE);
            }
        }
    }

    pub fn on_idle_timer(&mut self) {
        if !self.can_auto_hide() {
            self.schedule_idle();
            return;
        }
        let busy = self.pointer_on_controls()
            || self.drag != Drag::None
            || self.pressed.is_some()
            || self.focus.is_some()
            || self.look.is_some()
            || self.orient_pressed;
        if busy || self.last_activity.elapsed() < theme::HIDE_AFTER {
            // Check again later; a pointer resting on the controls keeps them.
            let wait = if busy { 500 } else { theme::HIDE_AFTER.saturating_sub(self.last_activity.elapsed()).as_millis().max(30) as u32 };
            // SAFETY: plain timer call.
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_IDLE, wait, None);
            }
            return;
        }
        self.hide_controls();
        self.hide_cursor();
        self.flush();
    }

    // ------------------------------------------------------------------ core events

    pub fn on_core_events(&mut self) {
        for ev in self.events.drain() {
            if self.shutting_down && !matches!(ev, CoreEvent::ShutdownDone | CoreEvent::RecentStopped) {
                continue;
            }
            match ev {
                CoreEvent::State(s) => self.on_state(s),
                CoreEvent::Loaded(info, audio_width) => self.on_loaded(*info, audio_width),
                CoreEvent::TracksChanged(tracks) => {
                    log::debug!("track list changed: {} entries", tracks.len());
                    if let Some(info) = self.info.as_mut() {
                        info.tracks = tracks;
                        self.auto_check();
                    }
                }
                CoreEvent::Projection(p) => self.on_projection(*p),
                CoreEvent::Ended(reason) => self.on_ended(reason),
                CoreEvent::Error(msg) => self.on_error(&msg),
                CoreEvent::FirstFrame => {
                    if self.opts.measure {
                        // SAFETY: plain timer call.
                        unsafe {
                            SetTimer(Some(self.hwnd), TIMER_MEASURE, 300, None);
                        }
                    } else {
                        self.touch_first_recent();
                        self.check_remembered_device();
                        self.schedule_integrations(150);
                        // SAFETY: plain timer call.
                        unsafe {
                            let _ = KillTimer(Some(self.hwnd), TIMER_UPDATE);
                        }
                        self.trigger_update_tasks(true);
                    }
                }
                CoreEvent::Ready => {
                    self.engine_ready = true;
                    if !self.opts.starts_with_media && !self.opts.measure {
                        self.refresh_recent();
                        self.schedule_integrations(400);
                        self.trigger_update_tasks(false);
                    }
                }
                CoreEvent::Failed(msg) => {
                    log::error!("engine failed: {msg}");
                    self.loading = false;
                    self.osd(Osd::error(Key::ErrorEngine));
                    self.after_media_change();
                }
                CoreEvent::Notice(key, severity) => self.osd(Osd::Flagged(severity, Box::new(key.into()))),
                CoreEvent::FilePreferences { path, prefs } => {
                    if self.info.as_ref().is_some_and(|info| info.path == path) {
                        self.file_prefs = prefs;
                    }
                }
                CoreEvent::DelayChanged { path, audio, ms } => {
                    if self.info.as_ref().is_some_and(|info| info.path == path) {
                        let delay = if audio { &mut self.file_prefs.audio_delay } else { &mut self.file_prefs.sub_delay };
                        *delay = (ms != 0).then_some(ms as f64 / 1000.0);
                        self.osd(Osd::Delay { audio, ms });
                    }
                }
                CoreEvent::Rotated { path, degrees, effective } => self.on_rotated(path, degrees, effective),
                CoreEvent::AbLoopRefused { path } => {
                    if self.info.as_ref().is_some_and(|info| info.path == path) {
                        self.ab_loop = AbLoop::Off;
                        self.sync_bar();
                    }
                }
                CoreEvent::PlaylistChanged { merged } => {
                    if merged && self.has_media {
                        self.loading = false;
                    }
                    self.sync_playlist();
                    self.sync_bar();
                    self.sync_integrations();
                }
                CoreEvent::AudioDevice { name, present } => self.on_audio_device(name, present),
                CoreEvent::Recent { generation, entries } => self.on_recent(generation, entries),
                CoreEvent::UpdateNotice(version) => self.osd_for(Osd::UpdatedTo(version), theme::OSD_HOLD_UPDATE),
                CoreEvent::UpdateCheck(outcome) => self.on_update_check(outcome),
                CoreEvent::ShutdownDone => {
                    self.closing_engine = false;
                    if !self.closing_recent {
                        self.destroy_window();
                    }
                }
                CoreEvent::RecentStopped => {
                    self.closing_recent = false;
                    if self.shutting_down && !self.closing_engine {
                        self.destroy_window();
                    }
                }
                CoreEvent::Cast(event) => self.on_cast_event(event),
                CoreEvent::Speech(event) => self.on_speech_event(event),
                CoreEvent::Translate(event) => self.on_translate_event(event),
                CoreEvent::CredentialsCleaned => {
                    if !self.settings.credentials_cleaned {
                        self.settings.credentials_cleaned = true;
                        self.commit_settings(false);
                    }
                }
            }
        }
        self.flush();
    }

    fn on_state(&mut self, mut s: PlaybackState) {
        self.track_recent_progress(&s);
        // While the volume slider is dragged it shows the pointer, not the player.
        if self.drag == Drag::Volume {
            s.volume = self.st.volume;
        }
        let old = std::mem::replace(&mut self.st, s);
        if self.ab_loop != AbLoop::Off && old.path != self.st.path {
            // A new file is starting (playlist jump, auto-advance, open): the loop belongs to the old one.
            self.ab_loop = AbLoop::Off;
        }
        if old.audio_track != self.st.audio_track || old.subtitle_track != self.st.subtitle_track {
            log::debug!("selected tracks: audio {:?}, subtitle {:?}", self.st.audio_track, self.st.subtitle_track);
        }
        if self.has_media && old.paused != self.st.paused {
            if !self.st.eof_reached && !self.cast_active() {
                self.pop_glyph(!self.st.paused);
            }
            if self.st.paused {
                self.show_cursor();
                self.show_controls();
            } else {
                self.last_activity = Instant::now();
            }
            self.schedule_idle();
        }
        if self.st.eof_reached && !old.eof_reached {
            self.show_cursor();
            self.show_controls();
        }
        self.speech_state();
        self.translate_state();
        self.auto_check();
        self.sync_integrations();
        if let Some((target, until)) = self.seek_shown
            && ((self.st.position - target).abs() < 1.0 || Instant::now() > until)
        {
            self.seek_shown = None;
        }
        self.sync_bar();
    }

    fn on_loaded(&mut self, info: MediaInfo, audio_width: Option<u32>) {
        // The same recording now plays as its low-resolution preview: nothing of the session changes.
        if info.insta360_preview && self.info.as_ref().is_some_and(|i| i.path == info.path) {
            self.projection = info.projection;
            self.info = Some(info);
            self.osd(Osd::warning(Key::OsdInsta360Preview));
            return;
        }
        self.ab_loop = AbLoop::Off;
        self.file_prefs = lanterna_core::FilePrefs::default();
        self.read_file_preferences(info.path.clone());
        self.recent_loaded(&info);
        self.cast_file_loaded(&info.path);
        crate::speech::file_changed();
        self.speech_loaded(&info);
        self.translate_loaded(&info);
        self.has_media = true;
        self.loading = false;
        let name = Path::new(&info.path).file_name().map(|n| n.to_string_lossy().into_owned());
        self.title = info.title.clone().filter(|t| !t.is_empty()).or(name).unwrap_or_default();
        self.sync_playlist();
        self.seek_shown = None;
        self.scrub = None;
        self.thumb_wanted = None;
        self.thumb_shown_for = None;
        let audio = info.kind == MediaKind::Audio;
        let was_audio = self.win.audio;
        let center_on_monitor = !audio && std::mem::take(&mut self.center_first_video);
        if was_audio || audio {
            self.clear_cover();
            self.invalidate_audio_metadata();
        } else if let Some(w) = &self.thumbs {
            w.cancel();
        }
        let (vw, vh) = video_dimensions(&info);
        let resumed = info.resume_position;
        let projection = info.projection;
        self.projection = projection;
        if projection.is_360() {
            self.fill_screen = false;
        }
        self.proj_choice = None;
        self.end_look(false);
        self.cancel_view_motion();
        let cover_path = audio.then(|| PathBuf::from(&info.path));
        let insta360_notice = insta360_notice(&info);
        self.info = Some(info);
        self.auto_loaded();
        self.auto_check();
        self.set_audio_mode(audio, audio_width);
        self.sync_orient();
        if self.aspect != Aspect::Auto {
            // mpv would keep the forced ratio for the next file; the menu starts from "Automatico" again.
            self.aspect = Aspect::Auto;
            self.engine.run("aspect ratio", |p| p.set_aspect_override(None));
        }
        self.set_window_title();
        self.with_ui(|ui| {
            ui.set_thumb_aspect(vw, vh);
            ui.set_thumb(None)
        });
        if let Some(path) = cover_path {
            self.sync_audio_labels();
            self.request_cover(path);
            if !self.opts.measure {
                self.check_remembered_device();
                self.schedule_integrations(150);
            }
        } else if self.win.is_pip() {
            window::refit_pip(self.hwnd, self.display_aspect());
        } else if vw > 0 && vh > 0 {
            let fit = VideoFit { size: (vw, vh), center_on_monitor };
            let from_audio = self.video_fit_pending.take().is_some() || was_audio;
            // Custom keeps a window the user shaped; the fixed sizes always apply.
            let keep_user_shape = self.settings.window_size == WindowSize::Custom && self.win.user_shaped;
            if self.can_fit_video() && (from_audio || !keep_user_shape) {
                self.apply_video_fit(fit);
            } else if from_audio {
                self.video_fit_pending = Some(fit);
            }
        }
        if let Some(pos) = resumed {
            self.osd(Osd::Resume(pos));
        }
        if !audio && projection.is_unsupported() {
            self.osd(Osd::warning(Key::Osd360Unsupported));
        }
        if let Some(message) = insta360_notice {
            self.osd(message);
        }
        self.after_media_change();
        self.activity();
    }

    fn on_ended(&mut self, reason: EndReason) {
        if reason == EndReason::Eof {
            if self.repeat == Repeat::Folder && self.has_media && !self.loading && !self.cast_active()
                && self.can_step_file(true)
            {
                self.step_file(true, true);
                return;
            }
            self.show_cursor();
            self.show_controls();
        }
    }

    fn on_error(&mut self, msg: &str) {
        self.record_recent_progress();
        log::warn!("playback error: {msg}");
        crate::speech::file_changed();
        self.speech_cancel(false);
        self.translate_cancel(false);
        self.has_media = false;
        self.loading = false;
        self.info = None;
        self.ab_loop = AbLoop::Off;
        if self.playlist_open {
            self.close_settings();
        }
        self.file_prefs = lanterna_core::FilePrefs::default();
        if self.win.audio {
            self.clear_cover();
            self.set_audio_mode(false, None);
            if !self.win.fullscreen && window::normal(self.hwnd)
                && let Some(g) = &self.settings.window
            {
                // SAFETY: restoring the framed placement of our own window.
                unsafe {
                    let _ = SetWindowPos(self.hwnd, None, g.x, g.y, g.width as i32, g.height as i32, SWP_NOACTIVATE | SWP_NOZORDER);
                }
            }
        }
        self.projection = Projection::flat();
        self.end_look(false);
        self.cancel_view_motion();
        self.sync_orient();
        self.folder = self.engine.folder_position();
        self.title.clear();
        self.st = PlaybackState { volume: self.st.volume, muted: self.st.muted, speed: 1.0, ..PlaybackState::default() };
        self.set_window_title();
        self.osd(Osd::error(Key::ErrorOpen));
        self.after_media_change();
        self.check_remembered_device();
        if !self.opts.measure {
            self.trigger_update_tasks(false);
            if !self.update_checked {
                // SAFETY: plain timer call on our own window.
                unsafe {
                    SetTimer(Some(self.hwnd), TIMER_UPDATE, 10_000, None);
                }
            }
        }
    }

    /// Re-evaluates everything that depends on whether a file is loaded.
    fn after_media_change(&mut self) {
        let empty = self.empty_visible();
        if empty {
            self.refresh_recent();
            self.sync_recent_view();
        }
        if !self.controls_wanted() {
            self.hide_controls();
            self.show_cursor();
        }
        let title = self.title.clone();
        self.with_ui(|ui| {
            ui.set_empty_visible(empty)?;
            ui.set_title(&title)
        });
        self.dirty_empty = true;
        self.sync_bar();
        self.sync_integrations();
    }

    fn set_window_title(&self) {
        let title = if self.win.audio {
            strings::audio_window_title(&self.title, self.info.as_ref().and_then(|i| i.artist.as_deref()))
        } else {
            strings::window_title(Some(&self.title))
        };
        let text = wide(&title);
        // SAFETY: NUL-terminated string outliving the call.
        unsafe {
            let _ = SetWindowTextW(self.hwnd, PCWSTR(text.as_ptr()));
        }
    }

    // ------------------------------------------------------------------ opening files

    pub fn open_path(&mut self, path: PathBuf) {
        self.open_paths(vec![path]);
    }

    pub fn open_paths(&mut self, paths: Vec<PathBuf>) {
        self.open_paths_from(paths, false);
    }

    /// Like [`App::open_paths`] for a selection handed over by another process, which joins the
    /// previous one when they arrive in a burst.
    pub fn open_external_paths(&mut self, paths: Vec<PathBuf>) {
        self.open_paths_from(paths, true);
    }

    fn open_paths_from(&mut self, paths: Vec<PathBuf>, external: bool) {
        self.cancel_recent_resume();
        self.stop_recent_thumbs();
        self.focus_clear();
        self.cast_leave_for_new_file();
        if self.win.audio {
            self.clear_cover();
        }
        self.loading = true;
        self.translate_loading();
        self.auto_show_subtitles();
        crate::speech::file_changed();
        self.clear_ab_loop();
        self.dirty_empty = true;
        self.with_ui(|ui| ui.set_empty_visible(false));
        if external {
            self.engine.open_external(paths);
        } else {
            self.engine.open(paths);
        }
        self.show_controls();
        self.flush();
    }

    pub fn on_file_picked(&mut self) {
        match dialogs::take_picked() {
            Some((PickKind::Media, p)) => self.open_path(p),
            Some((PickKind::Subtitles, p)) => self.load_subtitles(p),
            None => {}
        }
    }

    fn load_subtitles(&mut self, path: PathBuf) {
        self.engine.run_notify(
            "load subtitles",
            Key::SubtitlesLoaded,
            Key::SubtitlesFailed,
            move |p| p.add_subtitle_file(&path),
        );
    }

    // ------------------------------------------------------------------ timers

    pub fn on_measure_timer(&mut self) {
        timing::emit();
        self.request_close();
    }

    pub fn request_close(&self) {
        // SAFETY: posting to our own window.
        unsafe {
            let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }

    pub fn on_click_timer(&mut self) {
        // SAFETY: plain timer call.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_CLICK);
        }
        if self.has_media && !self.win.audio {
            self.execute(Command::TogglePause);
        }
    }

    // ------------------------------------------------------------------ pointer

    fn track_leave(&mut self) {
        if !self.leave_tracked {
            let mut t = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            // SAFETY: valid structure for the call.
            self.leave_tracked = unsafe { TrackMouseEvent(&mut t) }.is_ok();
        }
    }

    pub fn on_mouse_leave(&mut self) {
        self.leave_tracked = false;
        self.mouse_inside = false;
        if self.drag == Drag::None {
            self.set_hover(None);
            self.update_tooltip();
        }
        self.flush();
    }

    fn hit(&self, x: i32, y: i32) -> Option<WidgetId> {
        self.ui.as_ref().and_then(|u| u.hit(x, y, self.controls_visible && self.has_media, self.empty_visible()))
    }

    fn set_hover(&mut self, id: Option<WidgetId>) {
        if self.hover == id {
            return;
        }
        if let Some(old) = self.hover.take() {
            if let Some(w) = self.ui.as_mut().and_then(|u| u.widget_mut(old)) {
                w.hot = false;
            }
            self.animate(Target::Hover(old), 0.0, theme::HOVER_ANIM);
        }
        if let Some(new) = id {
            if let Some(w) = self.ui.as_mut().and_then(|u| u.widget_mut(new)) {
                w.hot = true;
            }
            self.animate(Target::Hover(new), 1.0, theme::HOVER_ANIM);
        }
        self.hover = id;
        self.dirty_bar = true;
        self.dirty_empty = true;
    }

    pub fn on_mouse_move(&mut self, x: i32, y: i32) {
        if (x, y) == self.mouse && self.mouse_inside {
            return;
        }
        self.mouse = (x, y);
        self.mouse_inside = true;
        self.track_leave();
        self.activity();
        if self.settings_open {
            self.settings_hover(x, y);
            self.flush();
            return;
        }
        match self.drag {
            Drag::Seek => self.scrub_to(x, false),
            Drag::Volume => self.volume_to(x),
            Drag::None if self.look.is_some() => self.look_move(x, y),
            Drag::None => {
                if let Some(p) = self.press {
                    let (tx, ty) = (window::metric(self.hwnd, SM_CXDRAG).max(4), window::metric(self.hwnd, SM_CYDRAG).max(4));
                    if (x - p.x).abs() > tx || (y - p.y).abs() > ty {
                        self.press = None;
                        if self.drag_looks_around() {
                            // 360 video: the drag turns the view, starting from the point of the press.
                            self.begin_look((p.x, p.y));
                            self.look_move(x, y);
                        } else if !self.win.fullscreen {
                            let mut pt = POINT { x, y };
                            // SAFETY: valid point for the conversion; releasing our own capture.
                            unsafe {
                                let _ = ClientToScreen(self.hwnd, &mut pt);
                                let _ = ReleaseCapture();
                            }
                            self.pending_window_drag = Some((pt.x, pt.y));
                        }
                    }
                }
                if self.pressed.is_none() {
                    let hit = self.hit(x, y);
                    self.set_hover(hit);
                    let on_orient = self.orient_hit(x, y);
                    self.set_orient_hot(on_orient);
                }
            }
        }
        self.update_tooltip();
        self.flush();
    }

    pub fn on_button_down(&mut self, x: i32, y: i32, double_click: bool) {
        self.mouse = (x, y);
        self.mouse_inside = true;
        self.focus_clear();
        self.activity();
        if self.settings_open && self.settings_button_down(x, y) {
            self.flush();
            return;
        }
        if let Some(id) = self.hit(x, y) {
            // SAFETY: capturing the mouse for our own window.
            unsafe {
                SetCapture(self.hwnd);
            }
            self.pressed = Some(id);
            if let Some(w) = self.ui.as_mut().and_then(|u| u.widget_mut(id)) {
                w.pressed = true;
            }
            self.dirty_bar = true;
            self.dirty_empty = true;
            match id {
                WidgetId::Seek => {
                    self.drag = Drag::Seek;
                    self.scrub_to(x, false);
                }
                WidgetId::Volume => {
                    self.drag = Drag::Volume;
                    self.volume_to(x);
                }
                _ => {}
            }
        } else if !self.win.audio && self.ui.as_ref().is_some_and(|u| self.controls_visible && self.has_media && u.over_bar(x, y)) {
            // Padding of the bar: swallow the click.
        } else if self.orient_hit(x, y) {
            // SAFETY: capturing the mouse for our own window.
            unsafe {
                SetCapture(self.hwnd);
            }
            self.orient_pressed = true;
        } else if double_click {
            // SAFETY: plain timer call.
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_CLICK);
            }
            self.ignore_next_up = true;
            if self.win.is_pip() {
                self.leave_pip();
            } else {
                self.toggle_fullscreen();
            }
        } else {
            // SAFETY: capturing the mouse for our own window.
            unsafe {
                SetCapture(self.hwnd);
            }
            self.press = Some(VideoPress { x, y });
        }
        self.update_tooltip();
        self.flush();
    }

    pub fn on_button_up(&mut self, x: i32, y: i32) {
        // SAFETY: releasing our own capture.
        unsafe {
            let _ = ReleaseCapture();
        }
        if self.settings_button_up(x, y) {
            self.flush();
            return;
        }
        if std::mem::take(&mut self.orient_pressed) {
            if self.orient_hit(x, y) {
                self.reset_view();
            }
            self.flush();
            return;
        }
        self.end_look(true);
        let drag = std::mem::replace(&mut self.drag, Drag::None);
        let pressed = self.pressed.take();
        if let Some(id) = pressed {
            if let Some(w) = self.ui.as_mut().and_then(|u| u.widget_mut(id)) {
                w.pressed = false;
            }
            self.dirty_bar = true;
            self.dirty_empty = true;
        }
        match drag {
            Drag::Seek => self.scrub_to(x, true),
            Drag::Volume => {}
            Drag::None => {
                if let Some(id) = pressed
                    && self.hit(x, y) == Some(id)
                {
                    self.activate(id);
                }
            }
        }
        if self.ignore_next_up {
            self.ignore_next_up = false;
            self.press = None;
        } else if self.press.take().is_some() && self.has_media && !self.win.audio {
            // A click on the video: toggle pause once the double-click time has passed without a second click.
            // SAFETY: plain timer call.
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_CLICK, GetDoubleClickTime(), None);
            }
        }
        let hit = self.hit(x, y);
        self.set_hover(hit);
        self.update_tooltip();
        self.flush();
    }

    pub fn on_capture_lost(&mut self) {
        self.settings_capture_lost();
        self.drag = Drag::None;
        self.press = None;
        self.orient_pressed = false;
        self.end_look(false);
        if let Some(id) = self.pressed.take()
            && let Some(w) = self.ui.as_mut().and_then(|u| u.widget_mut(id))
        {
            w.pressed = false;
        }
        self.scrub = None;
        self.dirty_bar = true;
        self.dirty_empty = true;
        self.update_tooltip();
        self.flush();
    }

    /// `at` is where the wheel turned, in client pixels (not necessarily where the pointer last moved).
    pub fn on_wheel(&mut self, delta: i32, at: (i32, i32)) {
        self.mouse = at;
        self.activity();
        if self.settings_open && self.settings_wheel(delta) {
            self.flush();
            return;
        }
        if Self::mods().ctrl && self.is_360() {
            // Ctrl+wheel zooms a 360 video; the plain wheel stays the volume.
            self.zoom_view(f64::from(delta) / 120.0);
            self.flush();
            return;
        }
        self.execute(Command::VolumeStep(delta.signum()));
        self.flush();
    }

    fn activate(&mut self, id: WidgetId) {
        match id {
            WidgetId::PlayPause => self.execute(Command::TogglePause),
            WidgetId::Previous => self.execute(Command::PreviousFile),
            WidgetId::Next => self.execute(Command::NextFile),
            WidgetId::Mute => self.execute(Command::ToggleMute),
            WidgetId::Subtitles => self.request_menu_from_button(WidgetId::Subtitles),
            WidgetId::Cast => {
                self.search_before_menu(true);
                self.request_menu_from_button(WidgetId::Cast);
            }
            WidgetId::Fullscreen => self.execute(Command::ToggleFullscreen),
            WidgetId::Restore => self.leave_pip(),
            WidgetId::Close => self.request_close(),
            WidgetId::OpenFile => self.execute(Command::OpenFile),
            WidgetId::Recent(index) => self.open_recent(usize::from(index)),
            WidgetId::Total => {
                self.show_remaining = !self.show_remaining;
                self.sync_bar();
            }
            WidgetId::Elapsed | WidgetId::Seek | WidgetId::Volume => {}
        }
    }

    // ------------------------------------------------------------------ sliders and tooltip

    fn slider_fraction(&self, id: WidgetId, x_px: i32) -> f32 {
        let Some(ui) = self.ui.as_ref() else { return 0.0 };
        ui.bar.widget(id).map_or(0.0, |w| w.fraction_at(ui.bar_local_x(x_px)))
    }

    fn scrub_to(&mut self, x_px: i32, release: bool) {
        let dur = self.view_duration();
        if dur <= 0.0 {
            return;
        }
        let target = f64::from(self.slider_fraction(WidgetId::Seek, x_px)) * dur;
        if self.cast_active() {
            // The TV jumps once, when the knob is released.
            if release {
                self.cast_seek_to(target);
            } else {
                self.scrub = Some(target);
                self.sync_bar();
            }
            return;
        }
        let precision = if release { SeekPrecision::Exact } else { SeekPrecision::Keyframes };
        self.recent_user_seeked();
        self.engine.run_keyed("seek", move |p| p.seek_absolute_with(target, precision));
        if release {
            self.scrub = None;
            self.seek_shown = Some((target, Instant::now() + theme::SEEK_SETTLE));
        } else {
            self.scrub = Some(target);
        }
        self.sync_bar();
    }

    fn volume_to(&mut self, x_px: i32) {
        let v = (f64::from(self.slider_fraction(WidgetId::Volume, x_px)) * 100.0).round();
        self.set_volume(v, false);
    }

    fn set_volume(&mut self, v: f64, unmute: bool) {
        if self.cast_active() {
            return self.cast_set_volume(v);
        }
        let v = v.clamp(0.0, 130.0);
        self.st.volume = v;
        self.engine.run_keyed("volume", move |p| p.set_volume(v));
        if unmute && self.st.muted && v > 0.0 {
            self.st.muted = false;
            self.engine.run("unmute", |p| p.set_muted(false));
        }
        self.sync_bar();
        self.osd(Osd::Volume(v));
    }

    /// Shows or hides the seek tooltip according to the pointer.
    fn update_tooltip(&mut self) {
        let over_seek = self.controls_visible
            && self.mouse_inside
            && (self.drag == Drag::Seek || (self.drag == Drag::None && self.pressed.is_none() && self.hover == Some(WidgetId::Seek)));
        let dur = self.view_duration();
        if !over_seek || dur <= 0.0 {
            if self.last_tooltip.take().is_some() {
                self.with_ui(|ui| {
                    ui.set_tooltip(None)?;
                    ui.set_thumb(None)
                });
                self.thumb_wanted = None;
                self.thumb_shown_for = None;
                if !self.win.audio && let Some(w) = &self.thumbs {
                    w.cancel();
                }
                // SAFETY: plain timer call.
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_THUMB);
                }
            }
            return;
        }
        let secs = f64::from(self.slider_fraction(WidgetId::Seek, self.mouse.0)) * dur;
        let mut text = fmt_time(secs);
        if let Some(info) = &self.info
            && let Some((i, c)) = info.chapters.iter().enumerate().rev().find(|(_, c)| c.start <= secs + 0.001)
            && !c.title.is_empty()
        {
            text = strings::chapter_tooltip(&text, &strings::chapter(i, &c.title));
        }
        let with_thumb = !self.win.audio && self.info.as_ref().is_some_and(|i| i.video_width > 0)
            && !self.thumbs.as_ref().is_some_and(ThumbWorker::unavailable)
            && self.engine_ready;
        let view = TooltipView { text, anchor_px: self.mouse.0 as f32, with_thumb };
        if self.last_tooltip.as_ref() != Some(&view) {
            let v = view.clone();
            self.with_ui(|ui| ui.set_tooltip(Some(v)));
            self.last_tooltip = Some(view);
        }
        if with_thumb && self.thumb_wanted.is_none_or(|t| (t - secs).abs() > 0.2) {
            self.thumb_wanted = Some(secs);
            // SAFETY: plain timer call; each move restarts the debounce.
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_THUMB, theme::THUMB_DEBOUNCE.as_millis() as u32, None);
            }
        }
    }

    pub fn on_thumb_timer(&mut self) {
        // SAFETY: plain timer call.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_THUMB);
        }
        if self.win.audio {
            return;
        }
        let (Some(secs), Some(info)) = (self.thumb_wanted, self.info.as_ref()) else { return };
        if self.thumb_shown_for.is_some_and(|t| (t - secs).abs() < 0.2) {
            return;
        }
        let path = PathBuf::from(&info.path);
        self.thumb_worker().request(ThumbRequest::Frame { path, secs });
    }

    fn thumb_worker(&mut self) -> &ThumbWorker {
        self.thumbs.get_or_insert_with(|| {
            ThumbWorker::spawn(self.libmpv.clone(), self.thumb_dir.clone(), self.hwnd, WM_THUMB)
        })
    }

    pub fn on_thumb_ready(&mut self) {
        match self.thumbs.as_ref().and_then(ThumbWorker::take_result) {
            Some(ThumbResult::Cover(cover)) => self.on_cover_ready(cover),
            Some(ThumbResult::Frame { secs, image }) if !self.win.audio && self.last_tooltip.is_some() => {
                self.thumb_shown_for = Some(secs);
                let view = self.last_tooltip.clone();
                self.with_ui(|ui| {
                    ui.set_thumb(Some(&image))?;
                    ui.set_tooltip(view)
                });
                self.flush();
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ keyboard

    fn mods() -> Mods {
        // SAFETY: plain key state queries.
        unsafe {
            let down = |vk: VIRTUAL_KEY| GetKeyState(i32::from(vk.0)) < 0;
            Mods { ctrl: down(VK_CONTROL), shift: down(VK_SHIFT), alt: down(VK_MENU) }
        }
    }

    pub fn on_key_down(&mut self, vk: u16, repeat: bool) {
        if self.settings_open && self.settings_key(vk, Self::mods(), repeat) {
            self.activity();
            self.flush();
            return;
        }
        // Any key stops a coasting or returning 360 view.
        self.cancel_view_motion();
        let Some(cmd) = input::map_key(VIRTUAL_KEY(vk), Self::mods(), self.focus.is_some()) else {
            return;
        };
        self.activity();
        if repeat
            && !matches!(
                cmd,
                Command::SeekStep(_)
                    | Command::SeekSecs(_)
                    | Command::VolumeStep(_)
                    | Command::FrameOrMinute(_)
                    | Command::LookStep { .. }
                    | Command::ZoomView(_)
                    | Command::SubtitleDelay(_)
                    | Command::AudioDelay(_)
            )
        {
            return;
        }
        self.execute(cmd);
        self.flush();
    }

    pub fn on_char(&mut self, c: char) {
        if let Some(cmd) = input::map_char(c) {
            self.activity();
            self.execute(cmd);
            self.flush();
        }
    }

    fn focus_clear(&mut self) {
        if let Some(id) = self.focus.take()
            && let Some(w) = self.ui.as_mut().and_then(|u| u.widget_mut(id))
        {
            w.focused = false;
            self.dirty_bar = true;
            self.dirty_empty = true;
        }
    }

    fn move_focus(&mut self, backwards: bool) {
        let Some(ui) = &self.ui else { return };
        let order = if self.empty_visible() {
            ui.empty_widgets.iter().filter(|w| w.is_interactive()).map(|w| w.id).collect()
        } else if self.controls_visible && self.has_media {
            ui.bar.focus_order()
        } else {
            return;
        };
        if order.is_empty() {
            return;
        }
        let current = self.focus.and_then(|f| order.iter().position(|id| *id == f));
        let next = match (current, backwards) {
            (None, false) => 0,
            (None, true) => order.len() - 1,
            (Some(i), false) => (i + 1) % order.len(),
            (Some(i), true) => (i + order.len() - 1) % order.len(),
        };
        self.focus_clear();
        self.focus = Some(order[next]);
        if let Some(w) = self.ui.as_mut().and_then(|u| u.widget_mut(order[next])) {
            w.focused = true;
        }
        self.dirty_bar = true;
        self.dirty_empty = true;
        self.notify_focus_changed();
    }

    // ------------------------------------------------------------------ commands

    pub fn execute(&mut self, cmd: Command) {
        let works_without_media = matches!(
            cmd,
            Command::ToggleFullscreen
                | Command::LeaveFullscreen
                | Command::OpenFile
                | Command::Quit
                | Command::VolumeStep(_)
                | Command::ToggleMute
                | Command::OpenSettings
                | Command::ShowShortcuts
                | Command::ShowMenu
                | Command::ToggleClearerDialogue
                | Command::MoveFocus { .. }
                | Command::ActivateFocused
        );
        if !works_without_media && !self.has_media {
            return;
        }
        // While casting the transport commands go to the TV.
        if self.cast_command(&cmd) {
            return;
        }
        match cmd {
            Command::TogglePause => self.engine.run("toggle pause", |p| p.toggle_pause()),
            Command::ToggleFullscreen => {
                if self.win.is_pip() {
                    self.leave_pip();
                } else {
                    self.toggle_fullscreen();
                }
            }
            Command::LeaveFullscreen => {
                if self.settings_open {
                    self.close_settings();
                } else if self.win.is_pip() {
                    self.leave_pip();
                } else if self.focus.is_some() {
                    self.focus_clear();
                } else if self.win.fullscreen {
                    self.toggle_fullscreen();
                }
            }
            Command::ShowMenu => self.request_menu_at_keyboard_spot(),
            Command::OpenSettings => self.toggle_settings(),
            Command::ShowShortcuts => self.toggle_shortcuts(),
            Command::TogglePip => self.toggle_pip(),
            Command::SeekSecs(s) => self.seek_relative(s),
            Command::SeekStep(d) => self.seek_relative(f64::from(d) * f64::from(self.settings.seek_step_secs)),
            Command::FrameOrMinute(d) => {
                if self.st.paused {
                    if self.win.audio {
                        self.seek_relative(f64::from(d) * 60.0);
                    } else if d > 0 {
                        self.engine.run("frame step", |p| p.frame_step());
                        self.osd(Key::FrameForward);
                    } else {
                        self.engine.run("frame back step", |p| p.frame_back_step());
                        self.osd(Key::FrameBack);
                    }
                } else {
                    self.seek_relative(f64::from(d) * 60.0);
                }
            }
            Command::VolumeStep(d) => {
                let v = input::stepped_volume(self.st.volume, d, self.settings.volume_step);
                self.set_volume(v, d > 0);
            }
            Command::ToggleMute => {
                let muted = !self.st.muted;
                self.st.muted = muted;
                self.engine.run("mute", move |p| p.set_muted(muted));
                self.sync_bar();
                self.osd(if muted { Key::Muted } else { Key::Unmuted });
            }
            Command::SpeedStep(d) => self.set_speed(input::stepped_speed(self.st.speed, d)),
            Command::SpeedReset => self.set_speed(1.0),
            Command::NextChapter => self.step_chapter(1),
            Command::PreviousChapter => self.step_chapter(-1),
            Command::NextFile => self.step_file(true, false),
            Command::PreviousFile => self.step_file(false, false),
            Command::CycleSubtitles => self.cycle_subtitles(),
            Command::CycleAudio => self.cycle_audio(),
            Command::SubtitleDelay(step) => self.change_delay(false, Some(step)),
            Command::AudioDelay(step) => self.change_delay(true, Some(step)),
            Command::ToggleClearerDialogue => self.toggle_clearer_dialogue(),
            Command::CycleRepeat => self.cycle_repeat(),
            Command::RepeatAb => self.cycle_ab_loop(),
            Command::ToggleFillScreen => self.toggle_fill_screen(),
            Command::ShowPlaylist => self.toggle_playlist(),
            Command::OpenFile => dialogs::pick_file(self.hwnd, WM_FILE_PICKED, PickKind::Media),
            Command::Screenshot => self.screenshot(),
            Command::Quit => self.request_close(),
            Command::LookStep { yaw, pitch } => {
                if self.is_360() {
                    self.look_step(yaw, pitch);
                }
            }
            Command::ZoomView(d) => {
                if self.is_360() {
                    self.zoom_view(f64::from(d));
                }
            }
            Command::ResetView => self.reset_view(),
            Command::MoveFocus { backwards } => self.move_focus(backwards),
            Command::ActivateFocused => {
                if let Some(id) = self.focus {
                    self.activate(id);
                }
            }
        }
    }

    fn seek_relative(&mut self, secs: f64) {
        self.recent_user_seeked();
        self.engine.run("seek", move |p| p.seek_relative(secs));
        self.osd(Osd::SeekOffset(secs));
    }

    fn set_speed(&mut self, v: f64) {
        self.st.speed = v;
        self.engine.run("speed", move |p| p.set_speed(v));
        self.osd(Osd::Speed(v));
    }

    fn step_chapter(&mut self, delta: i32) {
        let Some(info) = self.info.as_ref() else { return };
        if info.chapters.is_empty() {
            return;
        }
        let pos = self.st.position;
        // Chapter playing now; going back more than 3 s into it restarts it instead of going to the previous one.
        let current = info.chapters.iter().rposition(|c| c.start <= pos + 0.05).unwrap_or(0);
        let target = if delta > 0 {
            if current + 1 >= info.chapters.len() {
                return;
            }
            current + 1
        } else if pos - info.chapters[current].start > 3.0 {
            current
        } else {
            current.saturating_sub(1)
        };
        let title = info.chapters[target].title.clone();
        if delta > 0 {
            self.engine.run("next chapter", |p| p.next_chapter());
        } else {
            self.engine.run("previous chapter", |p| p.previous_chapter());
        }
        self.osd(Osd::Chapter(target, title));
    }

    fn can_step_file(&self, forward: bool) -> bool {
        self.folder.is_some_and(|(i, n)| self.repeat == Repeat::Folder || if forward { i + 1 < n } else { i > 0 })
    }

    fn step_file(&mut self, forward: bool, play: bool) {
        if !self.can_step_file(forward) {
            self.osd(if forward { Key::LastFile } else { Key::FirstFile });
            return;
        }
        self.cast_leave_for_new_file();
        self.clear_ab_loop();
        if self.win.audio {
            self.clear_cover();
        }
        self.engine.run("change file", move |p| {
            let changed = if forward { p.next_in_folder() } else { p.previous_in_folder() }?;
            if changed && play {
                // mpv pauses at EOF in keep-open mode, including when the shell advances.
                p.set_paused(false)?;
            }
            Ok(())
        });
    }

    fn cycle_subtitles(&mut self) {
        let Some(info) = self.info.as_ref() else { return };
        let subs: Vec<_> = info.tracks.iter().filter(|t| t.kind == TrackKind::Subtitle).collect();
        if subs.is_empty() {
            self.osd(Key::NoSubtitles);
            return;
        }
        let current = self.st.subtitle_track.and_then(|id| subs.iter().position(|t| t.id == id));
        // off -> first -> ... -> last -> off
        let next = match current {
            None => Some(0),
            Some(i) if i + 1 < subs.len() => Some(i + 1),
            Some(_) => None,
        };
        let track = next.map(|i| subs[i].clone());
        let target = track.as_ref().map(|t| t.id);
        self.auto_user_chose_subtitle();
        self.st.subtitle_track = target;
        self.engine.run("subtitle track", move |p| p.select_subtitle(target));
        self.sync_bar();
        self.cast_tracks_changed();
        match track {
            Some(track) => self.osd(Osd::SubtitleTrack(Some(track))),
            None => self.osd(Key::SubtitlesOff),
        }
    }

    fn cycle_audio(&mut self) {
        let Some(info) = self.info.as_ref() else { return };
        let audio: Vec<_> = info.tracks.iter().filter(|t| t.kind == TrackKind::Audio).collect();
        if audio.is_empty() {
            self.osd(Key::NoAudioTracks);
            return;
        }
        let current = self.st.audio_track.and_then(|id| audio.iter().position(|t| t.id == id));
        let track = audio[current.map_or(0, |i| (i + 1) % audio.len())].clone();
        let id = track.id;
        self.st.audio_track = Some(id);
        self.engine.run("audio track", move |p| p.select_audio(id));
        self.cast_tracks_changed();
        self.osd(Osd::AudioTrack(Some(track)));
    }

    fn screenshot(&mut self) {
        if self.win.audio {
            return;
        }
        let Some(dir) = dialogs::screenshots_dir() else {
            self.osd(Osd::error(Key::ScreenshotFailed));
            return;
        };
        let base = sanitize_file_name(&self.title);
        let base = if base.is_empty() { strings::app_name().to_string() } else { base };
        let path = dir.join(format!("{base} {}.png", local_timestamp()));
        self.engine.run_notify("screenshot", Key::ScreenshotSaved, Key::ScreenshotFailed, move |p| {
            std::fs::create_dir_all(&dir)?;
            p.screenshot(&path)
        });
    }
}

/// What to tell about an Insta360 file that just loaded: it plays as its low-resolution preview, or
/// the other half of the recording is not on disk.
fn insta360_notice(info: &MediaInfo) -> Option<Osd> {
    if info.insta360_preview {
        return Some(Osd::warning(Key::OsdInsta360Preview));
    }
    if !info.insta360_missing_twin {
        return info.insta360_missing_lens.then(|| Osd::warning(Key::OsdInsta360MissingLens));
    }
    // The other file of the pair: missing, or there but unusable.
    let twin = lanterna_core::insta360::twin_of(Path::new(&info.path))?;
    let name = twin.file_name()?.to_string_lossy().into_owned();
    Some(Osd::warning(Osd::Message(strings::text_with(Key::OsdInsta360MissingTwin, &[("file", &name)]))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn end_session_flags_decide_the_action() {
        assert_eq!(end_session_action(0), EndSessionAction::Save);
        assert_eq!(end_session_action(0x8000_0000), EndSessionAction::Save);
        assert_eq!(end_session_action(ENDSESSION_CLOSEAPP), EndSessionAction::SaveAndClose);
        assert_eq!(end_session_action(ENDSESSION_CLOSEAPP | 0x8000_0000), EndSessionAction::SaveAndClose);
    }

    #[test]
    fn insta360_notices_are_warnings_and_the_missing_twin_comes_first() {
        let mut info = MediaInfo {
            path: String::new(), duration: 0.0, title: None, kind: MediaKind::Video, artist: None, album: None,
            video_width: 0, video_height: 0, video_rotation: 0, tracks: Vec::new(), chapters: Vec::new(),
            resume_position: None, projection: Projection::flat(), insta360_missing_twin: false,
            insta360_missing_lens: false, insta360_preview: false, loaded_at: Instant::now(),
        };
        assert!(insta360_notice(&info).is_none());
        info.insta360_missing_lens = true;
        let lens = insta360_notice(&info).unwrap();
        assert_eq!(lens.severity(), lanterna_kit::notice::Severity::Warning);
        assert_eq!(lens.text(), strings::text(Key::OsdInsta360MissingLens));
        info.insta360_preview = true;
        assert_eq!(insta360_notice(&info).unwrap().text(), strings::text(Key::OsdInsta360Preview));
    }

    #[test]
    fn file_names_are_sanitised() {
        assert_eq!(sanitize_file_name("a:b/c*d?"), "a_b_c_d_");
        assert_eq!(sanitize_file_name("  film.  "), "film");
        assert_eq!(sanitize_file_name(&"x".repeat(100)).len(), 60);
        assert_eq!(sanitize_file_name(""), "");
    }

    #[test]
    fn device_loss_codes_are_recognised() {
        assert!(is_device_lost(windows::core::HRESULT(0x887A0005u32 as i32)));
        assert!(is_device_lost(windows::core::HRESULT(0x8899000Cu32 as i32)));
        assert!(!is_device_lost(windows::core::HRESULT(0x80004005u32 as i32)));
    }
}
