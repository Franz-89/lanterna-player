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

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use gtk::glib;
use lanterna_core::engine::player::PlaybackStatistics;
use lanterna_core::library::resume::SubtitlePrefs;
use lanterna_core::{
    DeviceStep, DeviceWatch, EndReason, FilePrefs, InfoRow, MediaInfo, OpenFailure, PlaybackState,
    Player, PlayerListener, Projection, ProjectionOverride, RecentEntry, Repeat,
    Result as CoreResult, SeekPrecision, Settings, Track, VOLUME_MAX, WindowGeometry, default_dirs,
};

use crate::empty_state::recent;
use crate::empty_state::recent::Request;
use crate::platform::timing;

mod bridge;
mod commands;
mod recent_files;
mod settings;
mod subtitles;
mod worker;

pub(crate) use bridge::*;
use worker::*;

/// Quiet time after the last volume change before the settings file is written.
const SAVE_DELAY: Duration = Duration::from_secs(1);

/// How long a command's value wins over a state from the core that has not caught up.
const OVERRIDE_FOR: Duration = Duration::from_secs(2);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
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
    /// Part of an open request was left out (an address among files, several addresses): said on
    /// the screen, loading and playback untouched.
    OpenNotice(String),
    /// An open request failed. When `failure.keeps_file()` the playing file stays untouched and
    /// only the request is over; otherwise nothing plays any more. `address`: the request was a
    /// network address (it gets the network notice). `message` is for the log.
    OpenFailed {
        failure: OpenFailure,
        address: bool,
        message: String,
    },
    /// A file or network address started and then failed: nothing plays any more. `message` is for
    /// the log.
    PlayFailed {
        address: bool,
        message: String,
    },
    /// A Blender file is being made ready in the background (`true`), or no longer is: the playing file
    /// stays open and plays meanwhile.
    Preparing(bool),
    /// A screenshot was asked for: it was saved (true) or not.
    Screenshot(bool),
    /// A subtitle file was added: it was (true) or not.
    SubtitlesLoaded(bool),
    /// The open file's remembered second subtitle and synchronized copy changed:
    /// [`Controller::subtitle_preferences`].
    SubtitlePrefs,
    /// A step of the audio alignment of the subtitles finished or advanced.
    SubtitleSync(crate::tracks::sync::Event),
    /// The intro of a series was marked or searched for.
    Intro(crate::series::intro::Event),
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
    /// The conversion asked for could not be applied (file name, reason).
    LogColorsFailed {
        file: String,
        reason: String,
    },
    /// The conversion remembered for the file could not be applied: it plays without it.
    LogColorsGone {
        file: String,
        reason: String,
    },
    /// The A-B loop could not be set: the file changed meanwhile.
    AbLoopRefused,
    /// The playlist order (shuffle) changed: read the player.
    Playlist,
    /// The open Insta360 file now plays as its low-resolution LRV preview, from the same position:
    /// [`Controller::media`] and [`Controller::tracks`] changed, the rest of the session (path,
    /// remembered delays and tracks, A-B loop, recent-files progress) is the same file's.
    PreviewLoaded(MediaInfo),
    /// An explicitly opened Insta360 preview has a complete original beside it: the interface asks
    /// which to play and answers with [`Controller::open_resolved`]. Nothing is opened until then.
    FullResolution {
        serial: u64,
        paths: Vec<PathBuf>,
        index: usize,
        original: PathBuf,
    },
    /// The open Insta360 file plays slowly on this computer and has no LRV preview to switch to.
    SlowPlayback,
    /// A file of a selection could not be opened and the next one is on its way.
    FileSkipped,
    /// The turn of a photo could not be written to its file: it stays on the view only.
    RotationNotSaved,
    /// The player levels the horizon (or stops) as the settings now say: the 360 picture is drawn
    /// differently.
    LevelApplied,
    /// Statistics for the open statistics panel's poll `token`: the load they were read for and
    /// the snapshot (none when nothing is loaded).
    Statistics {
        token: Arc<AtomicBool>,
        loaded_at: Option<Instant>,
        snapshot: Option<Box<PlaybackStatistics>>,
    },
    /// The rows for the open picture information panel's `token`: the load they were read for and
    /// the rows (none when no picture was loaded, or another file loaded during the read).
    ImageInfo {
        token: Arc<AtomicBool>,
        loaded_at: Option<Instant>,
        rows: Option<Vec<InfoRow>>,
    },
    /// The photo editor has news.
    Edit(crate::panels::photo_edit::EditNews),
}

