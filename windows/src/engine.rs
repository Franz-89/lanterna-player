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
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};

use lanterna_core::{
    EndReason, MediaInfo, PlaybackState, Player, PlayerConfig, PlayerListener, Projection, Result as CoreResult, Settings, Track,
};
use lanterna_core::formats::MediaKind;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::strings::Key;
use crate::timing;

/// Posted to the main window when `Events` has something to drain.
pub const WM_CORE: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 1;

#[derive(Debug, Clone)]
pub enum CoreEvent {
    State(PlaybackState),
    Loaded(MediaInfo, Option<u32>),
    /// The loaded file's track list changed (an external subtitle was added, ...).
    TracksChanged(Vec<Track>),
    Ended(EndReason),
    Error(String),
    /// The first frame after loading was displayed.
    FirstFrame,
    /// The 360 mode of the current file changed (a manual choice).
    Projection(Projection),
    /// The player exists and has been given the first file.
    Ready,
    /// The player could not be created.
    Failed(String),
    /// String key for the on-screen display, from a worker thread.
    Notice(Key),
    /// Version to announce on the on-screen display after an update.
    UpdateNotice(String),
    /// The worker finished shutting the player down.
    ShutdownDone,
    /// Something happened with TV casting (a search finished, the TV reported, ...).
    Cast(crate::cast::CastEvent),
}

/// Queue of events for the UI thread.
pub struct Events {
    hwnd: AtomicIsize,
    queue: Mutex<Vec<CoreEvent>>,
    pending: AtomicBool,
}

impl Events {
    pub fn new() -> Arc<Events> {
        Arc::new(Events { hwnd: AtomicIsize::new(0), queue: Mutex::new(Vec::new()), pending: AtomicBool::new(false) })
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

    pub fn push(&self, ev: CoreEvent) {
        {
            let mut q = lock(&self.queue);
            // Only the newest playback state matters; so does the newest position of the TV.
            if let (CoreEvent::State(_), Some(last @ CoreEvent::State(_))) = (&ev, q.last_mut()) {
                *last = ev;
            } else if matches!((&ev, q.last()), (CoreEvent::Cast(new), Some(CoreEvent::Cast(old))) if crate::cast::replaces_position(new, old))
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
        let audio_width = if info.kind == MediaKind::Audio {
            *self.audio_width.get_or_init(|| crate::window::load_audio_width(&self.config_dir))
        } else {
            None
        };
        self.events.push(CoreEvent::Loaded(info, audio_width));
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
    fn on_projection_changed(&self, projection: Projection) {
        self.events.push(CoreEvent::Projection(projection));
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
    pub file: Option<PathBuf>,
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
        queue: Mutex::new(Queue { jobs: VecDeque::new(), closed: false }),
        cv: Condvar::new(),
        player: Mutex::new(None),
    });
    let (tx, rx) = channel();
    let engine = Engine { shared: Arc::clone(&shared), events: Arc::clone(&events) };
    let worker = Arc::clone(&shared);
    let spawned = std::thread::Builder::new().name("lanterna-engine".into()).spawn(move || worker_main(&worker, &events, &libmpv, &rx));
    if let Err(e) = spawned {
        log::error!("cannot start the engine thread: {e}");
    }
    (engine, tx)
}

fn worker_main(shared: &Shared, events: &Arc<Events>, libmpv: &PathBuf, boot: &Receiver<BootParams>) {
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

    let mut config = PlayerConfig::new(libmpv.clone(), params.data_dir);
    config.wid = Some(params.wid);
    config.settings = params.settings;
    config.mpv_options = vec![("gpu-api".to_string(), "d3d11".to_string())];
    config.mpv_options.extend(params.mpv_options);
    let listener = UiListener { events: Arc::clone(events), config_dir: params.config_dir, audio_width: OnceLock::new() };
    let player = match Player::new(config, Arc::new(listener)) {
        Ok(p) => p,
        Err(e) => {
            log::error!("cannot create the player: {e}");
            events.push(CoreEvent::Failed(e.to_string()));
            return;
        }
    };
    log::debug!("player created");
    if let Some(file) = params.file
        && let Err(e) = player.open(&file)
    {
        events.push(CoreEvent::Error(e.to_string()));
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
            Some(j) => (j.run)(&player),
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
    pub fn run(&self, what: &'static str, f: impl FnOnce(&Player) -> CoreResult<()> + Send + 'static) {
        self.enqueue(
            None,
            Box::new(move |p| {
                if let Err(e) = f(p) {
                    log::warn!("{what}: {e}");
                }
            }),
        );
    }

    /// Like [`Engine::run`], but replaces a not-yet-started command with the same key.
    pub fn run_keyed(&self, key: &'static str, f: impl FnOnce(&Player) -> CoreResult<()> + Send + 'static) {
        self.enqueue(
            Some(key),
            Box::new(move |p| {
                if let Err(e) = f(p) {
                    log::warn!("{key}: {e}");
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
                Ok(()) => events.push(CoreEvent::Notice(ok)),
                Err(e) => {
                    log::warn!("{what}: {e}");
                    events.push(CoreEvent::Notice(failed));
                }
            }),
        );
    }

    /// Opens a file; a failure to even start loading is reported as a core error event.
    pub fn open(&self, path: PathBuf) {
        let events = Arc::clone(&self.events);
        self.enqueue(
            None,
            Box::new(move |p| {
                if let Err(e) = p.open(&path) {
                    events.push(CoreEvent::Error(e.to_string()));
                }
            }),
        );
    }

    /// The player once it exists, for the calls that are cheap and never block (the 360 view
    /// setters): the UI thread makes them directly so a drag is not queued behind slow commands.
    pub fn player(&self) -> Option<Arc<Player>> {
        lock(&self.shared.player).clone()
    }

    /// `(index, count)` of the current file in its folder, read without going through the queue.
    pub fn folder_position(&self) -> Option<(usize, usize)> {
        lock(&self.shared.player).as_ref().and_then(|p| p.folder_position())
    }

    /// Asks the worker to stop the player after the queued commands; it posts `ShutdownDone`.
    pub fn shutdown(&self) {
        lock(&self.shared.queue).closed = true;
        self.shared.cv.notify_all();
    }
}
