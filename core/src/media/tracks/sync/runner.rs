//! One subtitle synchronization at a time: the run itself (prepare, align, apply, cancel) with the
//! identity of the run in every event. The apps decide how a result reaches the player (macOS
//! applies on the worker thread, Windows and Linux on their own command queue, in order with the
//! track picks), and what the person sees.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use super::{Correction, Refusal, SyncError, SyncRequest, Synced, spawn_worker, stepped_progress};
use crate::common::util::lock;
use crate::media::tracks::{Track, TrackKind};
use crate::speech::source::is_image_codec;
use crate::subtitles::source::audio_stream_index;

/// Names one run: a later run never has the id of an earlier one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunId(u64);

impl RunId {
    /// The number the id travels as across a language boundary.
    pub fn get(self) -> u64 {
        self.0
    }
}

/// The player calls of a run. `Player` implements it; tests use a fake.
pub trait SyncHost: Send + Sync + 'static {
    /// Captures the selected streams of the file at `path`. `None` when the tracks or the file do not
    /// allow a run.
    fn prepare(&self, path: &str, cache: PathBuf) -> crate::Result<Option<SyncRequest>>;
    /// Selects the synchronized copy. `false` when the file, the tracks or `stop` say it no longer fits.
    fn apply(
        &self,
        request: &SyncRequest,
        synced: Synced,
        title: String,
        stop: &AtomicBool,
    ) -> crate::Result<bool>;
    /// Blocks on ffmpeg and the alignment.
    fn run(
        &self,
        request: &SyncRequest,
        ffmpeg: &Path,
        stop: &Arc<AtomicBool>,
        progress: &super::Progress,
    ) -> Result<Synced, SyncError> {
        request.run(ffmpeg, stop, progress)
    }
}

#[cfg(feature = "subtitle-sync")]
impl SyncHost for crate::Player {
    fn prepare(&self, path: &str, cache: PathBuf) -> crate::Result<Option<SyncRequest>> {
        self.prepare_subtitle_sync(path, cache)
    }

    fn apply(
        &self,
        request: &SyncRequest,
        synced: Synced,
        title: String,
        stop: &AtomicBool,
    ) -> crate::Result<bool> {
        self.apply_subtitle_sync(request, synced, title, stop)
    }
}

/// What a run needs from the app.
#[derive(Debug, Clone)]
pub struct SyncJob {
    /// The file the run belongs to.
    pub path: String,
    /// Where synchronized copies are kept.
    pub cache: PathBuf,
    /// The ffmpeg the app found, if any. A path that is not a file counts as missing.
    pub ffmpeg: Option<PathBuf>,
}

/// Why a run did not end with a synchronized track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncFailure {
    NoSpeech,
    CueRange,
    PoorMatch,
    /// The file or the selected tracks are not the ones the run began with.
    TracksChanged,
    /// The audio or the subtitle could not be read, or the result could not be applied.
    ReadFailed,
}

impl From<&SyncError> for SyncFailure {
    /// A cancelled run has no failure to tell; it counts as unread.
    fn from(error: &SyncError) -> Self {
        match error {
            SyncError::Refused(Refusal::NoSpeech) => Self::NoSpeech,
            SyncError::Refused(Refusal::CueRange) => Self::CueRange,
            SyncError::Refused(Refusal::PoorMatch) => Self::PoorMatch,
            SyncError::Refused(Refusal::TracksChanged) => Self::TracksChanged,
            SyncError::Cancelled | SyncError::Failed(_) => Self::ReadFailed,
        }
    }
}

/// The synchronized track is selected.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SyncApplied {
    pub correction: Correction,
    /// The copy has no styling (the original was ASS or WebVTT).
    pub loses_styling: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SyncOutcome {
    Done(SyncApplied),
    Failed(SyncFailure),
}

