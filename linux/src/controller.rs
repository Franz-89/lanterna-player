//! The player controller: the one place that knows what is playing.
//!
//! The core calls its listener from its own threads. [`Bridge`] is that listener: it queues what it
//! hears (keeping only the newest playback state, as the Windows engine does) and wakes the GLib
//! main loop once. On the main thread the [`Controller`] applies the queue to its own copy of the
//! state, then tells its subscribers. Commands go the other way: they are queued to a worker thread
//! so the main loop never waits for mpv (a seek or a volume change can block for a moment).
//!
//! It also owns the settings the window needs (volume and window size): loaded at start, saved on
//! change (volume, a second after the last change) and on close.
//!
//! Commands and accessors beyond what the window uses today are for the overlay widgets of the
//! following steps.
#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use gtk::glib;
use lanterna_core::{
    EndReason, FilePrefs, MediaInfo, PlaybackState, Player, PlayerListener, Projection,
    ProjectionOverride, RecentEntry, Repeat, Result as CoreResult, SeekPrecision, Settings, Track,
    WindowGeometry, default_dirs,
};

use crate::recent::{self, Request};
use crate::timing;

/// Quiet time after the last volume change before the settings file is written.
const SAVE_DELAY: Duration = Duration::from_secs(1);

/// How long a command's value wins over a state from the core that has not caught up.
const OVERRIDE_FOR: Duration = Duration::from_secs(2);

/// mpv's volume range (percent); above 100 amplifies.
const VOLUME_MAX: f64 = 130.0;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------------------------------------
// Core -> main loop

/// What the core reported, waiting for the main loop.
enum Raw {
    /// A request to play another file of the folder or list came to nothing (no file loads).
    NotOpened,
    State(PlaybackState),
    Loaded(MediaInfo),
    Tracks(Vec<Track>),
    Ended(EndReason),
    Error(String),
    Screenshot(bool),
    SubtitlesLoaded(bool),
    Projection(Projection),
    /// A delay of the file `path` was changed: the new value in milliseconds.
    Delay {
        path: String,
        audio: bool,
        ms: i64,
    },
    /// The delays and tracks the core remembers for `path`, read after it loaded.
    FilePrefs {
        path: String,
        prefs: FilePrefs,
    },
    /// The remembered audio device was looked up in a non-empty device list.
    AudioDevice {
        name: String,
        present: bool,
    },
    /// The recent-files list changed.
    Recent {
        generation: u64,
        entries: Vec<RecentEntry>,
    },
    /// The rotation of the file `path` was set: the user's part and the effective orientation
    /// (the file's own rotation added), in degrees clockwise.
    Rotated {
        path: String,
        degrees: u32,
        effective: u32,
    },
    /// An A-B loop was refused: the file it was set for is no longer the loaded one.
    AbLoopRefused {
        path: String,
    },
    /// The playlist or its order changed.
    Playlist,
    /// An Insta360 file plays slowly and has no LRV preview to fall back to.
    SlowPlayback,
    /// The player has the new horizon levelling setting.
    LevelApplied,
}

/// Queue shared between the core's threads and the main loop.
pub struct Bridge {
    queue: Mutex<VecDeque<Raw>>,
    /// A wake-up is already on its way to the main loop.
    pending: AtomicBool,
}

thread_local! {
    /// The controller of the main thread, the one that drains the bridge.
    static CONTROLLER: RefCell<Weak<Controller>> = const { RefCell::new(Weak::new()) };
}

impl Bridge {
    pub fn new() -> Arc<Bridge> {
        Arc::new(Bridge {
            queue: Mutex::new(VecDeque::new()),
            pending: AtomicBool::new(false),
        })
    }

    /// The listener to give to the core.
    pub fn listener(self: &Arc<Self>) -> Arc<dyn PlayerListener> {
        Arc::new(BridgeListener(self.clone()))
    }

    fn push(self: &Arc<Self>, raw: Raw) {
        {
            let mut queue = lock(&self.queue);
            // Only the newest playback state matters: replace the one still waiting.
            match (&raw, queue.back_mut()) {
                (Raw::State(_), Some(last @ Raw::State(_))) => *last = raw,
                _ => queue.push_back(raw),
            }
        }
        if !self.pending.swap(true, Ordering::SeqCst) {
            let bridge = self.clone();
            glib::MainContext::default().invoke(move || {
                CONTROLLER.with(|c| {
                    if let Some(controller) = c.borrow().upgrade() {
                        controller.drain();
                    }
                    // No controller yet: the queue waits, and `Controller::new` drains it.
                });
                drop(bridge);
            });
        }
    }

    fn take(&self) -> Vec<Raw> {
        self.pending.store(false, Ordering::SeqCst);
        lock(&self.queue).drain(..).collect()
    }
}

struct BridgeListener(Arc<Bridge>);

impl PlayerListener for BridgeListener {
    fn on_state_changed(&self, state: PlaybackState) {
        self.0.push(Raw::State(state));
    }

    fn on_file_loaded(&self, info: MediaInfo) {
        // Marked here, not after the hop to the main loop, so the measure does not include the wait.
        timing::mark_loaded();
        self.0.push(Raw::Loaded(info));
    }

    fn on_tracks_changed(&self, tracks: Vec<Track>) {
        self.0.push(Raw::Tracks(tracks));
    }

    fn on_projection_changed(&self, projection: Projection) {
        self.0.push(Raw::Projection(projection));
    }

    fn on_end_of_file(&self, reason: EndReason) {
        if let EndReason::Error = reason {
            self.0
                .push(Raw::Error("the file could not be played".into()));
        }
        self.0.push(Raw::Ended(reason));
    }

    fn on_error(&self, message: String) {
        self.0.push(Raw::Error(message));
    }

    fn on_slow_playback(&self) {
        self.0.push(Raw::SlowPlayback);
    }
}

// ---------------------------------------------------------------------------------------------
// Commands worker

type Job = Box<dyn FnOnce(&Player) + Send>;

struct QueuedJob {
    key: Option<&'static str>,
    run: Job,
}

#[derive(Default)]
struct JobQueue {
    jobs: VecDeque<QueuedJob>,
    closed: bool,
}

