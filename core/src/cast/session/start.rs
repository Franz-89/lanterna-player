//! Starting a cast on a worker thread: the app's own first step, the abilities of ffmpeg, the connection and
//! the load of the file.

use super::Stops;
use super::events::{CastEvent, Failure, Report, Sink};
use super::tools::CastTools;
use crate::cast::discovery::CastDevice;
use crate::cast::http::LanHttp;
use crate::cast::jobs::{ControllerSlot, JobEvent, RecastJob, Recasts, Relay, load_current};
use crate::cast::{
    CastController, CastMedia, CastPrefs, CastSource, ControllerConfig, FfmpegObserver, Renderer,
};
use crate::error::Result;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// What a cast needs of the player that waits here.
pub trait LocalPlayer: Send + Sync {
    /// The open file, as the casting table sees it.
    fn cast_media(&self) -> Result<CastMedia>;
    /// See [`Player::loaded_at`](crate::Player::loaded_at).
    fn loaded_at(&self) -> Option<Instant>;
    /// See [`Player::set_position_elsewhere`](crate::Player::set_position_elsewhere).
    fn set_position_elsewhere(&self, loaded_at: Instant, secs: f64);
    /// See [`Player::move_from_elsewhere`](crate::Player::move_from_elsewhere).
    fn move_from_elsewhere(&self, loaded_at: Instant, secs: f64);
    /// See [`Player::set_waiting`](crate::Player::set_waiting).
    fn set_waiting(&self, waiting: bool);
    /// See [`Player::ended_elsewhere`](crate::Player::ended_elsewhere).
    fn ended_elsewhere(&self, loaded_at: Instant);
    /// See [`Player::hand_over_next`](crate::Player::hand_over_next).
    fn hand_over_next(&self);
    /// See [`Player::is_handed_over`](crate::Player::is_handed_over).
    fn is_handed_over(&self) -> bool;
    /// See [`Player::end_hand_over`](crate::Player::end_hand_over).
    fn end_hand_over(&self);
    /// See [`Player::save_resume_now`](crate::Player::save_resume_now).
    fn save_resume_now(&self);
}

impl LocalPlayer for crate::Player {
    fn cast_media(&self) -> Result<CastMedia> {
        crate::Player::cast_media(self)
    }
    fn loaded_at(&self) -> Option<Instant> {
        crate::Player::loaded_at(self)
    }
    fn set_position_elsewhere(&self, loaded_at: Instant, secs: f64) {
        crate::Player::set_position_elsewhere(self, loaded_at, secs);
    }
    fn move_from_elsewhere(&self, loaded_at: Instant, secs: f64) {
        crate::Player::move_from_elsewhere(self, loaded_at, secs);
    }
    fn set_waiting(&self, waiting: bool) {
        crate::Player::set_waiting(self, waiting);
    }
    fn ended_elsewhere(&self, loaded_at: Instant) {
        crate::Player::ended_elsewhere(self, loaded_at);
    }
    fn hand_over_next(&self) {
        crate::Player::hand_over_next(self);
    }
    fn is_handed_over(&self) -> bool {
        crate::Player::is_handed_over(self)
    }
    fn end_hand_over(&self) {
        crate::Player::end_hand_over(self);
    }
    fn save_resume_now(&self) {
        crate::Player::save_resume_now(self);
    }
}

/// What the app does on the worker before anything is opened to the TV (the firewall, on Windows). It ends
/// early when the flag turns true.
pub type Preflight = Box<dyn FnOnce(&Arc<AtomicBool>) -> std::result::Result<(), Failure> + Send>;

/// Everything a worker needs to cast the file, the first time and again.
#[derive(Clone)]
pub(super) struct CastJob {
    pub id: u64,
    pub device: CastDevice,
    pub path: PathBuf,
    pub title: String,
    pub player: Option<Arc<dyn LocalPlayer>>,
    pub ffmpeg: Option<PathBuf>,
    pub prefs: CastPrefs,
    pub start_at: f64,
    pub lan: Arc<LanHttp>,
    pub tools: Arc<CastTools>,
    pub stops: Stops,
    pub sink: Sink,
    pub slot: ControllerSlot,
    pub cancel: Arc<AtomicBool>,
}

