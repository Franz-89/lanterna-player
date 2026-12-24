//! Bridge between the UI thread and `lanterna-core`.
//!
//! * [`Events`] receives core callbacks (on the core's event thread), coalesces them and wakes the
//!   UI thread with one posted message; the UI drains the queue.
//! * [`Engine`] owns a worker thread that loads libmpv at process start, creates the `Player` as
//!   soon as the window exists and then executes commands in order, so the UI thread never
//!   waits for mpv. Commands with a key (seeks while scrubbing) replace a pending command of the
//!   same key instead of piling up.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use lanterna_core::image::save::{EditError, Saved};
use lanterna_core::library::playlist::{
    OpenNotice, OpenSelection, OpenSelectionPolicy, OpenTarget, natural_cmp, prepare_open,
    split_addresses,
};
use lanterna_core::media::profile::WindowLayout;
use lanterna_core::video360::insta360::full_resolution_offer;
use lanterna_core::{
    CoreError, EditEnd, EndReason, MediaInfo, MediaProfile, PlaybackState, Player, PlayerConfig,
    PlayerListener, Projection, Result as CoreResult, Settings, Track,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use lanterna_core::controls::notice::Severity;

use crate::panels::photo_edit::EditNews;
use crate::platform::timing;
use crate::strings::Key;

/// Posted to the main window when `Events` has something to drain.
pub const WM_CORE: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 1;

#[derive(Debug, Clone)]
pub enum CoreEvent {
    State(PlaybackState),
    /// Boxed: `MediaInfo` is far larger than every other event.
    Loaded(Box<MediaInfo>, Option<u32>),
    /// The loaded file's track list changed (an external subtitle was added, ...).
    TracksChanged(Vec<Track>),
    Ended(EndReason),
    /// The file that was playing is gone (it failed to play) or nothing started.
    Error(String),
    AddressError(String),
    AddressPicked(windows::core::Result<Option<String>>),
    /// The rows of the information panel, read for the picture at the path.
    ImageInfo(
        Arc<AtomicBool>,
        String,
        Option<Vec<lanterna_core::image::InfoRow>>,
    ),
    Statistics(
        Arc<AtomicBool>,
        Option<Box<lanterna_core::engine::player::PlaybackStatistics>>,
    ),

    /// The save dialog of the transcript is done: whether the file was written, `None` when it
    /// was cancelled.
    TranscriptSaved(Option<bool>),

    /// An open request was refused before the playing file was touched (a folder, a path that
    /// vanished, no media in the selection): the old file still plays, so the shell keeps it.
    OpenRefused(String),
    /// An unsupported camera RAW file was opened; playback stays untouched and the shell shows a
    /// maker-specific notice.
    UnsupportedRaw(String),
    /// A 3D model file was refused: the feature it needs that is not supported, or `None` when the
    /// file is damaged. The file that was open stays open.
    ModelRefused(Option<String>),
    /// A Blender file is being prepared in the background (`true`), or no longer is. The file that was
    /// open stays open and plays meanwhile.
    Preparing(bool),
    /// The first frame after loading was displayed.
    FirstFrame,
    /// The 360 mode of the current file changed (a manual choice).
    /// Boxed: a dual-fisheye projection carries the lens geometry.
    Projection(Box<Projection>),
    /// The player exists and has been given the first file.
    Ready,
    /// The player could not be created.
    Failed(String),
    /// Ask about replacing an explicitly opened preview before this open job loads it.
    Insta360FullResolution {
        answer: Sender<bool>,
        stop: Arc<AtomicBool>,
    },
    /// String key for the on-screen display, from a worker thread.
    Notice(Key, Severity),
    FilePreferences {
        path: String,
        prefs: lanterna_core::FilePrefs,
    },
    DelayChanged {
        path: String,
        audio: bool,
        ms: i64,
    },
    /// The log conversion of the file, read back from the player.
    LogColors {
        path: String,
        choice: lanterna_core::media::log_video::LogColors,
    },
    /// The conversion asked for could not be applied.
    LogColorsFailed {
        file: String,
        reason: String,
    },
    /// The remembered conversion could not be applied when the file opened; it plays without it.
    LogColorsGone {
        file: String,
        reason: String,
    },
    Rotated {
        path: String,
        degrees: u32,
        effective: u32,
    },
    /// The A-B loop was refused because the file it was set for is no longer the loaded one.
    AbLoopRefused {
        path: String,
    },
    PlaylistChanged {
        merged: bool,
    },
    /// The remembered audio device was looked up in a non-empty device list.
    AudioDevice {
        name: String,
        present: bool,
    },
    /// The audio devices mpv lists now, as (name, description).
    AudioDevices(Vec<(String, String)>),
    Recent {
        generation: u64,
        entries: Vec<lanterna_core::RecentEntry>,
    },
    RecentStopped,
    /// Part of an open request was left out (an address among files, several addresses): said on
    /// the screen, playback untouched.
    OpenNotice(String),
    /// Version to announce on the on-screen display after an update.
    UpdateNotice(String),
    /// A check for updates the user asked for finished.
    UpdateCheck(crate::updates::update::CheckOutcome),
    /// The worker finished shutting the player down.
    ShutdownDone,
    /// Something happened with TV casting (a search finished, the TV reported, ...).
    Cast(lanterna_core::cast::session::CastEvent),
    RemoteReady(
        Arc<AtomicBool>,
        Result<lanterna_core::cast::http::remote::RemoteNetwork, crate::cast::Failure>,
    ),
    RemoteCommands,
    /// Generated or translated subtitles: a run reported something.
    Speech(crate::speech::SpeechEvent),
    SubtitleSync(crate::tracks::sync::Event),
    /// The intro of a series was marked or searched for.
    Intro(crate::series::intro::Event),
    /// Legacy online translation keys in Windows Credential Manager were removed.
    CredentialsCleaned,
    /// The photo editor: what became of its requests, and what the player says by itself.
    Edit(EditNews),
    /// The sleep timer's countdown dialog closed; how it ended.
    PowerAnswer(u64, lanterna_core::media::sleep::PowerAnswer),
}

/// Queue of events for the UI thread.
pub struct Events {
    hwnd: AtomicIsize,
    queue: Mutex<Vec<CoreEvent>>,
    loaded_at: Mutex<Option<Instant>>,
    pending: AtomicBool,
}

impl Events {
    pub fn new() -> Arc<Events> {
        Arc::new(Events {
            hwnd: AtomicIsize::new(0),
            queue: Mutex::new(Vec::new()),
            loaded_at: Mutex::new(None),
            pending: AtomicBool::new(false),
        })
    }

    pub fn set_hwnd(&self, hwnd: HWND) {
        self.hwnd.store(hwnd.0 as isize, Ordering::SeqCst);
        // Events pushed before the window existed are waiting.
        if !lock(&self.queue).is_empty() {
            self.wake();
        }
    }

    fn wake(&self) {
        let h = self.hwnd.load(Ordering::SeqCst);
        if h != 0 && !self.pending.swap(true, Ordering::SeqCst) {
            // SAFETY: posting to a window handle; if the window is gone the call just fails.
            unsafe {
                let _ = PostMessageW(Some(HWND(h as *mut _)), WM_CORE, WPARAM(0), LPARAM(0));
            }
        }
    }

    pub(crate) fn loaded_at(&self) -> Option<Instant> {
        *lock(&self.loaded_at)
    }

    pub(crate) fn matches_load(&self, player: &Player, load: Instant, path: &str) -> bool {
        self.loaded_at() == Some(load) && player.state().path.as_deref() == Some(path)
    }

    pub fn push(&self, ev: CoreEvent) {
        if let CoreEvent::Loaded(info, _) = &ev {
            *lock(&self.loaded_at) = Some(info.loaded_at);
        }
        {
            let mut q = lock(&self.queue);
            // Only the newest playback state matters; so does the newest position of the TV.
            if let (CoreEvent::State(_), Some(last @ CoreEvent::State(_))) = (&ev, q.last_mut()) {
                *last = ev;
            } else if matches!((&ev, q.last()), (CoreEvent::Cast(new), Some(CoreEvent::Cast(old))) if new.replaces(old))
                && let Some(last) = q.last_mut()
            {
                *last = ev;
            } else {
                q.push(ev);
            }
        }
        self.wake();
    }

    /// Takes everything queued so far. Re-arms the wake-up first so nothing pushed meanwhile is lost.
    pub fn drain(&self) -> Vec<CoreEvent> {
        self.pending.store(false, Ordering::SeqCst);
        std::mem::take(&mut *lock(&self.queue))
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The core listener: forwards everything to [`Events`].
struct UiListener {
    events: Arc<Events>,
    config_dir: PathBuf,
    audio_width: OnceLock<Option<u32>>,
}

impl PlayerListener for UiListener {
    fn on_state_changed(&self, state: PlaybackState) {
        self.events.push(CoreEvent::State(state));
    }
    fn on_file_loaded(&self, info: MediaInfo) {
        timing::mark_loaded_at(info.loaded_at);
        let audio_width = if MediaProfile::for_info(&info).layout == WindowLayout::Compact {
            *self
                .audio_width
                .get_or_init(|| crate::audio_mode::frame::load_audio_width(&self.config_dir))
        } else {
            None
        };
        self.events
            .push(CoreEvent::Loaded(Box::new(info), audio_width));
    }
    fn on_tracks_changed(&self, tracks: Vec<Track>) {
        self.events.push(CoreEvent::TracksChanged(tracks));
    }
    fn on_end_of_file(&self, reason: EndReason) {
        self.events.push(CoreEvent::Ended(reason));
    }
    fn on_error(&self, message: String) {
        self.events.push(CoreEvent::Error(message));
    }
    fn on_address_error(&self, message: String) {
        self.events.push(CoreEvent::AddressError(message));
    }
    fn on_projection_changed(&self, projection: Projection) {
        self.events
            .push(CoreEvent::Projection(Box::new(projection)));
    }
    fn on_log_colors_unavailable(&self, file: String, reason: String) {
        self.events.push(CoreEvent::LogColorsGone { file, reason });
    }
    fn on_file_skipped(&self, message: String) {
        // One file of a selection: the next one is on its way, so nothing here goes.
        log::warn!("skipped a file of the selection: {message}");
        self.events
            .push(CoreEvent::Notice(Key::ErrorOpen, Severity::Error));
    }
    fn on_slow_playback(&self) {
        self.events
            .push(CoreEvent::Notice(Key::OsdInsta360Slow, Severity::Warning));
    }
    fn on_file_preparing(&self, preparing: bool) {
        self.events.push(CoreEvent::Preparing(preparing));
    }
    fn on_model_refused(&self, feature: Option<String>) {
        self.events.push(CoreEvent::ModelRefused(feature));
    }
    fn on_picture_rotation_saved(&self, written: bool) {
        // A turn that is written needs no word: the view was turned already. One that could not be
        // stays on the view only, and the user is told.
        if !written {
            self.events
                .push(CoreEvent::Notice(Key::RotationNotSaved, Severity::Warning));
        }
    }
    fn on_edit_ready(&self, result: Result<(), EditError>) {
        self.events.push(CoreEvent::Edit(EditNews::Ready(result)));
    }
    fn on_edit_saved(&self, result: Result<Saved, EditError>) {
        self.events.push(CoreEvent::Edit(EditNews::Saved(result)));
    }
    fn on_edit_ended(&self, reason: EditEnd) {
        self.events.push(CoreEvent::Edit(EditNews::Ended(reason)));
    }
    fn on_playback_restarted(&self) {
        if !timing::first_frame_done() {
            timing::mark_first_frame();
            self.events.push(CoreEvent::FirstFrame);
        }
    }
}

/// What the worker needs once the window exists.
pub struct BootParams {
    /// Native handle of the video container window.
    pub wid: i64,
    pub settings: Settings,
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub files: Vec<PathBuf>,
    pub mpv_options: Vec<(String, String)>,
}

type Job = Box<dyn FnOnce(&Player) + Send>;

struct QueuedJob {
    key: Option<&'static str>,
    run: Job,
}

struct Queue {
    jobs: VecDeque<QueuedJob>,
    closed: bool,
}

struct Shared {
    queue: Mutex<Queue>,
    cv: Condvar,
    player: Mutex<Option<Arc<Player>>>,
    burst: Mutex<OpenBurst>,
    /// True while the worker owns, or is about to create, a `Player` and will post `ShutdownDone`.
    live: AtomicBool,
}

/// Open requests closer together than this belong to one Explorer multi-selection: Explorer starts
/// one `lanterna.exe` per selected file (up to 15) almost at once, and each forwards its file to the
/// running window. A request inside the window is added to the selection instead of replacing it.
pub const OPEN_BURST_WINDOW: Duration = Duration::from_millis(1500);

/// The explicit selection the current playlist was built from and when it last grew.
#[derive(Default)]
struct OpenBurst {
    last: Option<Instant>,
    selection: Vec<PathBuf>,
}

/// What to do with an open request.
#[derive(Debug, PartialEq, Eq)]
enum OpenPlan {
    /// Play the paths as a new playlist.
    Replace(Vec<PathBuf>),
    /// Keep playing; the playlist becomes this (the earlier selection plus the new paths, in order).
    Merge(Vec<PathBuf>),
}

/// Decides between replacing the playlist and growing the selection. `at` is when the request
/// arrived; `None` (the user opened something by hand) always replaces and starts no burst.
fn plan_open(
    burst: &mut OpenBurst,
    at: Option<Instant>,
    window: Duration,
    incoming: Vec<PathBuf>,
) -> OpenPlan {
    let joins = match (at, burst.last) {
        (Some(at), Some(last)) => {
            at.saturating_duration_since(last) <= window && !burst.selection.is_empty()
        }
        _ => false,
    };
    burst.last = at;
    if joins {
        burst.selection = merge_selection(&burst.selection, &incoming);
        OpenPlan::Merge(burst.selection.clone())
    } else {
        burst.selection.clone_from(&incoming);
        OpenPlan::Replace(incoming)
    }
}

/// Both lists together in natural filename order, without duplicates.
fn merge_selection(current: &[PathBuf], incoming: &[PathBuf]) -> Vec<PathBuf> {
    let key = |p: &PathBuf| p.to_string_lossy().to_lowercase();
    let mut all: Vec<PathBuf> = Vec::with_capacity(current.len() + incoming.len());
    for path in current.iter().chain(incoming) {
        if !all.iter().any(|known| key(known) == key(path)) {
            all.push(path.clone());
        }
    }
    let name = |p: &PathBuf| {
        p.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    all.sort_by(|a, b| natural_cmp(&name(a), &name(b)).then_with(|| key(a).cmp(&key(b))));
    all
}

/// Handle used by the UI thread.
#[derive(Clone)]
pub struct Engine {
    shared: Arc<Shared>,
    events: Arc<Events>,
}

/// Keeps libmpv mapped for the whole run once the worker has loaded it.
static LIBMPV: OnceLock<libloading::Library> = OnceLock::new();

/// Starts the worker thread, which begins loading `libmpv` immediately. Send [`BootParams`]
/// through the returned sender when the window exists.
pub fn start(libmpv: PathBuf, events: Arc<Events>) -> (Engine, Sender<BootParams>) {
    let shared = Arc::new(Shared {
        queue: Mutex::new(Queue {
            jobs: VecDeque::new(),
            closed: false,
        }),
        cv: Condvar::new(),
        player: Mutex::new(None),
        burst: Mutex::new(OpenBurst::default()),
        live: AtomicBool::new(false),
    });
    let (tx, rx) = channel();
    let engine = Engine {
        shared: Arc::clone(&shared),
        events: Arc::clone(&events),
    };
    let worker = Arc::clone(&shared);
    let spawned = std::thread::Builder::new()
        .name("lanterna-engine".into())
        .spawn(move || worker_main(&worker, &events, &libmpv, &rx));
    if let Err(e) = spawned {
        log::error!("cannot start the engine thread: {e}");
    }
    (engine, tx)
}

fn worker_main(
    shared: &Shared,
    events: &Arc<Events>,
    libmpv: &PathBuf,
    boot: &Receiver<BootParams>,
) {
    // Loading the DLL (about 30 ms) overlaps with window creation on the UI thread; the OS keeps
    // it mapped, so `Player::new` finds it already loaded.
    // SAFETY: libmpv's initialisation routines are safe to run at load time.
    match unsafe { libloading::Library::new(libmpv) } {
        Ok(lib) => {
            let _ = LIBMPV.set(lib);
        }
        Err(e) => log::error!("cannot load {}: {e}", libmpv.display()),
    }
    log::debug!("libmpv loaded");
    let Ok(params) = boot.recv() else { return };
    log::debug!("window handle received");
    // From here on a `Player` (a child of the main window's video container) may exist even before
    // `Ready`, so the UI has to wait for `ShutdownDone` before it destroys the window.
    shared.live.store(true, Ordering::SeqCst);

    let mut config = PlayerConfig::new(libmpv.clone(), params.data_dir);
    config.cache_dir = params.cache_dir;
    config.wid = Some(params.wid);
    config.settings = params.settings;
    // Keep an audio chain available for reloading if the selected device is unplugged.
    config.mpv_options = vec![
        ("gpu-api".into(), "d3d11".into()),
        ("audio-fallback-to-null".into(), "yes".into()),
    ];
    config.mpv_options.extend(params.mpv_options);
    let listener = UiListener {
        events: Arc::clone(events),
        config_dir: params.config_dir,
        audio_width: OnceLock::new(),
    };
    let player = match Player::new(config, Arc::new(listener)) {
        Ok(p) => p,
        Err(e) => {
            log::error!("cannot create the player: {e}");
            shared.live.store(false, Ordering::SeqCst);
            events.push(CoreEvent::Failed(e.to_string()));
            return;
        }
    };
    log::debug!("player created");
    if !params.files.is_empty()
        && let Err(e) = open_selection(&player, shared, events, Some(Instant::now()), params.files)
        && !matches!(e, CoreError::Shutdown)
    {
        events.push(open_failure(&e));
    }
    log::debug!("first file requested");
    *lock(&shared.player) = Some(Arc::clone(&player));
    events.push(CoreEvent::Ready);

    loop {
        let job = {
            let mut q = lock(&shared.queue);
            loop {
                if let Some(j) = q.jobs.pop_front() {
                    break Some(j);
                }
                if q.closed {
                    break None;
                }
                q = shared.cv.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        };
        match job {
            // A job that panics must not end the thread: the queue would never be drained and the
            // shutdown (which saves the resume position) would never run.
            Some(j) => {
                let run = j.run;
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&player))).is_err()
                {
                    log::error!("an engine job panicked");
                }
            }
            None => break,
        }
    }
    // Take the player out of the shared slot so the UI cannot reach it any more, then stop it.
    drop(lock(&shared.player).take());
    player.shutdown();
    drop(player);
    events.push(CoreEvent::ShutdownDone);
}

impl Engine {
    fn enqueue(&self, key: Option<&'static str>, run: Job) {
        let mut q = lock(&self.shared.queue);
        if q.closed {
            return;
        }
        if let Some(k) = key
            && let Some(existing) = q.jobs.iter_mut().find(|j| j.key == Some(k))
        {
            existing.run = run;
        } else {
            q.jobs.push_back(QueuedJob { key, run });
        }
        drop(q);
        self.shared.cv.notify_one();
    }

    /// Runs `f` on the worker thread once the player exists. Failures are logged.
    pub fn run(
        &self,
        what: &'static str,
        f: impl FnOnce(&Player) -> CoreResult<()> + Send + 'static,
    ) {
        self.enqueue_logged(None, what, f);
    }

    /// Like [`Engine::run`], but replaces a not-yet-started command with the same key.
    pub fn run_keyed(
        &self,
        key: &'static str,
        f: impl FnOnce(&Player) -> CoreResult<()> + Send + 'static,
    ) {
        self.enqueue_logged(Some(key), key, f);
    }

    /// Queues `job` under `key` (if any) and logs its failure as `label`.
    fn enqueue_logged(
        &self,
        key: Option<&'static str>,
        label: &'static str,
        job: impl FnOnce(&Player) -> CoreResult<()> + Send + 'static,
    ) {
        self.enqueue(
            key,
            Box::new(move |p| {
                if let Err(e) = job(p) {
                    log::warn!("{label}: {e}");
                }
            }),
        );
    }

    /// Runs `f` on the worker thread and reports its outcome to the UI as an OSD notice.
    pub fn run_notify(
        &self,
        what: &'static str,
        ok: Key,
        failed: Key,
        f: impl FnOnce(&Player) -> CoreResult<()> + Send + 'static,
    ) {
        let events = Arc::clone(&self.events);
        self.enqueue(
            None,
            Box::new(move |p| match f(p) {
                Ok(()) => events.push(CoreEvent::Notice(ok, Severity::Info)),
                Err(e) => {
                    log::warn!("{what}: {e}");
                    events.push(CoreEvent::Notice(failed, Severity::Error));
                }
            }),
        );
    }

    /// Opens a file or selection, replacing the playlist; a failure to load is reported as a core
    /// error event.
    pub fn open(&self, paths: Vec<PathBuf>) {
        self.open_at(paths, None);
    }

    /// Opens what another process asked for. A request within [`OPEN_BURST_WINDOW`] of the previous
    /// one is added to its selection (see there).
    pub fn open_external(&self, paths: Vec<PathBuf>) {
        self.open_at(paths, Some(Instant::now()));
    }

    fn open_at(&self, paths: Vec<PathBuf>, at: Option<Instant>) {
        let events = Arc::clone(&self.events);
        let shared = Arc::clone(&self.shared);
        self.enqueue(
            None,
            Box::new(
                move |p| match open_selection(p, &shared, &events, at, paths) {
                    Ok(true) => events.push(CoreEvent::PlaylistChanged { merged: true }),
                    Ok(false) => {}
                    Err(e) => events.push(open_failure(&e)),
                },
            ),
        );
    }

    /// The player once it exists, for the calls that are cheap and never block (the 360 view
    /// setters): the UI thread makes them directly so a drag is not queued behind slow commands.
    pub fn player(&self) -> Option<Arc<Player>> {
        lock(&self.shared.player).clone()
    }

    /// `(index, count)` of the current file in its folder, read without going through the queue.
    pub fn folder_position(&self) -> Option<(usize, usize)> {
        lock(&self.shared.player)
            .as_ref()
            .and_then(|p| p.folder_position())
    }

    /// Whether the current playlist plays in shuffled order, read like [`Engine::folder_position`].
    pub fn is_shuffled(&self) -> bool {
        lock(&self.shared.player)
            .as_ref()
            .is_some_and(|p| p.is_shuffled())
    }

    /// Whether a player exists or is being created, so the worker will post `ShutdownDone` after
    /// [`Engine::shutdown`]. It can be true before `Ready`, while the first open waits for a dialog.
    pub fn has_player(&self) -> bool {
        self.shared.live.load(Ordering::SeqCst)
    }

    /// Asks the worker to stop the player after the queued commands; it posts `ShutdownDone`.
    pub fn shutdown(&self) {
        lock(&self.shared.queue).closed = true;
        self.shared.cv.notify_all();
    }
}

/// The event for a failed open: a refusal keeps the playing file, any other failure means nothing plays.
fn open_failure(e: &lanterna_core::CoreError) -> CoreEvent {
    if let Some(maker) = e.unsupported_raw_maker() {
        CoreEvent::UnsupportedRaw(maker.to_string())
    } else if let Some(feature) = e.unsupported_model_feature() {
        CoreEvent::ModelRefused(Some(feature.to_string()))
    } else if matches!(e, lanterna_core::CoreError::InvalidModel(_)) {
        CoreEvent::ModelRefused(None)
    } else if e.is_open_refused() {
        CoreEvent::OpenRefused(e.to_string())
    } else {
        CoreEvent::Error(e.to_string())
    }
}

/// The event for a left-out part of an open request: it only informs, unlike a failed open.
fn open_notice_event(notice: OpenNotice) -> CoreEvent {
    CoreEvent::OpenNotice(notice.to_string())
}

/// A selection plays its first playable file: missing files and unsupported ones are skipped.
/// A request that joins a burst (see [`plan_open`]) only extends the playlist.
fn open_selection(
    player: &Player,
    shared: &Shared,
    events: &Events,
    at: Option<Instant>,
    paths: Vec<PathBuf>,
) -> CoreResult<bool> {
    if lock(&shared.queue).closed {
        return Err(CoreError::Shutdown);
    }
    let (target, notice) = split_addresses(paths);
    if let Some(notice) = notice {
        events.push(open_notice_event(notice));
    }
    let paths = match target {
        OpenTarget::Nothing => return Ok(false),
        OpenTarget::Address(address) => {
            *lock(&shared.burst) = OpenBurst::default();
            return player.open(&address).map(|()| false);
        }
        OpenTarget::Files(paths) => paths,
    };
    let usable = prepare_open(
        paths,
        OpenSelectionPolicy {
            prune_missing: true,
            ..OpenSelectionPolicy::default()
        },
    )
    .into_paths();
    // A selection of unsupported RAW files only is refused before it can join or start a burst.
    if let Some(maker) = usable
        .first()
        .and_then(|p| lanterna_core::media::formats::unsupported_raw_maker(p))
        && usable
            .iter()
            .all(|p| lanterna_core::media::formats::unsupported_raw_maker(p).is_some())
    {
        return Err(CoreError::UnsupportedRaw {
            maker: maker.to_string(),
        });
    }
    let plan = plan_open(&mut lock(&shared.burst), at, OPEN_BURST_WINDOW, usable);
    match plan {
        OpenPlan::Merge(selection) => player.set_selection(&selection).map(|()| true),
        OpenPlan::Replace(mut paths) => {
            // Only the entry that this request starts playing is eligible for the question.
            if let Some((index, original)) = full_resolution_offer(&paths)
                && confirm_full_resolution(shared, events)?
            {
                paths[index] = original;
                lock(&shared.burst).selection.clone_from(&paths);
            }
            match OpenSelection::from_paths(paths) {
                OpenSelection::Single(path) => player.open(&path),
                OpenSelection::Playlist(paths) => player.open_files(&paths),
            }
            .map(|()| false)
        }
    }
}

fn confirm_full_resolution(shared: &Shared, events: &Events) -> CoreResult<bool> {
    let (answer, reply) = channel();
    let stop = Arc::new(AtomicBool::new(false));
    // The UI starts the dialog after its window is visible. The dialog owns its own thread so
    // ending the Windows session can stop the engine even while the dialog is being withdrawn.
    events.push(CoreEvent::Insta360FullResolution {
        answer,
        stop: Arc::clone(&stop),
    });
    loop {
        let response = reply.recv_timeout(Duration::from_millis(50));
        if lock(&shared.queue).closed {
            stop.store(true, Ordering::SeqCst);
            return Err(CoreError::Shutdown);
        }
        match response {
            Ok(agreed) => return Ok(agreed),
            Err(RecvTimeoutError::Disconnected) => return Ok(false),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

#[cfg(test)]
mod tests;
