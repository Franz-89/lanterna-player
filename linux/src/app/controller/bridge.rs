//! How the player's events reach the main loop: the raw events, the bridge and its listener.

use lanterna_core::EditEnd;
use lanterna_core::image::save::{EditError, Saved};

use super::*;
use crate::panels::photo_edit::EditNews;

// ---------------------------------------------------------------------------------------------
// Core -> main loop

/// What the core reported, waiting for the main loop.
pub(crate) enum Raw {
    /// A request to play another file of the folder or list came to nothing (no file loads).
    NotOpened,
    State(PlaybackState),
    Loaded(Box<MediaInfo>),
    Tracks(Vec<Track>),
    Ended(EndReason),
    Error(String),
    /// Part of an open request was left out; what is opened goes on.
    OpenNotice(String),
    /// An open request failed (see [`Update::OpenFailed`]).
    OpenFailed {
        failure: OpenFailure,
        address: bool,
        message: String,
    },
    /// A file or address started and failed (see [`Update::PlayFailed`]).
    PlayFailed {
        address: bool,
        message: String,
    },
    /// A Blender file is being made ready in the background (`true`), or no longer is.
    Preparing(bool),
    Screenshot(bool),
    SubtitlesLoaded(bool),
    Projection(Box<Projection>),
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
    /// The second subtitle and synchronized copy the core remembers for `path`.
    SubtitlePrefs {
        path: String,
        prefs: SubtitlePrefs,
    },
    /// The audio alignment of the subtitles has news.
    SubtitleSync(crate::tracks::sync::Event),
    /// The intro of a series was marked or searched for.
    Intro(crate::series::intro::Event),
    /// The answer to [`Controller::read_properties`]: the values in the order asked.
    Properties {
        token: u64,
        values: Vec<Option<String>>,
    },
    /// The output devices mpv lists now (never empty).
    AudioDevices(Vec<(String, String)>),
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
    /// The log conversion of the file `path`, as the player has it.
    LogColors {
        path: String,
        choice: lanterna_core::media::log_video::LogColors,
    },
    /// The conversion asked for could not be applied.
    LogColorsFailed {
        file: String,
        reason: String,
    },
    /// The remembered conversion could not be applied when the file opened.
    LogColorsGone {
        file: String,
        reason: String,
    },
    /// An A-B loop was refused: the file it was set for is no longer the loaded one.
    AbLoopRefused {
        path: String,
    },
    /// The playlist or its order changed.
    Playlist,
    /// The first file of an explicit open is an Insta360 preview with a complete original beside
    /// it: ask which to play. `serial` is the open request's count, `paths` the selection.
    FullResolution {
        serial: u64,
        paths: Vec<std::path::PathBuf>,
        index: usize,
        /// The complete original of `paths[index]`.
        original: std::path::PathBuf,
    },
    /// An Insta360 file plays slowly and has no LRV preview to fall back to.
    SlowPlayback,
    /// See [`super::Update::FileSkipped`].
    FileSkipped,
    /// The turn of a photo could not be written to its file: it stays on the view only.
    RotationNotSaved,
    /// The player has the new horizon levelling setting.
    LevelApplied,
    /// Statistics read for the poll `token`, for the load that began at `loaded_at`.
    Statistics {
        token: Arc<AtomicBool>,
        loaded_at: Option<Instant>,
        snapshot: Option<Box<PlaybackStatistics>>,
    },
    /// The rows of the picture information panel read for the poll `token`, for the load that
    /// began at `loaded_at`.
    ImageInfo {
        token: Arc<AtomicBool>,
        loaded_at: Option<Instant>,
        rows: Option<Vec<InfoRow>>,
    },
    /// The photo editor has news.
    Edit(crate::panels::photo_edit::EditNews),
}

