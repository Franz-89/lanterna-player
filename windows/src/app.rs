//! Application state and behaviour. The window procedure (`window/wndproc.rs`) translates Win32
//! messages into calls on [`App`]; everything here runs on the UI thread.

use crate::audio_mode::frame::PanelDrag;
use crate::controls::thumb::{CoverArt, ThumbWorker};
use crate::draw::anim::Animator;
use crate::draw::widgets::WidgetId;
use crate::draw::{TooltipView, Ui};
use crate::menus::menu::{self, Aspect};
use crate::video::engine::{Engine, Events};
use crate::window::WindowState;
use lanterna_core::video360::look::{Inertia, LookDrag};
use lanterna_core::{
    MediaInfo, MediaProfile, PlaybackState, Projection, ProjectionOverride, Repeat, Settings,
    ViewState,
};
use std::cell::{Cell, OnceCell, RefCell};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

mod animation;
mod draw;
mod integrations;
mod lifecycle;
pub use lifecycle::{local_app_data, thumbnails_dir};
pub mod single;

use crate::controls::osd::Osd;
use crate::empty_state::recent_ui;
use crate::i18n::language;
use crate::panels::settings::preferences::{self, AbLoop};
use crate::speech::speech_ui;

pub(crate) fn video_dimensions(info: &MediaInfo) -> (u32, u32) {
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
/// A texture of the 3D model on screen is decoded (from a worker thread).
pub const WM_MODEL: u32 = WM_APP + 9;
/// A thread of the conversion session has something to take in.
pub const WM_CONVERT: u32 = WM_APP + 10;
/// The answer to the question about closing during a conversion (1 in `wParam` is yes).
pub const WM_CONVERT_CLOSE: u32 = WM_APP + 11;
/// Files were let go over the window while it answers drags.
pub const WM_CONVERT_DROP: u32 = WM_APP + 12;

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
/// Retries a failed rebuild of the UI layer (the GPU may still be resetting after a resume).
pub const TIMER_REBUILD: usize = 14;
pub const TIMER_STATISTICS: usize = 15;
/// Follows the position through skippable chapters and the next-episode trigger, and the sleep timer.
pub const TIMER_SERIES: usize = 16;
pub const TIMER_REMOTE: usize = 17;
pub const TIMER_VOLUME_COLLAPSE: usize = 18;
pub const TIMER_BAR_TOOLTIP: usize = 19;
/// Ends a run of key presses in the photo editor.
pub const TIMER_EDIT_KEYS: usize = 20;
/// The crop frame follows the picture of the player.
pub const TIMER_EDIT_FOLLOW: usize = 21;
/// Shows the name of an icon of the photo editor.
pub const TIMER_EDIT_TIP: usize = 22;
/// The next time the transcript panel waits for.
pub const TIMER_TRANSCRIPT: usize = 23;
/// Shows the tooltip of the transcript panel.
pub const TIMER_TRANSCRIPT_TIP: usize = 24;
/// Takes in the conversion session again, a frame after the last time.
pub const TIMER_CONVERT: usize = 25;

/// Every timer of the app, for the shutdown paths.
pub const ALL_TIMERS: [usize; 25] = [
    TIMER_ANIM,
    TIMER_IDLE,
    TIMER_CLICK,
    TIMER_OSD,
    TIMER_THUMB,
    TIMER_MEASURE,
    TIMER_MEASURE_LIMIT,
    TIMER_INTEGRATE,
    TIMER_UPDATE,
    TIMER_CAST_SEARCH,
    TIMER_CAST_TICK,
    TIMER_CAST_RECAST,
    TIMER_WORKING,
    TIMER_REBUILD,
    TIMER_STATISTICS,
    TIMER_SERIES,
    TIMER_REMOTE,
    TIMER_VOLUME_COLLAPSE,
    TIMER_BAR_TOOLTIP,
    TIMER_EDIT_KEYS,
    TIMER_EDIT_FOLLOW,
    TIMER_EDIT_TIP,
    TIMER_TRANSCRIPT,
    TIMER_TRANSCRIPT_TIP,
    TIMER_CONVERT,
];

/// Frame interval while something animates.
const ANIM_INTERVAL_MS: u32 = 16;
pub(crate) const WORKING_INTERVAL_MS: u32 = 33;

pub struct Options {
    pub starts_with_media: bool,
    pub measure: bool,
    pub dpi_override: Option<u32>,
    /// This is the copy Setup registered and no `--profile-dir` was given: only then does the
    /// app check for, download or install updates.
    pub updates_allowed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Drag {
    None,
    Seek(crate::platform::util::Rect),
    Volume,
}

#[derive(Clone, Copy)]
pub(crate) struct VideoFit {
    pub(crate) size: (u32, u32),
    pub(crate) center_on_monitor: bool,
    /// The file came after audio: the fit runs whatever shape the user gave the window.
    pub(crate) forced: bool,
}

/// Whether a fit is forced: the file came after audio, or the fit waiting for a normal window was.
pub(crate) fn forced_fit(pending: Option<VideoFit>, from_audio: bool) -> bool {
    from_audio || pending.is_some_and(|fit| fit.forced)
}

/// Whether the window's own geometry can be saved: while a forced fit waits, the normal window still has
/// the size of the audio one.
pub(crate) fn geometry_is_the_users(pending: Option<VideoFit>) -> bool {
    !forced_fit(pending, false)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum FitAction {
    Apply,
    /// Waits until the window is normal again.
    Defer,
    Drop,
}

/// What a loaded file does with the window fit.
pub(crate) fn fit_action(should_fit: bool, can_fit: bool) -> FitAction {
    match (should_fit, can_fit) {
        (false, _) => FitAction::Drop,
        (true, true) => FitAction::Apply,
        (true, false) => FitAction::Defer,
    }
}

/// Left button pressed on the video, not yet a click or a window drag.
#[derive(Debug, Clone, Copy)]
pub(crate) struct VideoPress {
    pub(crate) x: i32,
    pub(crate) y: i32,
}

/// Everything `App::new` needs from `main`.
pub struct AppInit {
    pub hwnd: HWND,
    pub container: HWND,
    pub opts: Options,
    pub settings: Settings,
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    /// Where the seek-preview thumbnails are cached.
    pub thumb_dir: PathBuf,
    pub speech_dirs: crate::speech::Dirs,
    pub libmpv: PathBuf,
    pub engine: Engine,
    pub events: Arc<Events>,
    pub win: WindowState,
}

pub struct App {
    pub hwnd: HWND,
    pub(crate) container: HWND,
    pub(crate) opts: Options,
    pub(crate) settings: Settings,
    pub(crate) config_dir: PathBuf,
    pub(crate) data_dir: PathBuf,
    pub(crate) libmpv: PathBuf,
    pub(crate) thumb_dir: PathBuf,
    pub(crate) registry_auto_update: OnceCell<Option<bool>>,
    pub(crate) startup_version_checked: bool,
    pub(crate) update_checked: bool,
    /// State of the manual check for updates (settings panel).
    pub(crate) update_check: crate::panels::settings::settings_panel::UpdateCheckStatus,
    /// A manual check downloaded an installer: it runs on exit even with automatic updates off.
    pub(crate) manual_update_ready: bool,
    pub(crate) engine: Engine,
    pub(crate) events: Arc<Events>,
    pub(crate) ui: Option<Ui>,
    rebuild_pending: bool,
    /// Failed rebuilds in a row (drives the retry delay).
    rebuild_attempts: u32,
    pub(crate) needs_commit: bool,
    pub(crate) dirty_bar: bool,
    pub(crate) dirty_empty: bool,
    pub(crate) scale: f32,
    pub(crate) anim: Animator,
    anim_timer: bool,
    pub(crate) working_timer: bool,
    pub(crate) win: WindowState,
    pub(crate) audio_resize_start: Option<u32>,
    pub(crate) panel_drag: Option<PanelDrag>,
    /// Windows is running its move or size loop for the window.
    pub(crate) in_move_loop: bool,
    pub(crate) center_first_video: bool,
    /// A fit inherited from an audio-to-video transition that waits for the window to restore.
    pub(crate) video_fit_pending: Option<VideoFit>,
    integrations: integrations::Integrations,
    pub(crate) language_updates: language::LanguageUpdates,
    /// The TVs found and the cast mode.
    pub(crate) cast: crate::cast::CastState,
    pub(crate) remote: crate::phone_remote::PhoneRemote,
    /// Generated subtitles: the run in progress and the track it feeds.
    pub(crate) speech: speech_ui::SpeechUi,
    /// The transcript of the open audio file.
    pub(crate) transcript: crate::transcript::TranscriptUi,
    pub(crate) subtitle_sync: crate::tracks::sync::SubtitleUi,

    // context menu, overlays and window modes
    pub(crate) pending_menu: Option<menu::Anchor>,
    pub(crate) menu_open: bool,
    pub(crate) repeat: Repeat,
    pub(crate) ab_loop: AbLoop,
    pub(crate) shuffled: bool,
    pub(crate) fill_screen: bool,
    pub(crate) devices: preferences::Devices,
    pub(crate) recent: recent_ui::History,
    pub(crate) aspect: Aspect,
    pub(crate) topmost: bool,
    /// A side panel is open (the settings, or the About panel when `about_open`).
    pub(crate) settings_open: bool,
    pub(crate) about_open: bool,
    /// The conversion panel takes the overlay slot.
    pub(crate) convert_open: bool,
    /// The conversion, from the first time its panel is opened.
    pub(crate) convert: crate::panels::convert::ConvertState,
    /// The keyboard shortcuts panel takes the overlay slot (F1).
    pub(crate) shortcuts_open: bool,
    pub(crate) playlist_open: bool,
    pub(crate) gear_open: bool,
    pub(crate) gear_status: Option<lanterna_core::menu::GearDeps>,
    pub(crate) statistics_poll: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// The information panel of the picture is open: cleared when it closes, so a late read is dropped.
    pub(crate) image_info_poll: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub(crate) photo_edit: crate::panels::photo_edit::PhotoEdit,
    pub(crate) address_dialog_open: bool,
    pub(crate) dirty_settings: bool,
    /// Name of the subtitle file loaded from disk (its track is not in the file's own track list).
    // playback model
    pub(crate) st: PlaybackState,
    pub(crate) file_prefs: lanterna_core::FilePrefs,
    pub(crate) log_colors: lanterna_core::media::log_video::LogColors,
    /// The load the open `.cube` dialog was started for.
    pub(crate) lut_target: Option<std::time::Instant>,
    pub(crate) info: Option<MediaInfo>,
    pub(crate) last_subtitle_track: Option<i64>,
    pub(crate) last_secondary_subtitle_track: Option<i64>,
    pub(crate) has_media: bool,
    pub(crate) profile: MediaProfile,
    pub(crate) loading: bool,
    /// Another file of the folder or list was asked for by a step and has not loaded: only the phone and the
    /// series session wait for it (`loading` also greys the bar, the menus and the panels).
    pub(crate) stepping: bool,
    pub(crate) engine_ready: bool,
    pub(crate) folder: Option<(usize, usize)>,
    pub(crate) show_remaining: bool,
    pub(crate) title: String,

    // controls and pointer
    pub(crate) controls_visible: bool,
    /// Last subtitle inset sent to mpv: (inset px, window height px).
    pub(crate) sub_inset: (Option<u32>, u32),
    pub(crate) last_activity: Instant,
    pub(crate) mouse: (i32, i32),
    pub(crate) mouse_inside: bool,
    pub(crate) leave_tracked: bool,
    pub(crate) hover: Option<WidgetId>,
    pub(crate) pressed: Option<WidgetId>,
    pub(crate) drag: Drag,
    pub(crate) press: Option<VideoPress>,
    /// The drag that orbits or pans the 3D model.
    pub(crate) model_drag: Option<crate::model_view::input::ModelDrag>,
    /// The last distance between two fingers of a pinch.
    pub(crate) pinch_distance: Option<u64>,
    /// The 3D model on screen.
    pub(crate) model: crate::model_view::host::ModelHost,
    pub(crate) ignore_next_up: bool,
    /// Wheel movement not yet worth a volume step.
    pub(crate) wheel_rest: lanterna_core::input::WheelSteps,
    pub(crate) focus: Option<WidgetId>,
    pub(crate) focus_visible: bool,
    pub(crate) scrub: Option<f64>,
    pub(crate) seek_shown: Option<(f64, Instant)>,
    osd_alpha: f32,
    pub(crate) osd_message: Option<Osd>,
    pub(crate) glyph_progress: f32,

    // thumbnails
    pub(crate) thumbs: Option<ThumbWorker>,
    pub(crate) cover: Option<Arc<CoverArt>>,
    pub(crate) thumb_wanted: Option<f64>,
    pub(crate) thumb_shown_for: Option<f64>,
    pub(crate) last_tooltip: Option<TooltipView>,
    pub(crate) bar_tooltip_candidate: Option<WidgetId>,
    pub(crate) bar_tooltip_for: Option<WidgetId>,
    pub(crate) volume_opening: lanterna_core::controls::VolumeOpening,

    // 360 video
    pub(crate) projection: Projection,
    /// The manual 360 choice of the menu for the current file.
    pub(crate) proj_choice: Option<ProjectionOverride>,
    pub(crate) look: Option<LookDrag>,
    /// Active pan drag on a zoomed flat image (last client pixel position).
    pub(crate) image_pan: Option<(i32, i32)>,
    pub(crate) inertia: Option<Inertia>,
    pub(crate) inertia_t: Instant,
    /// Start and end of the running animated reset of the view.
    pub(crate) view_reset: Option<(ViewState, ViewState)>,
    /// The left button went down on the orient.
    pub(crate) orient_pressed: bool,
    /// Origin of the seconds in drag samples.
    pub(crate) epoch: Instant,
    /// Skip button, next-episode button and sleep timer.
    pub(crate) series: crate::series::SeriesState,

    pub(crate) shutting_down: bool,
    pub(crate) closing_engine: bool,
    pub(crate) closing_recent: bool,
    /// Set by input handling; the window procedure starts the (modal) window drag after the handler returns.
    pub pending_window_drag: Option<(i32, i32)>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static DEFERRED: Cell<u32> = const { Cell::new(0) };
    static DEFERRED_END_SESSION: Cell<u32> = const { Cell::new(0) };
}

/// Work that arrived while the application state was borrowed and runs right after.
pub const DEFER_SIZE: u32 = 1;
/// A `WM_CORE` wake-up arrived while the state was borrowed: the events are drained afterwards.
pub const DEFER_CORE: u32 = 2;
/// A `WM_EXTERNAL_REQUEST` arrived while the state was borrowed.
pub const DEFER_EXTERNAL: u32 = 4;
/// A `WM_CLOSE` arrived while the state was borrowed.
pub const DEFER_CLOSE: u32 = 8;
/// A `WM_ENDSESSION` arrived while the state was borrowed (its flags are in `DEFERRED_END_SESSION`).
pub const DEFER_END_SESSION: u32 = 16;
/// A `WM_MODEL` wake-up arrived while the state was borrowed.
pub const DEFER_MODEL: u32 = 32;
/// A `WM_CONVERT` wake-up arrived while the state was borrowed.
pub const DEFER_CONVERT: u32 = 64;
/// The close question was answered while the state was borrowed: close, or stay.
pub const DEFER_CONVERT_CLOSE: u32 = 128;
pub const DEFER_CONVERT_STAY: u32 = 256;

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

/// Defers the save of `WM_ENDSESSION` with the flags it carried.
pub fn defer_end_session(flags: u32) {
    DEFERRED_END_SESSION.with(|d| d.set(flags));
    defer(DEFER_END_SESSION);
}

/// The deferred work flags, cleared.
fn take_deferred() -> u32 {
    DEFERRED.with(|d| d.replace(0))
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
    if flags & ENDSESSION_CLOSEAPP != 0 {
        EndSessionAction::SaveAndClose
    } else {
        EndSessionAction::Save
    }
}

pub fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Result<R, Unavailable> {
    APP.with(|cell| {
        let mut guard = cell.try_borrow_mut().map_err(|_| Unavailable::Busy)?;
        let app = guard.as_mut().ok_or(Unavailable::NotInstalled)?;
        let result = f(app);
        loop {
            let flags = take_deferred();
            if flags == 0 {
                break;
            }
            if flags & DEFER_SIZE != 0 {
                app.on_size();
            }
            if flags & DEFER_CORE != 0 {
                app.on_core_events();
            }
            if flags & DEFER_EXTERNAL != 0 {
                app.on_external_requests();
            }
            if flags & DEFER_END_SESSION != 0 {
                let end = DEFERRED_END_SESSION.with(Cell::get);
                app.end_session(end);
            }
            if flags & DEFER_MODEL != 0 {
                app.on_model_wake();
            }
            if flags & DEFER_CONVERT != 0 {
                app.on_convert_wake();
            }
            if flags & (DEFER_CONVERT_CLOSE | DEFER_CONVERT_STAY) != 0 {
                app.on_convert_close_answer(flags & DEFER_CONVERT_CLOSE != 0);
            }
            if flags & DEFER_CLOSE != 0 {
                app.close_requested();
            }
        }
        Ok(result)
    })
}

#[cfg(test)]
mod tests;
