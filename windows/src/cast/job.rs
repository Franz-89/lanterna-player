//! The start and stop jobs that run on worker threads and report to the UI thread.

use super::firewall::{self};
use super::firewall_step::firewall_step;
use super::firewall_step::allow_outcome;
use super::firewall_step::FirewallStep;
use super::discovery::CastDevice;
use super::firewall_step::AllowOutcome;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use lanterna_core::Player;
use lanterna_core::cast::dlna::{CommandKind, DlnaError};
use lanterna_core::cast::{CastController, CastError, CastListener, CastPrefs, CastSource, ControllerConfig, EncoderCaps, FfmpegObserver, local_ip_towards, Reason, Renderer, TransportState};
use lanterna_core::settings::KnownTv;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, w};
use crate::dialogs::{self, Buttons};
use crate::platform::util::wide;
use crate::strings::{self, Key};
use crate::video::engine::{CoreEvent, Events};

/// Why a start (or a re-cast) did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The user declined the Windows prompt for the firewall rule.
    FirewallDeclined,
    FirewallError,
    /// The network is public (the user was told); also the user closing the explanation dialog.
    NotStarted,
    NoEncoder,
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
    /// A search finished.
    /// The TVs found and the updated list of remembered ones, to store in the settings.
    Devices(Vec<CastDevice>, Vec<KnownTv>),
    /// The TV was told to load the file (also after a re-cast); `volume` is the TV's volume when it said.
    Started { id: u64, reasons: Vec<Reason> },
    /// The TV's volume, read after the load went out.
    Volume { id: u64, volume: u8 },
    Failed { id: u64, failure: Failure },
    Tv { id: u64, event: Tv },
    /// The stop requested by the user went out; `position` is where the TV was.
    Stopped { id: u64, position: Option<f64> },
}

/// True when `new` is a TV position that makes the queued position `last` of the same session out of date.
pub fn replaces_position(new: &CastEvent, last: &CastEvent) -> bool {
    matches!((new, last), (CastEvent::Tv { id: a, event: Tv::Position(..) }, CastEvent::Tv { id: b, event: Tv::Position(..) }) if a == b)
}

/// Controller of the running session, filled by the worker once connected.
pub type ControllerSlot = Arc<Mutex<Option<Arc<CastController>>>>;

fn take_controller(slot: &ControllerSlot) -> Option<Arc<CastController>> {
    slot.lock().unwrap_or_else(|e| e.into_inner()).take()
}

