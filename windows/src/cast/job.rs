//! The start and stop jobs that run on worker threads and report to the UI thread.

use super::discovery::CastDevice;
use super::firewall::{self};
use super::firewall_step::AllowOutcome;
use super::firewall_step::FirewallStep;
use super::firewall_step::allow_outcome;
use super::firewall_step::allowed_after_prompt;
use super::firewall_step::firewall_step;
use super::machine::Tv;
use crate::dialogs::{self, Buttons};
use crate::platform::util::wide;
use crate::strings::{self, Key};
use crate::video::engine::{CoreEvent, Events};
use lanterna_core::Player;
use lanterna_core::cast::jobs::{self, JobEvent, RecastJob, Relay};
use lanterna_core::cast::{
    CastController, CastError, CastPrefs, CastSource, ControllerConfig, EncoderCaps,
    FfmpegObserver, Reason, Renderer, local_ip_towards,
};
use lanterna_core::settings::KnownTv;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, w};

/// Maximum wait for a cast worker to stop and release its route.
pub(crate) const STOP_WAIT: Duration = Duration::from_millis(3200);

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

#[derive(Debug, Clone)]
pub enum CastEvent {
    /// A search finished.
    /// The TVs found and the updated list of remembered ones, to store in the settings.
    Devices(Vec<CastDevice>, Vec<KnownTv>),
    /// The TV was told to load the file (also after a re-cast); `volume` is the TV's volume when it said.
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

pub use lanterna_core::cast::jobs::{ControllerSlot, controller_of, take_controller};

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
    pub lan: Arc<lanterna_core::cast::http::LanHttp>,
}

impl CastJob {
    fn push(&self, event: CastEvent) {
        self.events.push(CoreEvent::Cast(event));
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

/// Opens the network settings page of Windows.
fn open_network_settings() {
    let uri = wide("ms-settings:network-status");
    // SAFETY: NUL-terminated string outliving the call.
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(uri.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Runs a start on a worker thread: firewall, encoders, controller, then the cast of the file.
pub fn spawn_start(job: CastJob, recasts: Arc<Recasts>) {
    let events = Arc::clone(&job.events);
    let id = job.id;
    let spawned = std::thread::Builder::new()
        .name("lanterna-cast".into())
        .spawn(move || run_start(&job, &recasts));
    if let Err(e) = spawned {
        log::warn!("cast: cannot start the worker: {e}");
        events.push(CoreEvent::Cast(CastEvent::Failed {
            id,
            failure: Failure::Other,
        }));
    }
}

fn run_start(job: &CastJob, recasts: &Recasts) {
    if job.cancelled() {
        return;
    }
    if let Err(failure) = firewall_access(
        job.owner,
        &job.exe,
        local_ip_towards(job.device.ip).ok(),
        &job.cancel,
        LanUse::Cast,
    ) {
        if !job.cancelled() {
            job.fail(failure);
        }
        return;
    }
    if job.cancelled() {
        return;
    }
    let encoders = *job.encoders.get_or_init(|| EncoderCaps::probe(&job.ffmpeg));
    // A previous cast can leave the window before its worker releases the shared route.
    wait_for_stops(STOP_WAIT);
    if job.cancelled() {
        return;
    }
    let mut config = ControllerConfig::new(job.ffmpeg.clone());
    config.encoders = encoders;
    // Stopping the cast ends the wait for a route that a previous cast still holds.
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
    let listener = Arc::new(Relay(move |event| {
        events.push(CoreEvent::Cast(CastEvent::Tv { id, event }))
    }));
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
            return job.fail(failure_of(&e));
        }
    };
    recasts.run_connected(job, controller);
}

pub(crate) enum LanUse {
    Cast,
    Phone,
}

/// Shared preflight for any feature opening routes on the LAN listener.
pub(crate) fn firewall_access(
    owner: isize,
    exe: &Path,
    local_ip: Option<IpAddr>,
    cancel: &Arc<AtomicBool>,
    purpose: LanUse,
) -> Result<(), Failure> {
    if cancel.load(Ordering::SeqCst) {
        return Err(Failure::NotStarted);
    }
    let status = if local_ip.is_some_and(|ip| ip.is_loopback()) {
        firewall::FirewallStatus::Allowed
    } else {
        firewall::status(exe, local_ip)
    };
    log::info!("LAN firewall for {local_ip:?}: {status:?}");
    let step = firewall_step(&status);
    let owner = HWND(owner as *mut _);
    let (explain, public) = match purpose {
        LanUse::Cast => (Key::CastFirewallExplain, Key::CastPublicNetwork),
        LanUse::Phone => (Key::RemoteExplain, Key::RemotePublicNetwork),
    };
    if step == FirewallStep::WarnPublic {
        if dialogs::ask_unless_stopped(owner, strings::text(public), Buttons::YesNo, cancel)
            && !cancel.load(Ordering::SeqCst)
        {
            open_network_settings();
        }
        return Err(Failure::NotStarted);
    }
    if (step == FirewallStep::AskThenAllow || matches!(purpose, LanUse::Phone))
        && !dialogs::ask_unless_stopped(owner, strings::text(explain), Buttons::OkCancel, cancel)
    {
        return Err(Failure::NotStarted);
    }
    if cancel.load(Ordering::SeqCst) {
        return Err(Failure::NotStarted);
    }
    if step == FirewallStep::AskThenAllow {
        let result = firewall::request_allow(exe, cancel);
        if let Err(e) = &result {
            log::warn!("cannot add the LAN firewall rule: {e}");
        }
        if cancel.load(Ordering::SeqCst) {
            return Err(Failure::NotStarted);
        }
        match allow_outcome(&result) {
            AllowOutcome::Proceed => {}
            AllowOutcome::Declined => return Err(Failure::FirewallDeclined),
            AllowOutcome::Failed => return Err(Failure::FirewallError),
        }
        let after = firewall::status(exe, local_ip);
        log::info!("LAN firewall rule added, status now {after:?}");
        if allowed_after_prompt(&after) == AllowOutcome::Failed {
            return Err(Failure::FirewallError);
        }
    }
    Ok(())
}

fn cast_current(job: &CastJob, controller: &CastController) {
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
    jobs::load_current(
        controller,
        &media,
        source,
        &job.prefs,
        || job.cancelled(),
        &mut |event| match event {
            JobEvent::Started { reasons } => job.push(CastEvent::Started {
                id: job.id,
                reasons,
            }),
            JobEvent::Volume(volume) => job.push(CastEvent::Volume { id: job.id, volume }),
            JobEvent::Failed(e) => job.fail(failure_of(&e)),
        },
    );
}

/// Stops the TV and closes the controller on a worker thread. With `report`, tells the UI where
/// the TV was as soon as the stop went out.
pub fn stop_in_background(
    controller: Option<Arc<CastController>>,
    events: &Arc<Events>,
    id: u64,
    report: bool,
) {
    let events = Arc::clone(events);
    jobs::stop_in_background(controller, StopTicket::new(), move |position| {
        if report {
            events.push(CoreEvent::Cast(CastEvent::Stopped { id, position }));
        }
    });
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
    jobs::disconnect_within(controller, limit, StopTicket::new);
}

/// Removes the controller of a session from its slot, for the code that ends the session.
pub fn release_controller(slot: &ControllerSlot) -> Option<Arc<CastController>> {
    take_controller(slot)
}