/// What a run reports. Called on the worker thread (or the thread that applies), with no lock held.
#[derive(Debug, Clone)]
pub enum SyncEvent {
    /// A step of the alignment, 0..=100. Never after a cancel.
    Progress(RunId, u8),
    /// The alignment is ready. The app marks the subtitle as chosen by the user, then calls
    /// [`SyncReady::apply`] where the player takes it. Not sent after a cancel.
    Ready(RunId, Box<SyncReady>),
    /// The end of the run. A run that was cancelled ends silently, except one whose result was
    /// already applied: that one still reports [`SyncOutcome::Done`], so the app shows what the
    /// player has.
    Finished(RunId, SyncOutcome),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartError {
    /// A run is going.
    Busy,
    MissingFfmpeg,
}

type Notify = Arc<dyn Fn(SyncEvent) + Send + Sync>;

#[derive(Debug)]
struct Run {
    id: RunId,
    stop: Arc<AtomicBool>,
    progress: u8,
}

#[derive(Debug, Default)]
struct Slot {
    last: u64,
    run: Option<Run>,
    cancelled: Option<RunId>,
}

/// The run that is going, if any. Clones share it.
#[derive(Debug, Clone, Default)]
pub struct SyncRunner {
    slot: Arc<Mutex<Slot>>,
}

impl SyncRunner {
    /// Starts a run on a thread of its own: prepare, align, then [`SyncEvent::Ready`]. The slot is
    /// taken until the run ends or is cancelled.
    pub fn start<H: SyncHost>(
        &self,
        host: Arc<H>,
        job: SyncJob,
        notify: impl Fn(SyncEvent) + Send + Sync + 'static,
    ) -> Result<RunId, StartError> {
        let notify: Notify = Arc::new(notify);
        let SyncJob {
            path,
            cache,
            ffmpeg,
        } = job;
        let (id, stop, ffmpeg) = {
            let mut slot = lock(&self.slot);
            if slot.run.is_some() {
                return Err(StartError::Busy);
            }
            let Some(ffmpeg) = ffmpeg.filter(|p| p.is_file()) else {
                return Err(StartError::MissingFfmpeg);
            };
            slot.last += 1;
            let id = RunId(slot.last);
            let stop = Arc::new(AtomicBool::new(false));
            slot.run = Some(Run {
                id,
                stop: Arc::clone(&stop),
                progress: 0,
            });
            (id, stop, ffmpeg)
        };
        log::info!("subtitle sync: started");
        let progress = stepped_progress(&stop, {
            let (runner, notify) = (self.clone(), Arc::clone(&notify));
            move |percent| {
                if let Some(run) = lock(&runner.slot).run.as_mut().filter(|r| r.id == id) {
                    run.progress = percent;
                }
                notify(SyncEvent::Progress(id, percent));
            }
        });
        let work = {
            let stop = Arc::clone(&stop);
            move || {
                let request = match host.prepare(&path, cache) {
                    Ok(Some(request)) => request,
                    result => {
                        if let Err(e) = result {
                            log::warn!("subtitle sync preparation: {e}");
                        }
                        return Err(Refusal::TracksChanged.into());
                    }
                };
                let synced = host.run(&request, &ffmpeg, &stop, &progress)?;
                Ok((request, synced))
            }
        };
        let done = {
            let (runner, notify, stop) = (self.clone(), Arc::clone(&notify), Arc::clone(&stop));
            move |result: Result<(SyncRequest, Synced), SyncError>| match result {
                // A cancel already freed the slot and nobody wants to hear of this run any more.
                Ok(_) if stop.load(Ordering::Relaxed) => {}
                Err(SyncError::Cancelled) => {}
                Ok((request, synced)) => {
                    notify(SyncEvent::Ready(
                        id,
                        Box::new(SyncReady {
                            id,
                            request,
                            synced,
                            stop,
                            runner: runner.clone(),
                            notify: Arc::clone(&notify),
                        }),
                    ));
                }
                Err(error) => {
                    log::warn!("subtitle sync: refused, {error}");
                    runner.end(id, &notify, SyncOutcome::Failed((&error).into()));
                }
            }
        };
        if let Err(error) = spawn_worker(work, done) {
            log::warn!("subtitle sync: cannot start the worker: {error}");
            self.end(id, &notify, SyncOutcome::Failed(SyncFailure::ReadFailed));
        }
        Ok(id)
    }