/// Runs commands on one thread, in order. A keyed command (seeks while dragging, volume) replaces
/// the one with the same key that has not started yet.
struct Worker {
    shared: Arc<(Mutex<JobQueue>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    fn start(player: Arc<Player>) -> Option<Worker> {
        let shared: Arc<(Mutex<JobQueue>, Condvar)> = Arc::default();
        let worker_shared = shared.clone();
        let thread = std::thread::Builder::new()
            .name("lanterna-commands".into())
            .spawn(move || {
                let (queue, wake) = &*worker_shared;
                loop {
                    let job = {
                        let mut q = lock(queue);
                        loop {
                            if let Some(job) = q.jobs.pop_front() {
                                break Some(job);
                            }
                            if q.closed {
                                break None;
                            }
                            q = wake.wait(q).unwrap_or_else(|e| e.into_inner());
                        }
                    };
                    match job {
                        Some(job) => (job.run)(&player),
                        None => return,
                    }
                }
            })
            .map_err(|e| eprintln!("lanterna: cannot start the command thread: {e}"))
            .ok()?;
        Some(Worker {
            shared,
            thread: Some(thread),
        })
    }

    fn enqueue(&self, key: Option<&'static str>, run: Job) {
        let (queue, wake) = &*self.shared;
        let mut q = lock(queue);
        if q.closed {
            return;
        }
        // The newer command replaces the older one with the same key and goes to the back, so it
        // keeps its order against unkeyed commands (seek A, seek +10, seek B must end at B + 10).
        if let Some(key) = key {
            q.jobs.retain(|j| j.key != Some(key));
        }
        q.jobs.push_back(QueuedJob { key, run });
        drop(q);
        wake.notify_one();
    }

    /// Drops the queued commands and tells the thread to stop after the one in progress.
    fn close(&self) {
        let (queue, wake) = &*self.shared;
        {
            let mut q = lock(queue);
            q.closed = true;
            q.jobs.clear();
        }
        wake.notify_one();
    }

    /// Waits for the thread to end.
    fn join(&mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Controller

/// What changed; the new values are read from the controller.
pub enum Update {
    /// The player exists.
    Ready,
    /// The player could not be created.
    Failed(String),
    /// The playback state changed: [`Controller::state`].
    State,
    /// A file is being opened: the empty state gives way to the video.
    Opening,
    /// A request to switch to another file of the folder or list came to nothing: no file loads.
    NotOpened,
    /// A file was loaded: [`Controller::media`] and [`Controller::tracks`].
    Loaded(MediaInfo),
    /// The track list changed: [`Controller::tracks`].
    Tracks,
    Ended(EndReason),
    /// Something went wrong; the text is for the log (the OSD shows its own wording).
    Error(String),
    /// A screenshot was asked for: it was saved (true) or not.
    Screenshot(bool),
    /// A subtitle file was added: it was (true) or not.
    SubtitlesLoaded(bool),
    /// The 360 projection of the open file changed (detected, or chosen from the menu).
    Projection(Projection),
    /// The settings changed: [`Controller::settings`].
    Settings,
    /// A delay was changed with the keys or the menu (milliseconds, signed).
    Delay {
        audio: bool,
        ms: i64,
    },
    /// The remembered output device is not there: playback uses the system default.
    AudioDeviceMissing,
    /// The recent files changed: [`Controller::recent_entries`].
    Recent,
    /// The repeat mode changed.
    Repeat(Repeat),
    /// A file of "Continue watching" was resumed from this position (seconds).
    Resumed(f64),
    /// The picture was turned: the user's rotation and the effective orientation of the file.
    Rotated {
        degrees: u32,
        effective: u32,
    },
    /// The A-B loop could not be set: the file changed meanwhile.
    AbLoopRefused,
    /// The playlist order (shuffle) changed: read the player.
    Playlist,
    /// The open Insta360 file now plays as its low-resolution LRV preview, from the same position:
    /// [`Controller::media`] and [`Controller::tracks`] changed, the rest of the session (path,
    /// remembered delays and tracks, A-B loop, recent-files progress) is the same file's.
    PreviewLoaded(MediaInfo),
    /// The open Insta360 file plays slowly on this computer and has no LRV preview to switch to.
    SlowPlayback,
    /// The player levels the horizon (or stops) as the settings now say: the 360 picture is drawn
    /// differently.
    LevelApplied,
}

type Subscriber = Rc<dyn Fn(&Controller, &Update)>;

pub struct Controller {
    me: Weak<Controller>,
    bridge: Arc<Bridge>,
    /// Records a request to open a file; gives the path back once the renderer is attached.
    request_open: Box<dyn Fn(Vec<PathBuf>) -> Option<Vec<PathBuf>>>,
    player: RefCell<Option<Arc<Player>>>,
    worker: RefCell<Option<Worker>>,
    state: RefCell<PlaybackState>,
    /// Volume and mute the user just asked for: a state from the core that predates the command
    /// must not flip the interface back. Dropped when the core catches up, or after `OVERRIDE_FOR`.
    volume_override: Cell<Option<(f64, Instant)>>,
    mute_override: Cell<Option<(bool, Instant)>>,
    /// The subtitle track the user just picked, kept like the volume until the core reports it.
    subtitle_override: Cell<Option<(Option<i64>, Instant)>>,
    /// Speed and audio track the user just picked, kept the same way.
    speed_override: Cell<Option<(f64, Instant)>>,
    audio_override: Cell<Option<(i64, Instant)>>,
    media: RefCell<Option<MediaInfo>>,
    tracks: RefCell<Vec<Track>>,
    settings: RefCell<Settings>,
    config_dir: PathBuf,
    /// The settings file on disk could not be parsed; it is moved to `settings.toml.bad` before the
    /// first save, as the core does.
    invalid_file: Cell<bool>,
    /// Settings are written (not in `--measure` runs).
    persist: bool,
    /// The window is closing: the renderer goes away under a playing file, and mpv then reports a
    /// failure that is not worth showing.
    closing: Cell<bool>,
    subscribers: RefCell<Vec<Subscriber>>,
    save_timer: RefCell<Option<glib::SourceId>>,
    repeat: Cell<Repeat>,
    /// The open file's remembered preferences, kept here so the menu never has to ask the core
    /// (whose lock a command on the worker thread can hold) from the main thread.
    file_prefs: RefCell<(String, FilePrefs)>,
    /// The remembered output device is missing and playback runs on the default one.
    device_fallback: Cell<bool>,
    recent: RefCell<RecentState>,
}

/// The recent files: the list as the worker last reported it, the open file's progress, the worker.
#[derive(Default)]
struct RecentState {
    entries: Vec<RecentEntry>,
    generation: u64,
    tracker: recent::Tracker,
    worker: Option<recent::Worker>,
}

/// Two-letter-ish language of the session for first-run defaults, from the usual locale variables.
fn session_language() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|v| !v.is_empty())
}

/// Reads the settings without touching the disk: a missing file gives the defaults for the session
/// language, an unreadable one too (reported by the flag, so the first save can set it aside as
/// the core does). The file is only written by [`Controller::save_on_close`] and the volume save,
/// so `--measure` runs and a second launch that only forwards its file never create or rewrite it.
pub fn load_settings() -> (Settings, PathBuf, bool) {
    let config_dir = default_dirs().config_dir;
    let language = session_language();
    let path = config_dir.join("settings.toml");
    match std::fs::read_to_string(&path) {
        Ok(text) => match toml::from_str::<Settings>(&text) {
            Ok(settings) => (settings, config_dir, false),
            Err(e) => {
                eprintln!("lanterna: invalid settings file {}: {e}", path.display());
                (
                    Settings::for_language(language.as_deref()),
                    config_dir,
                    true,
                )
            }
        },
        Err(e) => {
            if e.kind() != std::io::ErrorKind::NotFound {
                eprintln!("lanterna: cannot read {}: {e}", path.display());
            }
            (
                Settings::for_language(language.as_deref()),
                config_dir,
                false,
            )
        }
    }
}

impl Controller {
    /// `request_open` is [`crate::startup::Startup::request_open`]; `persist` is false in
    /// `--measure` runs, which must not touch the user's settings.
    pub fn new(
        bridge: Arc<Bridge>,
        request_open: impl Fn(Vec<PathBuf>) -> Option<Vec<PathBuf>> + 'static,
        settings: Settings,
        config_dir: PathBuf,
        invalid_file: bool,
        persist: bool,
    ) -> Rc<Controller> {
        let mut settings = settings;
        settings.volume = settings.volume.min(VOLUME_MAX as u32);
        let controller = Rc::new_cyclic(|me| Controller {
            me: me.clone(),
            bridge,
            request_open: Box::new(request_open),
            player: RefCell::new(None),
            worker: RefCell::new(None),
            state: RefCell::new(PlaybackState {
                volume: f64::from(settings.volume),
                speed: 1.0,
                ..PlaybackState::default()
            }),
            volume_override: Cell::new(None),
            mute_override: Cell::new(None),
            subtitle_override: Cell::new(None),
            speed_override: Cell::new(None),
            audio_override: Cell::new(None),
            media: RefCell::new(None),
            tracks: RefCell::new(Vec::new()),
            settings: RefCell::new(settings),
            config_dir,
            invalid_file: Cell::new(invalid_file),
            persist,
            closing: Cell::new(false),
            subscribers: RefCell::new(Vec::new()),
            save_timer: RefCell::new(None),
            repeat: Cell::new(Repeat::Off),
            file_prefs: RefCell::new((String::new(), FilePrefs::default())),
            device_fallback: Cell::new(false),
            recent: RefCell::new(RecentState::default()),
        });
        CONTROLLER.with(|c| *c.borrow_mut() = Rc::downgrade(&controller));
        // The core may have spoken before this existed.
        controller.drain();
        controller
    }

