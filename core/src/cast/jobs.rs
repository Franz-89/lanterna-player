//! The worker-thread pieces of casting that every app runs the same way: relaying what the TV
//! reports, publishing a connected controller, serialising re-casts so the latest track choice wins,
//! loading the current file (and stopping the TV when the cast was cancelled meanwhile), and closing
//! a controller with a bounded wait.
//!
//! The apps keep what is theirs: the preflight before connecting (Windows firewall, Linux missing
//! FFmpeg), the controller configuration, the events they push to their UI, and the counter of stops
//! in flight (handed in as a guard).

use super::{
    CastController, CastError, CastListener, CastMedia, CastPlan, CastPrefs, CastSource, Reason,
    TransportState,
    dlna::{CommandKind, DlnaError},
    machine::Tv,
};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// Controller of the running session, filled by the worker once connected.
pub type ControllerSlot<C = CastController> = Arc<Mutex<Option<Arc<C>>>>;

/// Removes the controller from the slot (the session is ending).
pub fn take_controller<C>(slot: &ControllerSlot<C>) -> Option<Arc<C>> {
    slot.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// The controller in the slot, if the worker has connected.
pub fn controller_of<C>(slot: &ControllerSlot<C>) -> Option<Arc<C>> {
    slot.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// What the jobs need from a controller. [`CastController`] is the real one; the tests use a fake.
pub trait CastTarget: Send + Sync + 'static {
    /// Tells the TV to load the file.
    fn cast(
        &self,
        media: &CastMedia,
        source: CastSource,
        prefs: &CastPrefs,
    ) -> Result<CastPlan, CastError>;
    /// Stops the TV; the position it was at, when known.
    fn stop(&self) -> Option<f64>;
    /// The TV's volume, when it says.
    fn volume(&self) -> Option<u8>;
    /// Closes the controller: the TV is stopped, and has answered (or taken too long) when this returns. The
    /// position it was at, when known.
    fn disconnect(&self) -> Option<f64>;
}

impl CastTarget for CastController {
    fn cast(
        &self,
        media: &CastMedia,
        source: CastSource,
        prefs: &CastPrefs,
    ) -> Result<CastPlan, CastError> {
        CastController::cast(self, media, source, prefs)
    }
    fn stop(&self) -> Option<f64> {
        CastController::stop(self)
    }
    fn volume(&self) -> Option<u8> {
        self.session().renderer().volume().ok()
    }
    fn disconnect(&self) -> Option<f64> {
        CastController::disconnect(self)
    }
}

/// Forwards the controller's events to `send`, which tags them with the session and queues them for
/// the UI. Logs what each event means.
pub struct Relay<F: Fn(Tv) + Send + Sync>(pub F);

impl<F: Fn(Tv) + Send + Sync> CastListener for Relay<F> {
    fn state(&self, state: TransportState) {
        log::debug!("cast: TV state {state:?}");
        (self.0)(Tv::State(state));
    }
    fn position(&self, track_time: Option<f64>, duration: Option<f64>) {
        (self.0)(Tv::Position(track_time, duration));
    }
    fn loaded(&self) {
        log::info!("cast: the TV is playing the item");
        (self.0)(Tv::Loaded);
    }
    fn error(&self, kind: CommandKind, error: DlnaError) {
        log::warn!("cast: TV command {kind:?} failed: {error}");
        (self.0)(Tv::Error(kind));
    }
    fn subtitle_unavailable(&self, reason: String) {
        log::warn!("cast: subtitle unavailable: {reason}");
        (self.0)(Tv::SubtitleUnavailable);
    }
    fn no_connection(&self) {
        log::warn!("cast: the TV made no request to the server");
        (self.0)(Tv::NoConnection);
    }
}

/// Where the TV starts when the local player is at `position` of `duration`. A file that has just
/// ended (near the end by the resume rules) starts from the beginning: a cast from its last seconds
/// would end at once. The three apps use this for the first cast of a file.
pub fn start_position(position: f64, duration: f64) -> f64 {
    if crate::ResumeRules::default().is_near_end(position, duration) {
        0.0
    } else {
        position
    }
}

/// What loading the current file tells the app.
#[derive(Debug)]
pub enum JobEvent {
    /// The TV was told to load the file.
    Started { reasons: Vec<Reason> },
    /// The TV's volume, read after the load went out.
    Volume(u8),
    /// The load failed (not reported when the cast was cancelled meanwhile).
    Failed(CastError),
}

/// Casts the file to the TV. When `cancelled` turns true while the TV is loading, the TV is stopped
/// and nothing is reported; otherwise `emit` gets [`JobEvent::Started`] (before anything slow: the TV
/// may already be reporting that it plays) and then the volume, or the failure.
pub fn load_current<C: CastTarget>(
    controller: &C,
    media: &CastMedia,
    source: CastSource,
    prefs: &CastPrefs,
    cancelled: impl Fn() -> bool,
    emit: &mut impl FnMut(JobEvent),
) {
    match controller.cast(media, source, prefs) {
        Ok(plan) => {
            log::info!(
                "cast: plan {:?}, video {:?}, audio {:?}, subtitles {:?}, reasons {:?}",
                plan.mode,
                plan.video,
                plan.audio,
                plan.subtitles,
                plan.reasons
            );
            if cancelled() {
                // Stopped while the TV was loading: do not leave it playing.
                let _ = controller.stop();
                return;
            }
            emit(JobEvent::Started {
                reasons: plan.reasons,
            });
            if let Some(volume) = controller.volume() {
                emit(JobEvent::Volume(volume));
            }
        }
        Err(e) => {
            log::warn!("cast: cannot cast the file: {e}");
            if !cancelled() {
                emit(JobEvent::Failed(e));
            }
        }
    }
}

/// A start or re-cast request that [`Recasts`] can queue.
pub trait RecastJob: Send + 'static {
    type Controller: CastTarget;
    /// The cast was stopped: the job must not run.
    fn cancelled(&self) -> bool;
    /// Where the session's controller is published.
    fn slot(&self) -> &ControllerSlot<Self::Controller>;
    /// Casts the file with this job's choices.
    fn cast(&self, controller: &Self::Controller);
    /// The worker thread could not start: tell the user the cast failed.
    fn spawn_failed(&self);
}

