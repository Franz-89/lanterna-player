//! The TVs found and the active cast, as the interface keeps them.

use super::*;

// ---------------------------------------------------------------------------------------------
// State kept by the application
// ---------------------------------------------------------------------------------------------

/// The cast mode of the window: one TV, one file.
pub struct Active {
    pub id: u64,
    pub device: CastDevice,
    /// The file being cast.
    pub path: PathBuf,
    pub slot: ControllerSlot,
    pub cancel: Arc<AtomicBool>,
    pub machine: Machine,
    /// Volume of the TV as shown on the bar, 0 to 100.
    pub volume: f64,
    /// The volume before muting, when muted from the window.
    pub muted_from: Option<f64>,
    /// A stop requested by the user is under way.
    pub leaving: bool,
    /// The TV was told to load the file at least once (a later failure is a re-cast failing).
    pub started_once: bool,
    /// The local playback was paused when the cast began (restored when it ends without the TV playing).
    pub was_paused: bool,
    /// The casts of this session, one at a time.
    pub recasts: Arc<Recasts>,
    _sleep: SleepGuard,
}

impl Active {
    pub fn new(
        id: u64,
        device: CastDevice,
        path: PathBuf,
        machine: Machine,
        volume: f64,
        was_paused: bool,
        sleep: SleepGuard,
    ) -> Active {
        Active {
            id,
            device,
            path,
            slot: Arc::new(Mutex::new(None)),
            cancel: Arc::new(AtomicBool::new(false)),
            machine,
            volume,
            muted_from: None,
            leaving: false,
            started_once: false,
            was_paused,
            recasts: Recasts::new(),
            _sleep: sleep,
        }
    }
}

/// Everything casting keeps in the application.
pub struct CastState {
    pub devices: Vec<KnownDevice>,
    pub next_device_id: u64,
    pub next_session: u64,
    pub searching: Arc<AtomicBool>,
    pub encoders: Arc<OnceLock<EncoderCaps>>,
    /// Whether ffmpeg has the `subtitles` filter (libass), known after the first probe.
    pub burn_filter: Arc<OnceLock<bool>>,
    /// Keep the look of ASS subtitles by burning them in (a menu choice, kept for the session).
    pub keep_sub_style: bool,
    pub active: Option<Active>,
    /// When the last search started.
    pub last_search: Option<Instant>,
    /// The application is closing: nothing starts again.
    pub closed: bool,
    /// The timers of the cast mode: the periodic search and the debounced re-cast.
    pub search_timer: Option<glib::SourceId>,
    pub recast_timer: Option<glib::SourceId>,
}

impl CastState {
    pub fn new() -> CastState {
        CastState {
            devices: Vec::new(),
            next_device_id: 1,
            next_session: 1,
            searching: Arc::new(AtomicBool::new(false)),
            encoders: Arc::new(OnceLock::new()),
            burn_filter: Arc::new(OnceLock::new()),
            keep_sub_style: false,
            active: None,
            last_search: None,
            closed: false,
            search_timer: None,
            recast_timer: None,
        }
    }

    pub fn is_searching(&self) -> bool {
        self.searching.load(Ordering::SeqCst)
    }
}