    // ---- reading

    /// Settings are written (false in `--measure` runs, which also do no network work).
    pub fn persists(&self) -> bool {
        self.persist
    }

    pub fn state(&self) -> PlaybackState {
        self.state.borrow().clone()
    }

    fn is_preview_switch(&self, info: &MediaInfo) -> bool {
        is_preview_switch(self.media.borrow().as_ref(), info)
    }

    pub fn media(&self) -> Option<MediaInfo> {
        self.media.borrow().clone()
    }

    /// The folder of the settings, where small state files of the app (the audio window's width)
    /// live too.
    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    pub fn tracks(&self) -> Vec<Track> {
        self.tracks.borrow().clone()
    }

    pub fn settings(&self) -> Settings {
        self.settings.borrow().clone()
    }

    pub fn player(&self) -> Option<Arc<Player>> {
        self.player.borrow().clone()
    }

    /// Calls `handler` on the main thread after every change.
    pub fn subscribe(&self, handler: impl Fn(&Controller, &Update) + 'static) {
        self.subscribers.borrow_mut().push(Rc::new(handler));
    }

    fn notify(&self, update: &Update) {
        let subscribers = self.subscribers.borrow().clone();
        for subscriber in subscribers {
            subscriber(self, update);
        }
    }

    // ---- life cycle

    /// The start-up thread made the player.
    pub fn set_player(&self, player: Arc<Player>) {
        *self.worker.borrow_mut() = Worker::start(player.clone());
        *self.player.borrow_mut() = Some(player);
        self.notify(&Update::Ready);
        self.check_audio_device();
        self.refresh_recent();
    }

    /// The player could not be created.
    pub fn set_failed(&self, message: String) {
        self.notify(&Update::Failed(message));
    }

    /// Something went wrong outside the listener (for example a file that cannot be opened).
    pub fn report_error(&self, message: String) {
        self.notify(&Update::Error(message));
    }

    /// Stops the command thread and the player. Settings are saved earlier, on window close.
    pub fn shutdown(&self) {
        if let Some(source) = self.save_timer.borrow_mut().take() {
            source.remove();
        }
        let recent_thread = self.stop_recent();
        // Locals first: no RefCell borrow is held while mpv shuts down. The worker is told to stop,
        // then the player shuts down (which makes a command still waiting on mpv return), and only
        // then is the worker joined, so a blocked command cannot freeze the exit.
        let worker = self.worker.borrow_mut().take();
        let player = self.player.borrow_mut().take();
        if let Some(worker) = &worker {
            worker.close();
        }
        if let Some(player) = player {
            player.shutdown();
        }
        if let Some(mut worker) = worker {
            worker.join();
        }
        if let Some(thread) = recent_thread {
            let _ = thread.join();
        }
    }