/// Serializes the casts of one session: one runs at a time, and a request that comes while another
/// is under way (or while the controller is still connecting) replaces the one waiting, so the
/// latest choice of tracks wins and the TV is never loaded out of order.
pub struct Recasts<J: RecastJob> {
    inner: Mutex<RecastsInner<J>>,
}

struct RecastsInner<J> {
    pending: Option<J>,
    running: bool,
}

impl<J: RecastJob> Default for Recasts<J> {
    fn default() -> Self {
        Recasts {
            inner: Mutex::new(RecastsInner {
                pending: None,
                running: false,
            }),
        }
    }
}

impl<J: RecastJob> Recasts<J> {
    pub fn new() -> Arc<Recasts<J>> {
        Arc::new(Recasts::default())
    }

    fn lock(&self) -> MutexGuard<'_, RecastsInner<J>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Casts the file again with the choices of `job` (another audio or subtitle track). False when the
    /// worker thread could not start.
    pub fn request(self: &Arc<Self>, job: J) -> bool {
        let mut inner = self.lock();
        let connected = controller_of(job.slot()).is_some();
        inner.pending = Some(job);
        if inner.running || !connected {
            // Running: it takes this one when it is done. Connecting: the start takes it.
            return true;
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
                job.spawn_failed();
            }
            return false;
        }
        true
    }

    /// Publishes the connected controller and marks a cast as running in one step, so a request
    /// cannot see a controller with nothing running and start a second worker beside the start.
    fn publish(&self, job: &J, controller: &Arc<J::Controller>) {
        let mut inner = self.lock();
        *job.slot().lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(controller));
        inner.running = true;
    }

    /// The start is about to cast: takes the request that came meanwhile, if any.
    fn begin(&self) -> Option<J> {
        self.lock().pending.take()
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
            let Some(controller) = controller_of(job.slot()) else {
                self.lock().running = false;
                return;
            };
            job.cast(&controller);
        }
    }

    /// The start has a connected controller: publishes it in the job's slot and casts. If the cast
    /// was stopped meanwhile the controller is closed instead. A re-cast requested while connecting
    /// wins over `job`: its choices are the latest. Then the queue is drained.
    pub fn run_connected(&self, job: &J, controller: Arc<J::Controller>) {
        self.publish(job, &controller);
        if job.cancelled() {
            take_controller(job.slot());
            {
                let mut inner = self.lock();
                inner.pending = None;
                inner.running = false;
            }
            controller.disconnect();
            return;
        }
        match self.begin() {
            Some(newer) => newer.cast(&controller),
            None => job.cast(&controller),
        }
        self.drain();
    }
}

/// Stops the TV and closes the controller on a worker thread. `on_stopped` gets the position the TV
/// was at once the TV has answered the stop, so whoever plays on here does not play over it; it is called
/// by reference and stays alive (with whatever event sink it holds) until the worker ends, after `ticket` is
/// released. `ticket` is dropped when the worker is done (the app counts stops in flight with it).
///
/// False when the worker could not start: nothing is stopped and `on_stopped` is never called.
pub fn stop_in_background<C: CastTarget>(
    controller: Option<Arc<C>>,
    ticket: impl Send + 'static,
    on_stopped: impl Fn(Option<f64>) + Send + 'static,
) -> bool {
    // If the thread cannot start, the controller must not be dropped here (on the UI thread, where
    // closing it could block): this extra reference keeps it alive for good, a small leak in a case
    // that only happens when the process is out of threads.
    let keep = controller.clone();
    let spawned = std::thread::Builder::new()
        .name("lanterna-cast-stop".into())
        .spawn(move || {
            let _ticket = ticket;
            on_stopped(controller.and_then(|c| c.disconnect()));
        });
    if let Err(e) = spawned {
        log::warn!("cast: cannot start the stop thread: {e}");
        std::mem::forget(keep);
        return false;
    }
    true
}

/// Closes the controller (which stops the TV, within 3 s) and waits at most `limit`: for exit.
/// `new_ticket` is called once, after the wait channel exists and before the worker starts; the
/// guard it returns is dropped when the close is done, even after the wait gave up.
pub fn disconnect_within<C: CastTarget, T: Send + 'static>(
    controller: Arc<C>,
    limit: Duration,
    new_ticket: impl FnOnce() -> T,
) {
    let (tx, rx) = channel();
    let ticket = new_ticket();
    // Not dropped on this thread if the worker cannot start (see `stop_in_background`).
    let keep = Arc::clone(&controller);
    let spawned = std::thread::Builder::new()
        .name("lanterna-cast-stop".into())
        .spawn(move || {
            let _ticket = ticket;
            let _ = controller.disconnect();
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

#[cfg(test)]
mod tests;
