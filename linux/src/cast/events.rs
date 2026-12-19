//! What the cast worker threads report, and starting and stopping the cast in the background.

use super::*;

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

/// What the TV reported, with the session it belongs to.
#[derive(Debug, Clone, PartialEq)]
pub enum Tv {
    State(TransportState),
    Position(Option<f64>, Option<f64>),
    Loaded,
    Error(CommandKind),
    SubtitleUnavailable,
    NoConnection,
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

/// Controller of the running session, filled by the worker once connected.
pub type ControllerSlot = Arc<Mutex<Option<Arc<CastController>>>>;

pub(super) fn take_controller(slot: &ControllerSlot) -> Option<Arc<CastController>> {
    lock(slot).take()
}

pub fn controller_of(slot: &ControllerSlot) -> Option<Arc<CastController>> {
    lock(slot).clone()
}

/// Forwards the controller's events to the main loop.
pub(super) struct Relay {
    id: u64,
    events: Arc<Events>,
}

impl Relay {
    fn send(&self, event: Tv) {
        self.events.push(CastEvent::Tv { id: self.id, event });
    }
}

impl CastListener for Relay {
    fn state(&self, state: TransportState) {
        log::debug!("cast: TV state {state:?}");
        self.send(Tv::State(state));
    }
    fn position(&self, track_time: Option<f64>, duration: Option<f64>) {
        self.send(Tv::Position(track_time, duration));
    }
    fn loaded(&self) {
        log::info!("cast: the TV is playing the item");
        self.send(Tv::Loaded);
    }
    fn error(&self, kind: CommandKind, error: DlnaError) {
        log::warn!("cast: TV command {kind:?} failed: {error}");
        self.send(Tv::Error(kind));
    }
    fn subtitle_unavailable(&self, reason: String) {
        log::warn!("cast: subtitle unavailable: {reason}");
        self.send(Tv::SubtitleUnavailable);
    }
    fn no_connection(&self) {
        log::warn!("cast: the TV made no request to the server");
        self.send(Tv::NoConnection);
    }
}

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

/// Serializes the casts of one session: one runs at a time, and a request that comes while another
/// is under way (or while the controller is still connecting) replaces the one waiting, so the
/// latest choice of tracks wins and the TV is never loaded out of order.
#[derive(Default)]
pub struct Recasts {
    inner: Mutex<RecastsInner>,
}

#[derive(Default)]
pub(super) struct RecastsInner {
    pending: Option<CastJob>,
    running: bool,
}

impl Recasts {
    pub fn new() -> Arc<Recasts> {
        Arc::new(Recasts::default())
    }

    fn lock(&self) -> MutexGuard<'_, RecastsInner> {
        lock(&self.inner)
    }

    /// Casts the file again with the choices of `job` (another audio or subtitle track).
    pub fn request(self: &Arc<Self>, job: CastJob) {
        let mut inner = self.lock();
        let connected = controller_of(&job.slot).is_some();
        inner.pending = Some(job);
        if inner.running || !connected {
            // Running: it takes this one when it is done. Connecting: the start takes it.
            return;
        }
        inner.running = true;
        drop(inner);
        let me = Arc::clone(self);
        if let Err(e) = std::thread::Builder::new()
            .name("lanterna-cast".into())
            .spawn(move || me.drain())
        {
            log::warn!("cast: cannot start the worker: {e}");
            let mut inner = self.lock();
            inner.running = false;
            if let Some(job) = inner.pending.take() {
                job.fail(Failure::Other);
            }
        }
    }

    /// The start is about to cast: takes the request that came meanwhile, if any, and marks a cast as running.
    fn begin(&self) -> Option<CastJob> {
        let mut inner = self.lock();
        inner.running = true;
        inner.pending.take()
    }