    fn drain(&self) {
        for raw in self.bridge.take() {
            match raw {
                Raw::State(mut state) => {
                    self.keep_user_values(&mut state);
                    self.track_recent(&state);
                    *self.state.borrow_mut() = state;
                    self.notify(&Update::State);
                }
                Raw::Loaded(info) if self.is_preview_switch(&info) => {
                    log::info!("the LRV preview now stands in for {}", info.path);
                    *self.tracks.borrow_mut() = info.tracks.clone();
                    *self.media.borrow_mut() = Some(info.clone());
                    self.notify(&Update::PreviewLoaded(info));
                }
                Raw::Loaded(info) => {
                    self.recent_loaded(&info);
                    *self.tracks.borrow_mut() = info.tracks.clone();
                    *self.media.borrow_mut() = Some(info.clone());
                    *self.file_prefs.borrow_mut() = (info.path.clone(), FilePrefs::default());
                    self.read_file_preferences(info.path.clone());
                    self.check_audio_device();
                    self.notify(&Update::Loaded(info));
                }
                Raw::Tracks(tracks) => {
                    *self.tracks.borrow_mut() = tracks;
                    self.notify(&Update::Tracks);
                }
                Raw::Ended(_) if self.closing.get() => {}
                Raw::Ended(reason) => {
                    if reason == EndReason::Eof {
                        self.finish_recent();
                    }
                    self.notify(&Update::Ended(reason))
                }
                Raw::Error(_) if self.closing.get() => {}
                Raw::Error(message) => {
                    self.finish_recent();
                    self.check_audio_device();
                    self.notify(&Update::Error(message))
                }
                Raw::Screenshot(saved) => self.notify(&Update::Screenshot(saved)),
                Raw::SubtitlesLoaded(ok) => self.notify(&Update::SubtitlesLoaded(ok)),
                Raw::Projection(p) => self.notify(&Update::Projection(p)),
                Raw::Delay { path, audio, ms } => {
                    {
                        let mut cached = self.file_prefs.borrow_mut();
                        if cached.0 == path {
                            let delay = if audio {
                                &mut cached.1.audio_delay
                            } else {
                                &mut cached.1.sub_delay
                            };
                            *delay = (ms != 0).then_some(ms as f64 / 1000.0);
                        }
                    }
                    if self.media.borrow().as_ref().is_some_and(|m| m.path == path) {
                        self.notify(&Update::Delay { audio, ms })
                    }
                }
                Raw::FilePrefs { path, prefs } => {
                    let mut cached = self.file_prefs.borrow_mut();
                    if cached.0 == path {
                        cached.1 = prefs;
                    }
                }
                Raw::AudioDevice { name, present } => self.on_audio_device(&name, present),
                Raw::NotOpened => self.notify(&Update::NotOpened),
                Raw::Rotated {
                    path,
                    degrees,
                    effective,
                } => {
                    {
                        let mut cached = self.file_prefs.borrow_mut();
                        if cached.0 == path {
                            cached.1.rotation = (degrees != 0).then_some(degrees);
                        }
                    }
                    let current = {
                        let mut media = self.media.borrow_mut();
                        media.as_mut().filter(|m| m.path == path).map(|m| {
                            m.video_rotation = effective;
                        })
                    };
                    if current.is_some() {
                        self.notify(&Update::Rotated { degrees, effective });
                    }
                }
                Raw::AbLoopRefused { path } => {
                    if self.media.borrow().as_ref().is_some_and(|m| m.path == path) {
                        self.notify(&Update::AbLoopRefused);
                    }
                }
                Raw::Playlist => self.notify(&Update::Playlist),
                Raw::SlowPlayback => self.notify(&Update::SlowPlayback),
                Raw::LevelApplied => self.notify(&Update::LevelApplied),
                Raw::Recent {
                    generation,
                    entries,
                } => self.on_recent(generation, entries),
            }
        }
    }

    /// Replaces volume and mute in a state from the core by the user's latest choice while the core
    /// has not reported it yet.
    fn keep_user_values(&self, state: &mut PlaybackState) {
        if let Some((volume, since)) = self.volume_override.get() {
            if (state.volume - volume).abs() < 0.5 || since.elapsed() > OVERRIDE_FOR {
                self.volume_override.set(None);
            } else {
                state.volume = volume;
            }
        }
        if let Some((muted, since)) = self.mute_override.get() {
            if state.muted == muted || since.elapsed() > OVERRIDE_FOR {
                self.mute_override.set(None);
            } else {
                state.muted = muted;
            }
        }
        if let Some((track, since)) = self.subtitle_override.get() {
            if state.subtitle_track == track || since.elapsed() > OVERRIDE_FOR {
                self.subtitle_override.set(None);
            } else {
                state.subtitle_track = track;
            }
        }
        if let Some((speed, since)) = self.speed_override.get() {
            if (state.speed - speed).abs() < 0.001 || since.elapsed() > OVERRIDE_FOR {
                self.speed_override.set(None);
            } else {
                state.speed = speed;
            }
        }
        if let Some((track, since)) = self.audio_override.get() {
            if state.audio_track == Some(track) || since.elapsed() > OVERRIDE_FOR {
                self.audio_override.set(None);
            } else {
                state.audio_track = Some(track);
            }
        }
    }

    // ---- commands (queued; they never block the main loop)

    fn run(
        &self,
        what: &'static str,
        key: Option<&'static str>,
        f: impl FnOnce(&Player) -> CoreResult<()> + Send + 'static,
    ) {
        if let Some(worker) = self.worker.borrow().as_ref() {
            worker.enqueue(
                key,
                Box::new(move |player| {
                    if let Err(e) = f(player) {
                        eprintln!("lanterna: {what}: {e}");
                    }
                }),
            );
        }
    }

