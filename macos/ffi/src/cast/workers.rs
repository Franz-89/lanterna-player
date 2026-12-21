//! Worker threads: the start-up flow, the controller listener and the re-cast bookkeeping.

use super::*;
use lc::cast::jobs::{JobEvent, RecastJob, Relay};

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

pub(super) use lc::cast::jobs::{ControllerSlot, controller_of, take_controller};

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
        self.shared.on_event(CastEvent::Failed {
            id: self.id,
            failure,
        });
    }

    pub(super) fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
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
pub(super) type Recasts = jobs::Recasts<CastJob>;

/// Runs a start on a worker thread: encoders, controller, then the cast of the file.
pub(super) fn spawn_start(job: CastJob, recasts: Arc<Recasts>) {
    let shared = Arc::clone(&job.shared);
    let id = job.id;
    let spawned = std::thread::Builder::new()
        .name("lanterna-cast".into())
        .spawn(move || run_start(&job, &recasts));
    if let Err(e) = spawned {
        log::warn!("cast: cannot start the worker: {e}");
        shared.on_event(CastEvent::Failed {
            id,
            failure: Failure::Other,
        });
    }
}

pub(super) fn run_start(job: &CastJob, recasts: &Recasts) {
    if job.cancelled() {
        return;
    }
    let encoders = *job.encoders.get_or_init(|| EncoderCaps::probe(&job.ffmpeg));
    let mut config = ControllerConfig::new(job.ffmpeg.clone());
    config.encoders = encoders;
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
    let (id, shared) = (job.id, Arc::clone(&job.shared));
    let listener = Arc::new(Relay(move |event| {
        shared.on_event(CastEvent::Tv { id, event })
    }));
    // The TV and the phone remote share one listener: either may start or stop without closing the other.
    let controller = match CastController::connect_on(
        Renderer::new(job.device.info.clone()),
        config,
        listener,
        Some(crate::phone_remote::lan()),
    ) {
        Ok(c) => Arc::new(c),
        Err(e) => {
            log::warn!("cast: cannot connect to {}: {e}", job.device.name);
            if job.cancelled() {
                return;
            }
            return job.fail(failure_of(&e));
        }
    };
    recasts.run_connected(job, controller);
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
    let source = CastSource {
        path: job.path.clone(),
        title: job.title.clone(),
        cover: None,
        start_at: job.start_at,
    };
    jobs::load_current(
        controller,
        &media,
        source,
        &job.prefs,
        || job.cancelled(),
        &mut |event| match event {
            JobEvent::Started { reasons } => job.shared.on_event(CastEvent::Started {
                id: job.id,
                reasons,
            }),
            JobEvent::Volume(volume) => job
                .shared
                .on_event(CastEvent::Volume { id: job.id, volume }),
            JobEvent::Failed(e) => job.fail(failure_of(&e)),
        },
    );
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
