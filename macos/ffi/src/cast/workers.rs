//! Worker threads: the start-up flow, the controller listener and the re-cast bookkeeping.

use super::*;

/// Why a start (or a re-cast) did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Failure {
    NoEncoder,
    Other,
}

/// Events from the worker threads.
#[derive(Debug, Clone)]
pub(super) enum CastEvent {
    /// A search finished: the TVs found and the updated list of remembered ones.
    Devices(Vec<CastDevice>, Vec<CoreKnownTv>),
    /// The TV was told to load the file (also after a re-cast).
    Started { id: u64, reasons: Vec<Reason> },
    /// The TV's volume, read after the load went out.
    Volume { id: u64, volume: u8 },
    Failed { id: u64, failure: Failure },
    Tv { id: u64, event: Tv },
    /// The stop requested by the user went out; `position` is where the TV was.
    Stopped { id: u64, position: Option<f64> },
}

/// Controller of the running session, filled by the worker once connected.
pub(super) type ControllerSlot = Arc<Mutex<Option<Arc<CastController>>>>;

pub(super) fn take_controller(slot: &ControllerSlot) -> Option<Arc<CastController>> {
    slot.lock().unwrap_or_else(|e| e.into_inner()).take()
}

pub(super) fn controller_of(slot: &ControllerSlot) -> Option<Arc<CastController>> {
    slot.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Forwards the controller's events to the coordinator.
pub(super) struct Relay {
    pub(super) id: u64,
    pub(super) shared: Arc<Shared>,
}

impl Relay {
    pub(super) fn send(&self, event: Tv) {
        self.shared.on_event(CastEvent::Tv { id: self.id, event });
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

pub(super) fn failure_of(error: &CastError) -> Failure {
    match error {
        CastError::NoEncoder => Failure::NoEncoder,
        _ => Failure::Other,
    }
}

/// Everything a worker needs to start (or restart) the cast of the current file.
pub(super) struct CastJob {
    pub(super) id: u64,
    pub(super) device: CastDevice,
    pub(super) ffmpeg: PathBuf,
    pub(super) encoders: Arc<OnceLock<EncoderCaps>>,
    pub(super) player: Arc<lc::Player>,
    pub(super) path: PathBuf,
    pub(super) title: String,
    pub(super) start_at: f64,
    pub(super) prefs: CastPrefs,
    pub(super) shared: Arc<Shared>,
    pub(super) slot: ControllerSlot,
    pub(super) cancel: Arc<AtomicBool>,
}

impl CastJob {
    pub(super) fn fail(&self, failure: Failure) {
        self.shared.on_event(CastEvent::Failed { id: self.id, failure });
    }

    pub(super) fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
}

/// Serializes the casts of one session: one runs at a time, and a request that comes while another is
/// under way (or while the controller is still connecting) replaces the one waiting, so the latest
/// choice of tracks wins and the TV is never loaded out of order.
#[derive(Default)]
pub(super) struct Recasts {
    pub(super) inner: Mutex<RecastsInner>,
}

#[derive(Default)]
pub(super) struct RecastsInner {
    pub(super) pending: Option<CastJob>,
    pub(super) running: bool,
}

impl Recasts {
    pub(super) fn lock(&self) -> std::sync::MutexGuard<'_, RecastsInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Casts the file again with the choices of `job` (another audio or subtitle track).
    pub(super) fn request(self: &Arc<Self>, job: CastJob) {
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
        if let Err(e) = std::thread::Builder::new().name("lanterna-cast".into()).spawn(move || me.drain()) {
            log::warn!("cast: cannot start the worker: {e}");
            let mut inner = self.lock();
            inner.running = false;
            if let Some(job) = inner.pending.take() {
                job.fail(Failure::Other);
            }
        }
    }

    /// The start is about to cast: takes the request that came meanwhile, if any, and marks a cast as running.
    pub(super) fn begin(&self) -> Option<CastJob> {
        let mut inner = self.lock();
        inner.running = true;
        inner.pending.take()
    }

    /// Casts the waiting requests, one after the other, until none is left.
    pub(super) fn drain(&self) {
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

/// Runs a start on a worker thread: encoders, controller, then the cast of the file.
pub(super) fn spawn_start(job: CastJob, recasts: Arc<Recasts>) {
    let shared = Arc::clone(&job.shared);
    let id = job.id;
    let spawned = std::thread::Builder::new().name("lanterna-cast".into()).spawn(move || run_start(&job, &recasts));
    if let Err(e) = spawned {
        log::warn!("cast: cannot start the worker: {e}");
        shared.on_event(CastEvent::Failed { id, failure: Failure::Other });
    }
}

pub(super) fn run_start(job: &CastJob, recasts: &Recasts) {
    if job.cancelled() {
        return;
    }
    let encoders = *job.encoders.get_or_init(|| EncoderCaps::probe(&job.ffmpeg));
    let mut config = ControllerConfig::new(job.ffmpeg.clone());
    config.encoders = encoders;
    config.on_ffmpeg = Some(FfmpegObserver(Arc::new(|info| {
        // The transcoder logs the command line itself at INFO.
        log::debug!("cast: ffmpeg ({:?}) from {:.2} s: {}", info.pipeline, info.start, info.command_line);
    })));
    let listener = Arc::new(Relay { id: job.id, shared: Arc::clone(&job.shared) });
    let controller = match CastController::connect(Renderer::new(job.device.info.clone()), config, listener) {
        Ok(c) => Arc::new(c),
        Err(e) => {
            log::warn!("cast: cannot connect to {}: {e}", job.device.name);
            if job.cancelled() {
                return;
            }
            return job.fail(failure_of(&e));
        }
    };
    *job.slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&controller));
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
    let media = match job.player.cast_media() {
        Ok(m) => m,
        Err(e) => {
            log::warn!("cast: cannot describe the file: {e}");
            return job.fail(Failure::Other);
        }
    };
    let source = CastSource { path: job.path.clone(), title: job.title.clone(), cover: None, start_at: job.start_at };
    match controller.cast(&media, source, &job.prefs) {
        Ok(plan) => {
            log::info!("cast: plan {:?}, video {:?}, audio {:?}, subtitles {:?}, reasons {:?}", plan.mode, plan.video, plan.audio, plan.subtitles, plan.reasons);
            if job.cancelled() {
                // Stopped while the TV was loading: do not leave it playing.
                let _ = controller.stop();
                return;
            }
            // Before anything slow: the TV may already be reporting that it plays.
            job.shared.on_event(CastEvent::Started { id: job.id, reasons: plan.reasons });
            if let Ok(volume) = controller.session().renderer().volume() {
                job.shared.on_event(CastEvent::Volume { id: job.id, volume });
            }
        }
        Err(e) => {
            log::warn!("cast: cannot cast the file: {e}");
            if !job.cancelled() {
                job.fail(failure_of(&e));
            }
        }
    }
}

/// Stops being counted as a stop in flight when dropped.
pub(super) struct StopTicket(pub(super) Arc<std::sync::atomic::AtomicUsize>);

impl StopTicket {
    pub(super) fn new(counter: &Arc<std::sync::atomic::AtomicUsize>) -> StopTicket {
        counter.fetch_add(1, Ordering::SeqCst);
        StopTicket(Arc::clone(counter))
    }
}

impl Drop for StopTicket {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Clears the "searching" flag when dropped.
pub(super) struct SearchGuard(pub(super) Arc<AtomicBool>);

impl Drop for SearchGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