    /// Runs `f` on the player's command queue, in order with every other command (file loads, track
    /// picks), for work that must not interleave with them.
    pub fn on_player(&self, what: &'static str, f: impl FnOnce(&Player) + Send + 'static) {
        self.run(what, None, move |player| {
            f(player);
            Ok(())
        });
    }

    /// Opens a file; see [`Controller::open_paths`].
    pub fn open(&self, path: PathBuf) {
        self.open_paths(vec![path]);
    }

    /// Opens a file, or several as one playlist in the order given. Before the video renderer is
    /// attached only the latest request is remembered (it opens at that moment); after, it is queued
    /// with every other command, so a seek or a next-file right after it cannot reach the previous
    /// file. A document portal path (Flatpak) becomes the file's real path, so its folder can be
    /// listed.
    pub fn open_paths(&self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let paths = paths.into_iter().map(crate::portal::host_path).collect();
        self.recent.borrow_mut().tracker.cancel_continue();
        self.notify(&Update::Opening);
        if let Some(paths) = (self.request_open)(paths) {
            self.open_now(paths);
        }
    }

    /// Queues the opening of `paths` (the renderer is attached). Files that do not exist are left
    /// out, unless that leaves nothing: the failure is then reported for the first one.
    pub fn open_now(&self, paths: Vec<PathBuf>) {
        let bridge = self.bridge.clone();
        self.run("open", None, move |p| {
            let existing: Vec<PathBuf> = paths.iter().filter(|f| f.is_file()).cloned().collect();
            let usable = if existing.is_empty() { paths } else { existing };
            let result = match usable.as_slice() {
                [path] => p.open(path),
                _ => p.open_files(&usable),
            };
            result.inspect_err(|e| {
                let first = usable.first().map(|f| f.display().to_string());
                bridge.push(Raw::Error(format!(
                    "cannot open {}: {e}",
                    first.unwrap_or_default()
                )))
            })
        });
    }

    /// Opens a row of "Continue watching": from `resume` when the file has progress to continue.
    pub fn open_recent(&self, path: PathBuf, resume: Option<f64>) {
        self.open(path.clone());
        self.recent.borrow_mut().tracker.continue_from(path, resume);
    }

    pub fn toggle_pause(&self) {
        self.run("toggle pause", None, Player::toggle_pause);
    }

    pub fn set_paused(&self, paused: bool) {
        self.run("pause", None, move |p| p.set_paused(paused));
    }

    /// Absolute seek; while dragging only the newest target runs.
    #[allow(dead_code)]
    pub fn seek_absolute(&self, secs: f64) {
        self.recent.borrow_mut().tracker.user_seeked();
        self.run("seek", Some("seek"), move |p| p.seek_absolute(secs));
    }

    /// Seek to the nearest keyframe: fast, for scrubbing. Newer seeks replace older ones waiting.
    pub fn seek_scrub(&self, secs: f64) {
        self.recent.borrow_mut().tracker.user_seeked();
        self.run("seek", Some("seek"), move |p| {
            p.seek_absolute_with(secs, SeekPrecision::Keyframes)
        });
    }

    /// Frame-exact seek: the final position of a scrub.
    pub fn seek_exact(&self, secs: f64) {
        self.recent.borrow_mut().tracker.user_seeked();
        self.run("seek", Some("seek"), move |p| {
            p.seek_absolute_with(secs, SeekPrecision::Exact)
        });
    }

    pub fn seek_relative(&self, secs: f64) {
        self.recent.borrow_mut().tracker.user_seeked();
        self.run("seek", None, move |p| p.seek_relative(secs));
    }

    /// Sets the volume (0 to 130 %), remembers it in the settings and shows it in the state at once.
    pub fn set_volume(&self, volume: f64) {
        let volume = if volume.is_finite() {
            volume.clamp(0.0, VOLUME_MAX)
        } else {
            return;
        };
        self.state.borrow_mut().volume = volume;
        self.volume_override.set(Some((volume, Instant::now())));
        self.settings.borrow_mut().volume = volume.round() as u32;
        self.run("volume", Some("volume"), move |p| p.set_volume(volume));
        self.schedule_save();
        self.notify(&Update::State);
    }

    pub fn set_muted(&self, muted: bool) {
        self.state.borrow_mut().muted = muted;
        self.mute_override.set(Some((muted, Instant::now())));
        self.run("mute", Some("mute"), move |p| p.set_muted(muted));
        self.notify(&Update::State);
    }

    pub fn toggle_mute(&self) {
        let muted = !self.state.borrow().muted;
        self.set_muted(muted);
    }

    /// Selects a subtitle track (`None` turns subtitles off) and shows it in the state at once.
    pub fn select_subtitle(&self, track: Option<i64>) {
        self.state.borrow_mut().subtitle_track = track;
        self.subtitle_override.set(Some((track, Instant::now())));
        self.run("subtitle track", Some("subtitle"), move |p| {
            p.select_subtitle(track)
        });
        self.notify(&Update::State);
    }

    /// Sets the playback speed and shows it in the state at once.
    pub fn set_speed(&self, speed: f64) {
        self.state.borrow_mut().speed = speed;
        self.speed_override.set(Some((speed, Instant::now())));
        self.run("speed", Some("speed"), move |p| p.set_speed(speed));
        self.notify(&Update::State);
    }

    /// Forces the display aspect ratio (`None`: the file's own).
    pub fn set_aspect_override(&self, ratio: Option<f64>) {
        self.run("aspect ratio", Some("aspect"), move |p| {
            p.set_aspect_override(ratio)
        });
    }

    /// The 360 mode of the open file from the menu (`None`: follow the file's metadata). The new
    /// projection comes back as [`Update::Projection`].
    pub fn set_projection(&self, choice: Option<ProjectionOverride>) {
        self.run("360 mode", None, move |p| p.set_projection(choice));
    }

    /// Sets an mpv option (queued with the other commands, so it keeps their order).
    pub fn set_mpv_option(&self, name: &'static str, value: String) {
        self.run("mpv option", None, move |p| {
            p.set_mpv_property(name, &value)
        });
    }