/// Queue shared between the core's threads and the main loop.
pub struct Bridge {
    queue: Mutex<VecDeque<Raw>>,
    /// A wake-up is already on its way to the main loop.
    pending: AtomicBool,
    /// The load of the newest file the core reported, set on the core's thread so a command can
    /// tell whether it still belongs to the file it was asked for.
    loaded_at: Mutex<Option<Instant>>,
}

thread_local! {
    /// The controller of the main thread, the one that drains the bridge.
    pub(crate) static CONTROLLER: RefCell<Weak<Controller>> = const { RefCell::new(Weak::new()) };
}

impl Bridge {
    pub fn new() -> Arc<Bridge> {
        Arc::new(Bridge {
            queue: Mutex::new(VecDeque::new()),
            pending: AtomicBool::new(false),
            loaded_at: Mutex::new(None),
        })
    }

    /// The load of the newest file the core reported.
    pub(crate) fn loaded_at(&self) -> Option<Instant> {
        *lock(&self.loaded_at)
    }

    /// The listener to give to the core.
    pub fn listener(self: &Arc<Self>) -> Arc<dyn PlayerListener> {
        Arc::new(BridgeListener(self.clone()))
    }

    pub(crate) fn push(self: &Arc<Self>, raw: Raw) {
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

    pub(crate) fn take(&self) -> Vec<Raw> {
        self.pending.store(false, Ordering::SeqCst);
        lock(&self.queue).drain(..).collect()
    }
}

pub(super) struct BridgeListener(Arc<Bridge>);

impl PlayerListener for BridgeListener {
    fn on_state_changed(&self, state: PlaybackState) {
        self.0.push(Raw::State(state));
    }

    fn on_file_loaded(&self, info: MediaInfo) {
        // Marked here, not after the hop to the main loop, so the measure does not include the wait.
        timing::mark_loaded();
        *lock(&self.0.loaded_at) = Some(info.loaded_at);
        self.0.push(Raw::Loaded(Box::new(info)));
    }

    fn on_tracks_changed(&self, tracks: Vec<Track>) {
        self.0.push(Raw::Tracks(tracks));
    }

    fn on_projection_changed(&self, projection: Projection) {
        self.0.push(Raw::Projection(Box::new(projection)));
    }

    fn on_end_of_file(&self, reason: EndReason) {
        if let EndReason::Error = reason {
            self.0
                .push(Raw::Error("the file could not be played".into()));
        }
        self.0.push(Raw::Ended(reason));
    }

    fn on_error(&self, message: String) {
        self.0.push(Raw::PlayFailed {
            address: false,
            message,
        });
    }

    fn on_address_error(&self, message: String) {
        self.0.push(Raw::PlayFailed {
            address: true,
            message,
        });
    }

    fn on_log_colors_unavailable(&self, file: String, reason: String) {
        self.0.push(Raw::LogColorsGone { file, reason });
    }

    fn on_file_skipped(&self, message: String) {
        log::warn!("skipped a file of the selection: {message}");
        self.0.push(Raw::FileSkipped);
    }

    fn on_slow_playback(&self) {
        self.0.push(Raw::SlowPlayback);
    }

    fn on_file_preparing(&self, preparing: bool) {
        self.0.push(Raw::Preparing(preparing));
    }

    fn on_model_refused(&self, feature: Option<String>) {
        self.0.push(Raw::OpenFailed {
            failure: OpenFailure::for_model(feature),
            address: false,
            message: "3D model refused".into(),
        });
    }

    fn on_picture_rotation_saved(&self, written: bool) {
        // A turn that is written needs no word: the view was turned already.
        if !written {
            self.0.push(Raw::RotationNotSaved);
        }
    }

    fn on_edit_ready(&self, result: Result<(), EditError>) {
        self.0.push(Raw::Edit(EditNews::Ready(result)));
    }

    fn on_edit_saved(&self, result: Result<Saved, EditError>) {
        self.0.push(Raw::Edit(EditNews::Saved(result)));
    }

    fn on_edit_ended(&self, reason: EditEnd) {
        self.0.push(Raw::Edit(EditNews::Ended(reason)));
    }
}
