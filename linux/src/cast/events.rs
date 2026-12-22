//! What the cast worker threads report, and starting and stopping the cast in the background.

use super::*;
use lanterna_core::cast::jobs::{self, JobEvent, RecastJob, Relay};

// ---------------------------------------------------------------------------------------------
// Events from the worker threads to the main loop
// ---------------------------------------------------------------------------------------------

/// Why a start (or a re-cast) did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The file needs a conversion and there is no encoder for it.
    NoEncoder,
    /// The file needs a conversion and ffmpeg is not installed.
    NoFfmpeg,
    Other,
}

#[derive(Debug, Clone)]
pub enum CastEvent {
    /// A search finished: the TVs found and the updated list of remembered ones, to store in the settings.
    Devices(Vec<CastDevice>, Vec<KnownTv>),
    /// The TV was told to load the file (also after a re-cast).
    Started {
        id: u64,
        reasons: Vec<Reason>,
    },
    /// The TV's volume, read after the load went out.
    Volume {
        id: u64,
        volume: u8,
    },
    Failed {
        id: u64,
        failure: Failure,
    },
    Tv {
        id: u64,
        event: Tv,
    },
    /// The stop requested by the user went out; `position` is where the TV was.
    Stopped {
        id: u64,
        position: Option<f64>,
    },
}

/// True when `new` is a TV position that makes the queued position `last` of the same session out of date.
pub fn replaces_position(new: &CastEvent, last: &CastEvent) -> bool {
    matches!((new, last), (CastEvent::Tv { id: a, event: Tv::Position(..) }, CastEvent::Tv { id: b, event: Tv::Position(..) }) if a == b)
}