    /// Adds an external subtitle file and selects it; the result comes back as
    /// [`Update::SubtitlesLoaded`].
    pub fn add_subtitle_file(&self, path: PathBuf) {
        let bridge = self.bridge.clone();
        self.run("load subtitles", None, move |p| {
            let result = p.add_subtitle_file(&path);
            bridge.push(Raw::SubtitlesLoaded(result.is_ok()));
            result
        });
    }

    /// Selects an audio track and shows it in the state at once.
    pub fn select_audio(&self, track: i64) {
        self.state.borrow_mut().audio_track = Some(track);
        self.audio_override.set(Some((track, Instant::now())));
        self.run("audio track", Some("audio"), move |p| p.select_audio(track));
        self.notify(&Update::State);
    }

    pub fn next_chapter(&self) {
        self.run("next chapter", None, Player::next_chapter);
    }

    pub fn previous_chapter(&self) {
        self.run("previous chapter", None, Player::previous_chapter);
    }

    /// One frame forward or back (the player is paused).
    pub fn frame_step(&self, forward: bool) {
        self.run("frame step", None, move |p| {
            if forward {
                p.frame_step()
            } else {
                p.frame_back_step()
            }
        });
    }

    /// Saves the current frame to `path` (creating its folder); the result comes back as
    /// [`Update::Screenshot`].
    pub fn screenshot(&self, path: PathBuf) {
        let bridge = self.bridge.clone();
        self.run("screenshot", None, move |p| {
            let result = (|| {
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                p.screenshot(&path)
            })();
            bridge.push(Raw::Screenshot(result.is_ok()));
            result
        });
    }

    /// Fill screen: the picture crops the black bars (a session setting; a sphere ignores it).
    pub fn set_fill_screen(&self, enabled: bool) {
        self.run("fill screen", Some("fill-screen"), move |p| {
            p.set_fill_screen(enabled)
        });
    }

    /// Turns the open file to `degrees` (0, 90, 180 or 270) on top of its own rotation and
    /// remembers it for the file; [`Update::Rotated`] follows. Nothing happens when the file is
    /// already turned that far, is a sphere, or is not the open one any more.
    pub fn rotate(&self, degrees: u32) {
        let Some(path) = self.media.borrow().as_ref().map(|m| m.path.clone()) else {
            return;
        };
        let bridge = self.bridge.clone();
        self.run("video rotation", None, move |p| {
            if p.state().path.as_deref() == Some(path.as_str())
                && !p.projection().is_360()
                && p.file_preferences().rotation.unwrap_or_default() != degrees
            {
                p.set_rotation(degrees)?;
                let effective = (p.source_rotation()? + degrees) % 360;
                bridge.push(Raw::Rotated {
                    path,
                    degrees,
                    effective,
                });
            }
            Ok(())
        });
    }

    /// Loops the open file `path` over `range` (seconds), or stops looping. A file that is no
    /// longer the open one is left alone and reported as [`Update::AbLoopRefused`].
    pub fn set_ab_loop(&self, path: String, range: Option<(f64, f64)>) {
        let bridge = self.bridge.clone();
        self.run("A-B repeat", None, move |p| {
            if !p.set_ab_loop(&path, range)? && range.is_some() {
                bridge.push(Raw::AbLoopRefused { path });
            }
            Ok(())
        });
    }

    /// Plays the playlist in shuffled order, or in its own; [`Update::Playlist`] follows.
    pub fn set_shuffle(&self, enabled: bool) {
        let bridge = self.bridge.clone();
        self.run("shuffle", None, move |p| {
            p.set_shuffle(enabled)?;
            bridge.push(Raw::Playlist);
            Ok(())
        });
    }

    /// Plays row `index` of the playlist (`path` is the file the row showed: a stale row is
    /// ignored). A file that ended is played at once.
    pub fn play_playlist_item(&self, index: usize, path: PathBuf, at_end: bool) {
        let bridge = self.bridge.clone();
        self.run("jump to playlist item", None, move |p| {
            match p.play_playlist_item(index, &path) {
                Ok(true) if at_end => p.set_paused(false),
                Ok(true) => Ok(()),
                Ok(false) => {
                    bridge.push(Raw::NotOpened);
                    Ok(())
                }
                Err(e) => {
                    bridge.push(Raw::Error(format!("cannot open {}: {e}", path.display())));
                    Err(e)
                }
            }
        });
    }

    pub fn next_in_folder(&self) {
        let bridge = self.bridge.clone();
        self.run("next file", None, move |p| {
            switched(&bridge, p.next_in_folder())
        });
    }

    /// Next file of the folder, playing at once (mpv pauses at the end of a file, also when the
    /// shell moves on): what repeating the folder does at the end of the last file.
    pub fn next_in_folder_playing(&self) {
        let bridge = self.bridge.clone();
        self.run("next file", None, move |p| {
            let moved = p.next_in_folder();
            if matches!(moved, Ok(true)) {
                p.set_paused(false)?;
            }
            switched(&bridge, moved)
        });
    }

    pub fn previous_in_folder(&self) {
        let bridge = self.bridge.clone();
        self.run("previous file", None, move |p| {
            switched(&bridge, p.previous_in_folder())
        });
    }

    // ---- settings

    /// Applies new settings: the player re-applies what it can to the open file and the next ones,
    /// and the file on disk follows after a short quiet time. The volume the settings hold is the
    /// controller's own, so it is kept.
    pub fn update_settings(&self, mut new: Settings) {
        let old = {
            let mut current = self.settings.borrow_mut();
            new.volume = current.volume;
            new.window = current.window;
            std::mem::replace(&mut *current, new.clone())
        };
        let (device_changed, recent_changed) = (
            old.audio_device != new.audio_device,
            old.remember_recent != new.remember_recent,
        );
        let remember = new.remember_recent;
        let level_changed = old.level_horizon != new.level_horizon;
        let bridge = self.bridge.clone();
        self.run("update settings", None, move |p| {
            p.update_settings(new)?;
            // The 360 pass reads the levelling from the player: drawn again only once it has it.
            if level_changed {
                bridge.push(Raw::LevelApplied);
            }
            Ok(())
        });
        self.schedule_save();
        if device_changed {
            self.device_fallback.set(false);
            self.check_audio_device();
        }
        if recent_changed {
            if remember {
                self.refresh_recent();
            } else {
                self.clear_recent();
            }
        }
        self.notify(&Update::Settings);
    }