pub fn controller_of(slot: &ControllerSlot) -> Option<Arc<CastController>> {
    slot.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Forwards the controller's events to the UI queue.
struct Relay {
    id: u64,
    events: Arc<Events>,
}

impl Relay {
    fn send(&self, event: Tv) {
        self.events.push(CoreEvent::Cast(CastEvent::Tv { id: self.id, event }));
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

fn failure_of(error: &CastError) -> Failure {
    match error {
        CastError::NoEncoder => Failure::NoEncoder,
        _ => Failure::Other,
    }
}

/// Everything a worker needs to start (or restart) the cast of the current file.
pub struct CastJob {
    pub id: u64,
    pub device: CastDevice,
    /// Handle of the main window (a message box parent), as an integer so the job stays `Send`.
    pub owner: isize,
    pub exe: PathBuf,
    pub ffmpeg: PathBuf,
    pub encoders: Arc<OnceLock<EncoderCaps>>,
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
        self.events.push(CoreEvent::Cast(event));
    }

    fn fail(&self, failure: Failure) {
        self.push(CastEvent::Failed { id: self.id, failure });
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
}

/// Opens the network settings page of Windows.
fn open_network_settings() {
    let uri = wide("ms-settings:network-status");
    // SAFETY: NUL-terminated string outliving the call.
    unsafe {
        ShellExecuteW(None, w!("open"), PCWSTR(uri.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

/// Runs a start on a worker thread: firewall, encoders, controller, then the cast of the file.
pub fn spawn_start(job: CastJob, recasts: Arc<Recasts>) {
    let events = Arc::clone(&job.events);
    let id = job.id;
    let spawned = std::thread::Builder::new().name("lanterna-cast".into()).spawn(move || run_start(&job, &recasts));
    if let Err(e) = spawned {
        log::warn!("cast: cannot start the worker: {e}");
        events.push(CoreEvent::Cast(CastEvent::Failed { id, failure: Failure::Other }));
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
struct RecastsInner {
    pending: Option<CastJob>,
    running: bool,
}

impl Recasts {
    pub fn new() -> Arc<Recasts> {
        Arc::new(Recasts::default())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, RecastsInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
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

fn run_start(job: &CastJob, recasts: &Recasts) {
    let local_ip = local_ip_towards(job.device.ip).ok();
    let status = firewall::status(&job.exe, local_ip);
    log::info!("cast: firewall towards {} (from {local_ip:?}): {status:?}", job.device.name);
    match firewall_step(&status) {
        FirewallStep::Proceed => {}
        FirewallStep::AskThenAllow => {
            let owner = HWND(job.owner as *mut _);
            let agreed = dialogs::ask(owner, strings::text(Key::CastFirewallExplain), Buttons::OkCancel);
            // The cast may have been stopped while the dialog was open: no UAC prompt for it then.
            if job.cancelled() {
                return;
            }
            if !agreed {
                return job.fail(Failure::NotStarted);
            }
            let result = firewall::request_allow(&job.exe);
            if let Err(e) = &result {
                log::warn!("cast: cannot add the firewall rule: {e}");
            }
            if job.cancelled() {
                return;
            }
            match allow_outcome(&result) {
                AllowOutcome::Proceed => log::info!("cast: firewall rule added"),
                AllowOutcome::Declined => return job.fail(Failure::FirewallDeclined),
                AllowOutcome::Failed => return job.fail(Failure::FirewallError),
            }
        }
        FirewallStep::WarnPublic => {
            let open = dialogs::ask(HWND(job.owner as *mut _), strings::text(Key::CastPublicNetwork), Buttons::YesNo);
            if job.cancelled() {
                return;
            }
            if open {
                open_network_settings();
            }
            return job.fail(Failure::NotStarted);
        }
    }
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
    let listener = Arc::new(Relay { id: job.id, events: Arc::clone(&job.events) });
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

fn cast_current(job: &CastJob, controller: &CastController) {
    if job.cancelled() {
        return;
    }
    let Some(player) = &job.player else { return job.fail(Failure::Other) };
    let media = match player.cast_media() {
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
            job.push(CastEvent::Started { id: job.id, reasons: plan.reasons });
            if let Ok(volume) = controller.session().renderer().volume() {
                job.push(CastEvent::Volume { id: job.id, volume });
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

/// Stops the TV and closes the controller on a worker thread. With `report`, tells the UI where
/// the TV was as soon as the stop went out.
pub fn stop_in_background(controller: Option<Arc<CastController>>, events: &Arc<Events>, id: u64, report: bool) {
    let events = Arc::clone(events);
    let ticket = StopTicket::new();
    // If the thread cannot start, the controller must not be dropped here (on the UI thread, where
    // closing it could block): this extra reference keeps it alive for good, a small leak in a case
    // that only happens when the process is out of threads.
    let keep = controller.clone();
    let spawned = std::thread::Builder::new().name("lanterna-cast-stop".into()).spawn(move || {
        let _ticket = ticket;
        let position = controller.as_ref().and_then(|c| c.stop());
        if report {
            events.push(CoreEvent::Cast(CastEvent::Stopped { id, position }));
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
struct StopTicket;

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

/// Stops started by `stop_in_background` that have not finished.
static STOPS_IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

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
    let spawned = std::thread::Builder::new().name("lanterna-cast-stop".into()).spawn(move || {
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