pub(super) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The queue between the worker threads and the GLib main loop: events are kept in order (only the
/// newest position of a session is kept) and the main loop is woken once for a burst.
#[derive(Default)]
pub struct Events {
    queue: Mutex<VecDeque<CastEvent>>,
    /// A wake-up is already on its way to the main loop.
    pending: AtomicBool,
}

pub(super) type Sink = std::rc::Rc<dyn Fn(CastEvent)>;

thread_local! {
    /// What the main thread does with an event.
    pub(crate) static SINK: std::cell::RefCell<Option<Sink>> = const { std::cell::RefCell::new(None) };
}

/// Sets what the main thread does with the events (call on the main thread, once).
pub fn set_sink(handler: impl Fn(CastEvent) + 'static) {
    SINK.with(|s| *s.borrow_mut() = Some(std::rc::Rc::new(handler)));
}

impl Events {
    pub fn new() -> Arc<Events> {
        Arc::new(Events::default())
    }

    /// Queues an event from any thread; the sink runs on the main loop, never inside this call.
    pub fn push(self: &Arc<Self>, event: CastEvent) {
        {
            let mut queue = lock(&self.queue);
            match queue.back_mut() {
                Some(last) if replaces_position(&event, last) => *last = event,
                _ => queue.push_back(event),
            }
        }
        if !self.pending.swap(true, Ordering::SeqCst) {
            let me = Arc::clone(self);
            glib::idle_add_once(move || me.deliver());
        }
    }

    fn deliver(&self) {
        self.pending.store(false, Ordering::SeqCst);
        // Without a sink yet the events stay queued: the next push delivers them too.
        let Some(sink) = SINK.with(|s| s.borrow().clone()) else {
            return;
        };
        let events: Vec<CastEvent> = lock(&self.queue).drain(..).collect();
        for event in events {
            sink(event);
        }
    }
}

pub use lanterna_core::cast::jobs::{ControllerSlot, controller_of, take_controller};

/// What a failed cast means to the user. Without ffmpeg a missing encoder is the real reason.
pub(super) fn failure_of(error: &CastError, ffmpeg_missing: bool) -> Failure {
    match error {
        CastError::NoEncoder if ffmpeg_missing => Failure::NoFfmpeg,
        CastError::NoEncoder => Failure::NoEncoder,
        _ => Failure::Other,
    }
}

/// Everything a worker needs to start (or restart) the cast of the current file.
pub struct CastJob {
    pub id: u64,
    pub device: CastDevice,
    /// The ffmpeg to use; `None` when none is installed.
    pub ffmpeg: Option<PathBuf>,
    pub encoders: Arc<OnceLock<EncoderCaps>>,
    pub burn_filter: Arc<OnceLock<bool>>,
    pub player: Option<Arc<Player>>,
    pub path: PathBuf,
    pub title: String,
    pub start_at: f64,
    pub prefs: CastPrefs,
    pub events: Arc<Events>,
    pub slot: ControllerSlot,
    pub cancel: Arc<AtomicBool>,
    /// The listener the TV and the phone remote share: the first to need it opens it and the last
    /// to leave closes it.
    pub lan: Arc<lanterna_core::cast::http::LanHttp>,
}

impl CastJob {
    fn push(&self, event: CastEvent) {
        self.events.push(event);
    }

    fn fail(&self, failure: Failure) {
        self.push(CastEvent::Failed {
            id: self.id,
            failure,
        });
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    fn failure_of(&self, error: &CastError) -> Failure {
        failure_of(error, self.ffmpeg.is_none())
    }
}

impl RecastJob for CastJob {
    type Controller = CastController;

    fn cancelled(&self) -> bool {
        CastJob::cancelled(self)
    }

    fn slot(&self) -> &ControllerSlot {
        &self.slot
    }

    fn cast(&self, controller: &CastController) {
        cast_current(self, controller);
    }

    fn spawn_failed(&self) {
        self.fail(Failure::Other);
    }
}

/// The re-casts of a session: one runs at a time and the latest request wins.
pub type Recasts = jobs::Recasts<CastJob>;

/// Runs a start on a worker thread: encoders, controller, then the cast of the file.
pub fn spawn_start(job: CastJob, recasts: Arc<Recasts>) {
    let events = Arc::clone(&job.events);
    let id = job.id;
    let spawned = std::thread::Builder::new()
        .name("lanterna-cast".into())
        .spawn(move || run_start(&job, &recasts));
    if let Err(e) = spawned {
        log::warn!("cast: cannot start the worker: {e}");
        events.push(CastEvent::Failed {
            id,
            failure: Failure::Other,
        });
    }
}

/// Whether this ffmpeg lists the `subtitles` filter in `-filters`.
pub(super) fn has_subtitles_filter(ffmpeg: &Path) -> bool {
    std::process::Command::new(ffmpeg)
        .args(["-hide_banner", "-filters"])
        .stdin(std::process::Stdio::null())
        .output()
        .is_ok_and(|out| {
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .any(|l| l.split_whitespace().nth(1) == Some("subtitles"))
        })
}

pub(super) fn run_start(job: &CastJob, recasts: &Recasts) {
    if job.cancelled() {
        return;
    }
    let ffmpeg = job
        .ffmpeg
        .clone()
        .unwrap_or_else(|| PathBuf::from("ffmpeg"));
    let encoders = *job.encoders.get_or_init(|| match &job.ffmpeg {
        Some(path) => EncoderCaps::probe(path),
        None => EncoderCaps::default(),
    });
    let burn = *job
        .burn_filter
        .get_or_init(|| job.ffmpeg.as_deref().is_some_and(has_subtitles_filter));
    log::info!(
        "cast: ffmpeg {:?}, subtitles filter {burn}, encoders {:?}",
        job.ffmpeg.as_deref().map(Path::display),
        encoders
    );
    let mut config = ControllerConfig::new(ffmpeg);
    config.encoders = encoders;
    // A connect that waits for the shared TV listener gives up as soon as this cast is dropped.
    config.cancel = Some(Arc::clone(&job.cancel));
    config.on_ffmpeg = Some(FfmpegObserver(Arc::new(|info| {
        // The transcoder logs the command line itself at INFO.
        log::debug!(
            "cast: ffmpeg ({:?}) from {:.2} s: {}",
            info.pipeline,
            info.start,
            info.command_line
        );
    })));
    let (id, events) = (job.id, Arc::clone(&job.events));
    let listener = Arc::new(Relay(move |event| events.push(CastEvent::Tv { id, event })));
    let controller = match CastController::connect_on(
        Renderer::new(job.device.info.clone()),
        config,
        listener,
        Some(&job.lan),
    ) {
        Ok(c) => Arc::new(c),
        Err(e) => {
            log::warn!("cast: cannot connect to {}: {e}", job.device.name);
            if job.cancelled() {
                return;
            }
            return job.fail(job.failure_of(&e));
        }
    };
    recasts.run_connected(job, controller);
}

pub(super) fn cast_current(job: &CastJob, controller: &CastController) {
    if job.cancelled() {
        return;
    }
    let Some(player) = &job.player else {
        return job.fail(Failure::Other);
    };
    let media = match player.cast_media() {
        Ok(m) => m,
        Err(e) => {
            log::warn!("cast: cannot describe the file: {e}");
            return job.fail(Failure::Other);
        }
    };
    let source = CastSource {
        path: job.path.clone(),
        title: job.title.clone(),
        cover: None,
        start_at: job.start_at,
    };
    // Printing subtitles into the video needs the `subtitles` filter (libass): without it the plain
    // conversion is used, as when no encoder exists.
    let mut prefs = job.prefs.clone();
    if !job.burn_filter.get().copied().unwrap_or(true) {
        prefs.keep_sub_style = false;
    }
    jobs::load_current(
        controller,
        &media,
        source,
        &prefs,
        || job.cancelled(),
        &mut |event| match event {
            JobEvent::Started { reasons } => job.push(CastEvent::Started {
                id: job.id,
                reasons,
            }),
            JobEvent::Volume(volume) => job.push(CastEvent::Volume { id: job.id, volume }),
            JobEvent::Failed(e) => job.fail(job.failure_of(&e)),
        },
    );
}

/// Stops the TV and closes the controller on a worker thread. With `report`, tells the main loop
/// where the TV was as soon as the stop went out.
pub fn stop_in_background(
    controller: Option<Arc<CastController>>,
    events: &Arc<Events>,
    id: u64,
    report: bool,
) {
    let events = Arc::clone(events);
    jobs::stop_in_background(controller, StopTicket::new(), move |position| {
        if report {
            events.push(CastEvent::Stopped { id, position });
        }
    });
}

/// Stops being counted as a stop in flight when dropped.
pub(super) struct StopTicket;

/// Stops started by `stop_in_background` that have not finished.
pub(super) static STOPS_IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

impl StopTicket {
    fn new() -> StopTicket {
        STOPS_IN_FLIGHT.fetch_add(1, Ordering::SeqCst);
        StopTicket
    }
}

impl Drop for StopTicket {
    fn drop(&mut self) {
        STOPS_IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Waits at most `limit` for the stops already under way (an earlier stop by the user): for exit.
pub fn wait_for_stops(limit: Duration) {
    let end = Instant::now() + limit;
    while STOPS_IN_FLIGHT.load(Ordering::SeqCst) > 0 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Closes the controller (which stops the TV, within 3 s) and waits at most `limit`: for exit.
pub fn disconnect_within(controller: Arc<CastController>, limit: Duration) {
    jobs::disconnect_within(controller, limit, StopTicket::new);
}

/// Removes the controller of a session from its slot, for the code that ends the session.
pub fn release_controller(slot: &ControllerSlot) -> Option<Arc<CastController>> {
    take_controller(slot)
}