    /// Casts the waiting requests, one after the other, until none is left.
    fn drain(&self) {
        loop {
            let job = {
                let mut inner = self.lock();
                match inner.pending.take() {
                    Some(job) if !job.cancelled() => job,
                    _ => {
                        inner.pending = None;
                        inner.running = false;
                        return;
                    }
                }
            };
            let Some(controller) = controller_of(&job.slot) else {
                self.lock().running = false;
                return;
            };
            cast_current(&job, &controller);
        }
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
    config.on_ffmpeg = Some(FfmpegObserver(Arc::new(|info| {
        // The transcoder logs the command line itself at INFO.
        log::debug!(
            "cast: ffmpeg ({:?}) from {:.2} s: {}",
            info.pipeline,
            info.start,
            info.command_line
        );
    })));
    let listener = Arc::new(Relay {
        id: job.id,
        events: Arc::clone(&job.events),
    });
    let controller =
        match CastController::connect(Renderer::new(job.device.info.clone()), config, listener) {
            Ok(c) => Arc::new(c),
            Err(e) => {
                log::warn!("cast: cannot connect to {}: {e}", job.device.name);
                if job.cancelled() {
                    return;
                }
                return job.fail(job.failure_of(&e));
            }
        };
    *lock(&job.slot) = Some(Arc::clone(&controller));
    if job.cancelled() {
        take_controller(&job.slot);
        controller.disconnect();
        return;
    }
    // A track change made while connecting counts: its choices are the latest.
    match recasts.begin() {
        Some(newer) => cast_current(&newer, &controller),
        None => cast_current(job, &controller),
    }
    recasts.drain();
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
    match controller.cast(&media, source, &prefs) {
        Ok(plan) => {
            log::info!(
                "cast: plan {:?}, video {:?}, audio {:?}, subtitles {:?}, reasons {:?}",
                plan.mode,
                plan.video,
                plan.audio,
                plan.subtitles,
                plan.reasons
            );
            if job.cancelled() {
                // Stopped while the TV was loading: do not leave it playing.
                let _ = controller.stop();
                return;
            }
            // Before anything slow: the TV may already be reporting that it plays.
            job.push(CastEvent::Started {
                id: job.id,
                reasons: plan.reasons,
            });
            if let Ok(volume) = controller.session().renderer().volume() {
                job.push(CastEvent::Volume { id: job.id, volume });
            }
        }
        Err(e) => {
            log::warn!("cast: cannot cast the file: {e}");
            if !job.cancelled() {
                job.fail(job.failure_of(&e));
            }
        }
    }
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
    let ticket = StopTicket::new();
    // If the thread cannot start, the controller must not be dropped here (on the main thread, where
    // closing it could block): this extra reference keeps it alive for good, a small leak in a case
    // that only happens when the process is out of threads.
    let keep = controller.clone();
    let spawned = std::thread::Builder::new()
        .name("lanterna-cast-stop".into())
        .spawn(move || {
            let _ticket = ticket;
            let position = controller.as_ref().and_then(|c| c.stop());
            if report {
                events.push(CastEvent::Stopped { id, position });
            }
            if let Some(c) = controller {
                c.disconnect();
            }
        });
    if let Err(e) = spawned {
        log::warn!("cast: cannot start the stop thread: {e}");
        std::mem::forget(keep);
    }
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
    let (tx, rx) = channel();
    let ticket = StopTicket::new();
    // Not dropped on this thread if the worker cannot start (see `stop_in_background`).
    let keep = Arc::clone(&controller);
    let spawned = std::thread::Builder::new()
        .name("lanterna-cast-stop".into())
        .spawn(move || {
            let _ticket = ticket;
            controller.disconnect();
            let _ = tx.send(());
        });
    match spawned {
        Ok(_) => {
            let _ = rx.recv_timeout(limit);
        }
        Err(e) => {
            log::warn!("cast: cannot start the stop thread: {e}");
            std::mem::forget(keep);
        }
    }
}

/// Removes the controller of a session from its slot, for the code that ends the session.
pub fn release_controller(slot: &ControllerSlot) -> Option<Arc<CastController>> {
    take_controller(slot)
}