    /// Stops the run, if one is going; nothing more is reported for it, except that a result that is
    /// being applied is still told as done. `true` when a run was going.
    pub fn cancel(&self) -> bool {
        let run = {
            let mut slot = lock(&self.slot);
            let run = slot.run.take();
            if let Some(run) = &run {
                slot.cancelled = Some(run.id);
            }
            run
        };
        run.is_some_and(|run| {
            run.stop.store(true, Ordering::Relaxed);
            true
        })
    }

    /// The step the run that is going has reached, `None` without one.
    pub fn progress(&self) -> Option<u8> {
        lock(&self.slot).run.as_ref().map(|run| run.progress)
    }

    /// `id` is the run that is going: later events of an earlier run are stale.
    pub fn is_current(&self, id: RunId) -> bool {
        lock(&self.slot)
            .run
            .as_ref()
            .is_some_and(|run| run.id == id)
    }

    /// The person cancelled `id` after it reported something that has not been handled yet.
    pub fn was_cancelled(&self, id: RunId) -> bool {
        lock(&self.slot).cancelled == Some(id)
    }

    /// Frees the slot and reports the end. A failure of a run that is no longer current (cancelled)
    /// stays silent; a success is always told.
    fn end(&self, id: RunId, notify: &Notify, outcome: SyncOutcome) {
        let current = {
            let mut slot = lock(&self.slot);
            let current = slot.run.as_ref().is_some_and(|run| run.id == id);
            if current {
                slot.run = None;
            }
            current
        };
        if current || matches!(outcome, SyncOutcome::Done(_)) {
            notify(SyncEvent::Finished(id, outcome));
        }
    }
}

/// An alignment that waits to be applied. The app calls [`SyncReady::apply`] on the thread where
/// the player takes commands in the right order.
#[derive(Clone)]
pub struct SyncReady {
    id: RunId,
    request: SyncRequest,
    synced: Synced,
    stop: Arc<AtomicBool>,
    runner: SyncRunner,
    notify: Notify,
}

impl std::fmt::Debug for SyncReady {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncReady")
            .field("id", &self.id)
            .field("request", &self.request)
            .finish_non_exhaustive()
    }
}

impl SyncReady {
    /// Selects the synchronized copy and reports [`SyncEvent::Finished`] through the run's
    /// notification. The player refuses a result for another file or other tracks, or one whose run
    /// was cancelled before it got here.
    pub fn apply<H: SyncHost + ?Sized>(self, host: &H, title: String) {
        let Self {
            id,
            request,
            synced,
            stop,
            runner,
            notify,
        } = self;
        let applied = SyncApplied {
            correction: synced.correction,
            loses_styling: synced.loses_styling,
        };
        let outcome = match host.apply(&request, synced, title, &stop) {
            Ok(true) => {
                log::info!(
                    "subtitle sync: done, offset {} ms, ratio {:.6}",
                    applied.correction.shift_ms,
                    applied.correction.ratio
                );
                SyncOutcome::Done(applied)
            }
            Ok(false) => SyncOutcome::Failed(SyncFailure::TracksChanged),
            Err(e) => {
                log::warn!("subtitle sync apply: {e}");
                SyncOutcome::Failed(SyncFailure::ReadFailed)
            }
        };
        runner.end(id, &notify, outcome);
    }
}

/// What the app knows about the file and its tracks when it decides whether to offer a run.
#[derive(Debug, Clone, Copy)]
pub struct SyncFacts<'a> {
    pub path: &'a str,
    pub tracks: &'a [Track],
    pub audio_track: Option<i64>,
    pub subtitle_track: Option<i64>,
    pub insta360_preview: bool,
}

/// Whether the subtitle shown can be synchronized with the audio: a local file, an audio stream
/// that can be read and a text subtitle (not pictures). The apps add their own conditions (profile,
/// loading, cast); the player checks again when the run starts.
pub fn can_sync_subtitles(facts: &SyncFacts) -> bool {
    !facts.insta360_preview
        && Path::new(facts.path).is_absolute()
        && audio_stream_index(facts.tracks, facts.audio_track).is_some()
        && facts.tracks.iter().any(|track| {
            track.kind == TrackKind::Subtitle
                && Some(track.id) == facts.subtitle_track
                && !is_image_codec(track.codec.as_deref())
        })
}

#[cfg(test)]
mod tests;