    // ---- delays, repeat, output device

    /// The open file's remembered delays and tracks.
    pub fn file_preferences(&self) -> FilePrefs {
        self.file_prefs.borrow().1
    }

    /// Reads the preferences the core holds for `path` on the worker thread.
    fn read_file_preferences(&self, path: String) {
        let bridge = self.bridge.clone();
        self.run("read file preferences", None, move |p| {
            bridge.push(Raw::FilePrefs {
                path,
                prefs: p.file_preferences(),
            });
            Ok(())
        });
    }

    /// Moves the subtitle or audio delay of the open file by `step_ms` (`None` resets it) and
    /// remembers it; the new value comes back as [`Update::Delay`].
    pub fn change_delay(&self, audio: bool, step_ms: Option<i64>) {
        // The file the key was pressed for: if another one is loading by the time the command runs,
        // the delay is not applied to it.
        let Some(path) = self.media.borrow().as_ref().map(|m| m.path.clone()) else {
            return;
        };
        let bridge = self.bridge.clone();
        self.run("change delay", None, move |p| {
            if p.state().path.as_deref() != Some(path.as_str()) {
                return Ok(());
            }
            let prefs = p.file_preferences();
            let old = if audio {
                prefs.audio_delay
            } else {
                prefs.sub_delay
            }
            .unwrap_or_default();
            let ms = step_ms.map_or(0, |step| {
                crate::menu::delay_millis(old).saturating_add(step)
            });
            let seconds = ms as f64 / 1000.0;
            if audio {
                p.set_audio_delay(seconds)?;
            } else {
                p.set_subtitle_delay(seconds)?;
            }
            bridge.push(Raw::Delay { path, audio, ms });
            Ok(())
        });
    }

    pub fn repeat(&self) -> Repeat {
        self.repeat.get()
    }

    /// Repeat off, the file, or the folder (the playlist wraps round after the last file).
    pub fn set_repeat(&self, mode: Repeat) {
        if self.repeat.replace(mode) == mode {
            return;
        }
        self.run("repeat", None, move |p| {
            p.mpv_command(&[
                "set",
                "loop-file",
                if mode == Repeat::File { "inf" } else { "no" },
            ])?;
            p.set_repeat(mode)
        });
        self.notify(&Update::Repeat(mode));
    }

    /// The output devices mpv lists now, as `(name, description)`.
    pub fn audio_devices(&self) -> Vec<(String, String)> {
        self.player()
            .and_then(|p| p.audio_devices().ok())
            .unwrap_or_default()
    }

    /// Checks, off the main thread and only when a device is remembered, that it is still there.
    pub fn check_audio_device(&self) {
        let Some(name) = self
            .settings
            .borrow()
            .audio_device
            .clone()
            .filter(|name| name != "auto")
        else {
            self.device_fallback.set(false);
            return;
        };
        if !self.persist {
            return;
        }
        let bridge = self.bridge.clone();
        self.run("check audio device", None, move |p| {
            // A failed or empty list is a transient answer: it never counts as "missing".
            if let Ok(list) = p.audio_devices()
                && !list.is_empty()
            {
                let present = list.iter().any(|(n, _)| *n == name);
                bridge.push(Raw::AudioDevice { name, present });
            }
            Ok(())
        });
    }

    /// The remembered device stays in the settings: while it is absent playback uses the default
    /// device, and the saved one is used again as soon as it is listed.
    fn on_audio_device(&self, name: &str, present: bool) {
        if self.closing.get() || self.settings.borrow().audio_device.as_deref() != Some(name) {
            return;
        }
        if !present && !self.device_fallback.get() {
            self.device_fallback.set(true);
            self.run("audio device fallback", None, |p| {
                p.mpv_command(&["set", "audio-device", "auto"])
            });
            self.notify(&Update::AudioDeviceMissing);
        } else if present && self.device_fallback.get() {
            self.device_fallback.set(false);
            let name = name.to_owned();
            self.run("audio device back", None, move |p| {
                p.mpv_command(&["set", "audio-device", &name])
            });
        }
    }

    // ---- recent files

    /// The files to show: empty while "remember recent files" is off.
    pub fn recent_entries(&self) -> Vec<RecentEntry> {
        if self.settings.borrow().remember_recent {
            self.recent.borrow().entries.clone()
        } else {
            Vec::new()
        }
    }

    fn send_recent(&self, request: Request) {
        if !self.persist {
            return;
        }
        let mut state = self.recent.borrow_mut();
        if state.worker.is_none() {
            let bridge = self.bridge.clone();
            state.worker =
                recent::Worker::start(default_dirs().data_dir, move |generation, entries| {
                    bridge.push(Raw::Recent {
                        generation,
                        entries,
                    })
                });
        }
        if let Some(worker) = &state.worker {
            worker.send(request);
        }
    }

    /// Reads the list again (files that disappeared are dropped).
    pub fn refresh_recent(&self) {
        if self.settings.borrow().remember_recent && !self.closing.get() {
            let generation = self.recent.borrow().generation;
            self.send_recent(Request::Refresh(generation));
        }
    }

    /// Forgets every recent file.
    pub fn clear_recent(&self) {
        let generation = {
            let mut state = self.recent.borrow_mut();
            state.generation = state.generation.wrapping_add(1);
            state.entries.clear();
            state.generation
        };
        // The open file is not put back by its next progress save.
        let _ = self.recent.borrow_mut().tracker.finish();
        self.send_recent(Request::Clear(generation));
        self.notify(&Update::Recent);
    }

    fn on_recent(&self, generation: u64, entries: Vec<RecentEntry>) {
        if self.closing.get() {
            return;
        }
        {
            let mut state = self.recent.borrow_mut();
            if generation != state.generation || state.entries == entries {
                return;
            }
            state.entries = entries;
        }
        self.notify(&Update::Recent);
    }