impl CastJob {
    fn report(&self, report: Report) {
        (self.sink)(CastEvent::Session {
            id: self.id,
            report,
        });
    }

    fn fail(&self, failure: Failure) {
        self.report(Report::Failed(failure));
    }

    fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
}

impl RecastJob for CastJob {
    type Controller = CastController;

    fn cancelled(&self) -> bool {
        self.is_cancelled()
    }

    fn slot(&self) -> &ControllerSlot {
        &self.slot
    }

    fn cast(&self, controller: &CastController) {
        if self.is_cancelled() {
            return;
        }
        let Some(player) = &self.player else {
            return self.fail(Failure::Other);
        };
        let media = match player.cast_media() {
            Ok(media) => media,
            Err(e) => {
                log::warn!("cast: cannot describe the file: {e}");
                return self.fail(Failure::Other);
            }
        };
        let source = CastSource {
            path: self.path.clone(),
            title: self.title.clone(),
            cover: None,
            start_at: self.start_at,
        };
        let mut prefs = self.prefs.clone();
        if prefs.keep_sub_style {
            // Without the filter the plain conversion is used, as when no encoder exists.
            prefs.keep_sub_style = self.tools.abilities(self.ffmpeg.as_deref()).burns_subtitles;
        }
        load_current(
            controller,
            &media,
            source,
            &prefs,
            || self.is_cancelled(),
            &mut |event| match event {
                JobEvent::Started { reasons } => self.report(Report::Started { reasons }),
                JobEvent::Volume(volume) => self.report(Report::Volume(volume)),
                JobEvent::Failed(e) => self.fail(Failure::of(&e)),
            },
        );
    }
}

/// Runs the start on a worker thread. False when it could not start.
pub(super) fn spawn_start(
    job: CastJob,
    recasts: Arc<Recasts<CastJob>>,
    preflight: Option<Preflight>,
) -> bool {
    std::thread::Builder::new()
        .name("lanterna-cast".into())
        .spawn(move || run_start(&job, &recasts, preflight))
        .inspect_err(|e| log::warn!("cast: cannot start the worker: {e}"))
        .is_ok()
}

fn run_start(job: &CastJob, recasts: &Recasts<CastJob>, preflight: Option<Preflight>) {
    if job.is_cancelled() {
        return;
    }
    if let Some(Err(failure)) = preflight.map(|step| step(&job.cancel)) {
        if !job.is_cancelled() {
            job.fail(failure);
        }
        return;
    }
    if job.is_cancelled() {
        return;
    }
    let abilities = job.tools.abilities(job.ffmpeg.as_deref());
    // An earlier cast can still be on its way out of this TV, longest when it was stopped while a slow TV was
    // loading. Another TV has nothing to do with that.
    job.stops.wait_for_tv(&job.device.key, &job.cancel);
    if job.is_cancelled() {
        return;
    }
    let ffmpeg = job.ffmpeg.clone().unwrap_or_else(|| "ffmpeg".into());
    let mut config = ControllerConfig::new(ffmpeg);
    config.has_ffmpeg = job.ffmpeg.is_some();
    config.encoders = abilities.encoders;
    // Stopping the cast ends the wait for a listener that an earlier cast still holds.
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
    let (id, sink) = (job.id, Arc::clone(&job.sink));
    let listener = Arc::new(Relay(move |event| {
        sink(CastEvent::Session {
            id,
            report: Report::Tv(event),
        });
    }));
    // The TV and the phone remote share one listener: either may start or stop without closing the other.
    let controller = CastController::connect_on(
        Renderer::new(job.device.info.clone()),
        config,
        listener,
        Some(&job.lan),
    );
    match controller {
        Ok(controller) => recasts.run_connected(job, Arc::new(controller)),
        Err(e) => {
            log::warn!("cast: cannot connect to {}: {e}", job.device.name);
            if !job.is_cancelled() {
                job.fail(Failure::of(&e));
            }
        }
    }
}