type Subscriber = Rc<dyn Fn(&Controller, &Update)>;
/// Waits for the values of [`Controller::read_properties`].
type PropertyReader = Box<dyn FnOnce(Vec<Option<String>>)>;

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
    /// See [`Controller::open_serial`].
    open_serial: Cell<u64>,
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
    /// The log conversion of the open file, with the path it belongs to.
    log_colors: RefCell<(String, lanterna_core::media::log_video::LogColors)>,
    /// The open file's second subtitle and synchronized copy, kept the same way.
    sub_prefs: RefCell<(String, SubtitlePrefs)>,
    /// Moves playback to the default output device while the remembered one is missing.
    device_watch: RefCell<DeviceWatch>,
    /// The output devices of the last read, for the menus.
    audio_devices: RefCell<Vec<(String, String)>>,
    /// What waits for the mpv properties asked with [`Controller::read_properties`], by token.
    property_reads: RefCell<HashMap<u64, PropertyReader>>,
    next_property_read: Cell<u64>,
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

/// Reads the settings without touching the disk, so `--measure` runs and a second launch that only
/// forwards its file never create or rewrite them (only the leftovers of a cut-short save are removed). The flag says the file is not valid: the first
/// save sets it aside. The file is written by [`Controller::save_on_close`] and the volume save.
pub fn load_settings() -> (Settings, PathBuf, bool) {
    let config_dir = default_dirs().config_dir;
    Settings::sweep_stale_tmp(&config_dir);
    let (settings, invalid_file) = Settings::load_without_writing(&config_dir, None);
    (settings, config_dir, invalid_file)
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
            open_serial: Cell::new(0),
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
            log_colors: RefCell::new((String::new(), Default::default())),
            sub_prefs: RefCell::new((String::new(), SubtitlePrefs::default())),
            device_watch: RefCell::new(DeviceWatch::default()),
            audio_devices: RefCell::new(Vec::new()),
            property_reads: RefCell::new(HashMap::new()),
            next_property_read: Cell::new(1),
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

    /// The open picture has a clip that can play (a motion photo). Read at every redraw of the
    /// bar, so it does not copy the file's information.
    pub fn has_motion(&self) -> bool {
        self.media
            .borrow()
            .as_ref()
            .and_then(|m| m.image.as_ref())
            .is_some_and(|image| image.motion)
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
        // Reads queued for a player that is replaced are never answered: they end empty now.
        self.end_property_reads();
        *self.worker.borrow_mut() = Worker::start(player.clone());
        *self.player.borrow_mut() = Some(player);
        self.notify(&Update::Ready);
        self.check_audio_device();
        self.refresh_audio_devices();
        self.refresh_recent();
    }

    /// The player could not be created.
    pub fn set_failed(&self, message: String) {
        self.notify(&Update::Failed(message));
    }

    /// A file that cannot be opened outside the player (for example a URI that is not a local
    /// file): refused, the playing file stays.
    pub fn report_open_refused(&self, message: String) {
        self.notify(&Update::OpenFailed {
            failure: OpenFailure::Refused,
            address: false,
            message,
        });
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
                    let info = *info;
                    log::info!("the LRV preview now stands in for {}", info.path);
                    *self.tracks.borrow_mut() = info.tracks.clone();
                    *self.media.borrow_mut() = Some(info.clone());
                    self.notify(&Update::PreviewLoaded(info));
                }
                Raw::Loaded(info) => {
                    let info = *info;
                    // The speed belongs to the file: the core reports the one the new file starts
                    // with (1x, or the one remembered for it, or the playlist's), and a choice made
                    // a moment before must not hide it.
                    self.speed_override.set(None);
                    self.recent_loaded(&info);
                    *self.tracks.borrow_mut() = info.tracks.clone();
                    *self.media.borrow_mut() = Some(info.clone());
                    *self.file_prefs.borrow_mut() = (info.path.clone(), FilePrefs::default());
                    *self.log_colors.borrow_mut() = (info.path.clone(), Default::default());
                    self.read_file_preferences(info.path.clone());
                    *self.sub_prefs.borrow_mut() = (info.path.clone(), SubtitlePrefs::default());
                    self.read_subtitle_preferences();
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
                Raw::OpenNotice(_) if self.closing.get() => {}
                Raw::OpenNotice(text) => self.notify(&Update::OpenNotice(text)),
                Raw::Error(_) if self.closing.get() => {}
                Raw::Error(message) => {
                    self.finish_recent();
                    self.check_audio_device();
                    self.notify(&Update::Error(message))
                }
                Raw::OpenFailed { .. } | Raw::PlayFailed { .. } if self.closing.get() => {}
                Raw::OpenFailed {
                    failure,
                    address,
                    message,
                } => {
                    // A refusal leaves the file that plays tracked and its device in place.
                    if !failure.keeps_file() {
                        self.finish_recent();
                        self.check_audio_device();
                    }
                    self.notify(&Update::OpenFailed {
                        failure,
                        address,
                        message,
                    })
                }
                Raw::PlayFailed { address, message } => {
                    self.finish_recent();
                    self.check_audio_device();
                    self.notify(&Update::PlayFailed { address, message })
                }
                Raw::Preparing(_) if self.closing.get() => {}
                Raw::Preparing(preparing) => self.notify(&Update::Preparing(preparing)),
                Raw::Screenshot(saved) => self.notify(&Update::Screenshot(saved)),
                Raw::SubtitlesLoaded(ok) => self.notify(&Update::SubtitlesLoaded(ok)),
                Raw::Projection(p) => self.notify(&Update::Projection(*p)),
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
                Raw::LogColors { path, choice } => {
                    // The menu reads the choice when it opens.
                    let mut cached = self.log_colors.borrow_mut();
                    if cached.0 == path {
                        cached.1 = choice;
                    }
                }
                Raw::LogColorsFailed { file, reason } => {
                    self.notify(&Update::LogColorsFailed { file, reason })
                }
                Raw::LogColorsGone { file, reason } => {
                    self.notify(&Update::LogColorsGone { file, reason })
                }
                Raw::FilePrefs { path, prefs } => {
                    let mut cached = self.file_prefs.borrow_mut();
                    if cached.0 == path {
                        cached.1 = prefs;
                    }
                }
                Raw::SubtitlePrefs { path, prefs } => {
                    let current = {
                        let mut cached = self.sub_prefs.borrow_mut();
                        let current = cached.0 == path;
                        if current {
                            cached.1 = prefs;
                        }
                        current
                    };
                    if current {
                        self.notify(&Update::SubtitlePrefs);
                    }
                }
                Raw::SubtitleSync(event) => self.notify(&Update::SubtitleSync(event)),
                Raw::Intro(event) => self.notify(&Update::Intro(event)),
                Raw::AudioDevices(list) => self.on_audio_devices(list),
                Raw::Properties { token, values } => {
                    let done = self.property_reads.borrow_mut().remove(&token);
                    if let (Some(done), false) = (done, self.closing.get()) {
                        done(values);
                    }
                }
                Raw::NotOpened => self.notify(&Update::NotOpened),
                Raw::FullResolution {
                    serial,
                    paths,
                    index,
                    original,
                } => self.notify(&Update::FullResolution {
                    serial,
                    paths,
                    index,
                    original,
                }),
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
                Raw::FileSkipped => self.notify(&Update::FileSkipped),
                Raw::RotationNotSaved => self.notify(&Update::RotationNotSaved),
                Raw::LevelApplied => self.notify(&Update::LevelApplied),
                Raw::Statistics {
                    token,
                    loaded_at,
                    snapshot,
                } if !self.closing.get() => self.notify(&Update::Statistics {
                    token,
                    loaded_at,
                    snapshot,
                }),
                Raw::Statistics { .. } => {}
                Raw::ImageInfo {
                    token,
                    loaded_at,
                    rows,
                } if !self.closing.get() => self.notify(&Update::ImageInfo {
                    token,
                    loaded_at,
                    rows,
                }),
                Raw::ImageInfo { .. } => {}
                Raw::Edit(_) if self.closing.get() => {}
                Raw::Edit(news) => self.notify(&Update::Edit(news)),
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
            bridge.push(refusal_of(&e).unwrap_or(Raw::NotOpened));
            Err(e)
        }
    }
}

/// What the interface is told when a 3D model is refused: the notice that says why. `None` for
/// every other error.
fn refusal_of(e: &lanterna_core::CoreError) -> Option<Raw> {
    match e.open_failure() {
        failure @ (OpenFailure::UnsupportedModel { .. } | OpenFailure::InvalidModel) => {
            Some(Raw::OpenFailed {
                failure,
                address: false,
                message: e.to_string(),
            })
        }
        _ => None,
    }
}

/// `info` is the LRV preview of the open Insta360 file taking its place: the core reports it
/// under the original's path, so the session goes on.
fn is_preview_switch(open: Option<&MediaInfo>, info: &MediaInfo) -> bool {
    info.insta360_preview && open.is_some_and(|m| m.path == info.path)
}

#[cfg(test)]
mod tests;