    fn touch_recent(&self, progress: recent::Progress) {
        if self.settings.borrow().remember_recent {
            let generation = self.recent.borrow().generation;
            self.send_recent(Request::Touch(progress, generation));
        }
    }

    fn track_recent(&self, state: &PlaybackState) {
        if !self.settings.borrow().remember_recent {
            return;
        }
        let due = self
            .recent
            .borrow_mut()
            .tracker
            .track(state, Instant::now());
        if let Some(progress) = due {
            self.touch_recent(progress);
        }
    }

    fn recent_loaded(&self, info: &MediaInfo) {
        let remember = self.settings.borrow().remember_recent;
        let loaded = self
            .recent
            .borrow_mut()
            .tracker
            .loaded(info, remember, Instant::now());
        for progress in [loaded.previous, loaded.current].into_iter().flatten() {
            self.touch_recent(progress);
        }
        if let Some(position) = loaded.seek_to {
            self.run("continue watching", None, move |p| {
                p.seek_absolute(position)
            });
            self.notify(&Update::Resumed(position));
        }
    }

    /// The window closes: the open file's progress is saved and the list's thread finishes.
    /// Returns the thread's handle: the caller joins it once the player is down, so the last save
    /// overlaps with the rest of the shutdown instead of delaying it.
    fn stop_recent(&self) -> Option<std::thread::JoinHandle<()>> {
        let state = self.state.borrow().clone();
        self.track_recent(&state);
        let last = self.recent.borrow_mut().tracker.finish();
        if let Some(progress) = last {
            self.touch_recent(progress);
        }
        let worker = self.recent.borrow_mut().worker.take();
        worker.and_then(recent::Worker::stop)
    }

    /// The file ended or failed: its progress is saved for good (a finished file leaves "Continue
    /// watching") and it is not tracked any more.
    fn finish_recent(&self) {
        let state = self.state.borrow().clone();
        self.track_recent(&state);
        let last = self.recent.borrow_mut().tracker.finish();
        if let Some(progress) = last {
            self.touch_recent(progress);
        }
    }

    /// Keeps the subtitles above the bar: `inset_px` is the height of the strip at the bottom of the
    /// window (physical pixels) they must stay above, `None` for the default place. Only the latest
    /// value of a burst reaches the player.
    pub fn set_subtitle_inset(&self, inset_px: Option<u32>, window_height_px: u32) {
        self.run("subtitle position", Some("subtitle-inset"), move |p| {
            p.set_subtitle_bottom_inset(inset_px, window_height_px)
        });
    }

    fn schedule_save(&self) {
        if !self.persist || self.save_timer.borrow().is_some() {
            return;
        }
        let me = self.me.clone();
        let id = glib::timeout_add_local_once(SAVE_DELAY, move || {
            if let Some(controller) = me.upgrade() {
                controller.save_timer.borrow_mut().take();
                controller.write_settings();
            }
        });
        *self.save_timer.borrow_mut() = Some(id);
    }

    fn write_settings(&self) {
        if !self.persist {
            return;
        }
        if self.invalid_file.replace(false) {
            let _ = std::fs::rename(
                self.config_dir.join("settings.toml"),
                self.config_dir.join("settings.toml.bad"),
            );
        }
        if let Err(e) = self.settings.borrow().save(&self.config_dir) {
            eprintln!("lanterna: cannot save settings: {e}");
        }
    }

    /// Writes the settings (with the window size, if known) and the resume position now, and
    /// changes nothing else: unlike `save_on_close` it can be followed by playback going on, for
    /// example when a logout that was announced gets cancelled.
    pub fn checkpoint(&self, window: Option<WindowGeometry>) {
        if window.is_some() {
            self.settings.borrow_mut().window = window;
        }
        self.write_settings();
        if let Some(player) = self.player() {
            player.save_resume_now();
        }
    }

    /// The window is closing: remember its size and the volume.
    pub fn save_on_close(&self, window: Option<WindowGeometry>) {
        self.closing.set(true);
        if let Some(source) = self.save_timer.borrow_mut().take() {
            source.remove();
        }
        {
            let mut settings = self.settings.borrow_mut();
            if window.is_some() {
                settings.window = window;
            }
        }
        self.write_settings();
    }
}

/// The result of asking the player for another file: when none was started the interface is told,
/// as it expects a file to load.
fn switched(bridge: &Arc<Bridge>, moved: CoreResult<bool>) -> CoreResult<()> {
    match moved {
        Ok(true) => Ok(()),
        Ok(false) => {
            bridge.push(Raw::NotOpened);
            Ok(())
        }
        Err(e) => {
            bridge.push(Raw::NotOpened);
            Err(e)
        }
    }
}

/// `info` is the LRV preview of the open Insta360 file taking its place: the core reports it
/// under the original's path, so the session goes on.
fn is_preview_switch(open: Option<&MediaInfo>, info: &MediaInfo) -> bool {
    info.insta360_preview && open.is_some_and(|m| m.path == info.path)
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    fn info(path: &str, preview: bool) -> MediaInfo {
        MediaInfo {
            path: path.into(),
            duration: 3.0,
            title: None,
            kind: lanterna_core::MediaKind::Video,
            artist: None,
            album: None,
            video_width: 1920,
            video_height: 960,
            video_rotation: 0,
            tracks: Vec::new(),
            chapters: Vec::new(),
            resume_position: None,
            projection: Projection::flat(),
            insta360_missing_twin: false,
            insta360_missing_lens: false,
            insta360_preview: preview,
            loaded_at: Instant::now(),
        }
    }

    #[test]
    fn only_the_preview_of_the_open_file_keeps_the_session() {
        let original = info("/clips/VID_1_00_001.insv", false);
        let preview = info("/clips/VID_1_00_001.insv", true);
        assert!(is_preview_switch(Some(&original), &preview));
        // Another file, nothing open, or the original itself: a new file.
        assert!(!is_preview_switch(
            Some(&info("/clips/other.mp4", false)),
            &preview
        ));
        assert!(!is_preview_switch(None, &preview));
        assert!(!is_preview_switch(Some(&original), &original));
    }
}
