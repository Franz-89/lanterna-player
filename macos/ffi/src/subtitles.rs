//! The second subtitle track and the synchronization of a subtitle with the audio, for the Swift app.
//!
//! The player calls are thin wrappers over the core. The synchronization runs on a thread of its own
//! (reading the audio takes minutes) and reports to a Swift observer; the core refuses to apply a result
//! that belongs to another file or other tracks, and the app cancels the run when the file changes.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use lanterna_core as lc;
use lanterna_core::media::tracks::sync::{Progress, Refusal, SyncError};
use lanterna_core::speech::source::{audio_stream_index, is_image_codec};

use crate::speech_ctl::lc_track;
use crate::sync::lock_unpoisoned;
use crate::*;

/// What the core remembers about the subtitles of the loaded file, beyond the primary track.
#[derive(Debug, Clone, Default, PartialEq, uniffi::Record)]
pub struct SubtitlePreferences {
    /// Delay of the second track in seconds.
    pub secondary_delay: Option<f64>,
    /// Position of the second track (percent of the height); `None` is the default.
    pub secondary_position: Option<u8>,
    /// A synchronized copy replaces the original: the original can come back.
    pub can_undo_sync: bool,
}

/// Where the second track sits by default, and the lowest it can go (percent of the video height).
#[uniffi::export]
pub fn secondary_subtitle_default_position() -> u8 {
    lc::engine::player::SECONDARY_SUBTITLE_POSITION
}

#[uniffi::export]
pub fn secondary_subtitle_max_position() -> u8 {
    lc::engine::player::SECONDARY_SUBTITLE_MAX_POSITION
}

#[uniffi::export]
impl Player {
    /// The second track's delay and position and whether a synchronization can be undone. Takes the file's
    /// lock: call from the command queue.
    pub fn subtitle_preferences(&self) -> SubtitlePreferences {
        let prefs = self.inner.subtitle_preferences();
        SubtitlePreferences {
            secondary_delay: prefs.secondary_delay,
            secondary_position: prefs.secondary_position,
            can_undo_sync: prefs.can_undo_sync(),
        }
    }

    /// Selects and remembers the second track; `None` turns it off.
    pub fn select_secondary_subtitle(&self, id: Option<i64>) -> Res<()> {
        Ok(self.inner.select_secondary_subtitle(id)?)
    }

    pub fn set_secondary_subtitle_delay(&self, seconds: f64) -> Res<()> {
        Ok(self.inner.set_secondary_subtitle_delay(seconds)?)
    }

    pub fn set_secondary_subtitle_position(&self, position: u8) -> Res<()> {
        Ok(self.inner.set_secondary_subtitle_position(position)?)
    }

    /// Brings back the track a synchronization replaced. False when there is nothing to undo.
    pub fn undo_subtitle_sync(&self) -> Res<bool> {
        Ok(self.inner.undo_subtitle_sync()?)
    }
}

/// Whether the subtitle shown can be synchronized with the audio now: a local file, an audio stream that
/// can be read and a text subtitle (not pictures). The player checks again when the run starts.
#[uniffi::export]
pub fn subtitle_sync_available(
    path: String,
    tracks: Vec<Track>,
    audio_track: Option<i64>,
    subtitle_track: Option<i64>,
    insta360_preview: bool,
) -> bool {
    let tracks: Vec<lc::Track> = tracks.iter().map(lc_track).collect();
    !insta360_preview
        && Path::new(&path).is_absolute()
        && audio_stream_index(&tracks, audio_track).is_some()
        && tracks.iter().any(|track| {
            track.kind == lc::TrackKind::Subtitle
                && Some(track.id) == subtitle_track
                && !is_image_codec(track.codec.as_deref())
        })
}

/// Why a synchronization was not done.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SubtitleSyncRefusal {
    NoSpeech,
    CueRange,
    PoorMatch,
    TracksChanged,
    /// The audio or the subtitle could not be read.
    ReadFailed,
    /// There is no `ffmpeg` to read the audio with.
    MissingFfmpeg,
}

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum SubtitleSyncOutcome {
    /// The synchronized copy is selected. `shift_ms` is positive when the subtitles moved later.
    Done {
        shift_ms: i64,
        variable: bool,
        loses_styling: bool,
    },
    Refused {
        reason: SubtitleSyncRefusal,
    },
}

/// Receives what the synchronization does. Implemented in Swift; methods run on the worker thread, so hop to
/// the main thread. Nothing is reported after `SubtitleSync::cancel`.
#[uniffi::export(with_foreign)]
pub trait SubtitleSyncObserver: Send + Sync {
    /// 0..=100, never going back, in steps of 2 below 20 and of 5 above.
    fn progress(&self, percent: u8);
    /// The alignment is ready and is about to be applied (the app marks the subtitle as chosen by the user
    /// before it changes). Called on the worker thread, not after `cancel`.
    fn ready(&self);
    fn finished(&self, outcome: SubtitleSyncOutcome);
}

/// One run at a time of the synchronization of the loaded file's subtitle.
#[derive(uniffi::Object)]
pub struct SubtitleSync {
    player: Arc<lc::Player>,
    cache: PathBuf,
    ffmpeg: Option<PathBuf>,
    observer: Arc<dyn SubtitleSyncObserver>,
    stop: Mutex<Option<Arc<AtomicBool>>>,
}

#[uniffi::export]
impl SubtitleSync {
    /// `ffmpeg_path` reads the audio and the embedded subtitle (`None`: runs are refused). `cache_dir` is
    /// where synchronized copies are kept (`None`: the subtitles folder of the app's data).
    #[uniffi::constructor]
    pub fn new(
        player: Arc<Player>,
        ffmpeg_path: Option<String>,
        cache_dir: Option<String>,
        observer: Arc<dyn SubtitleSyncObserver>,
    ) -> Arc<SubtitleSync> {
        Arc::new(SubtitleSync {
            player: Arc::clone(&player.inner),
            cache: cache_dir.filter(|d| !d.is_empty()).map_or_else(
                || lc::speech::default_subtitles_dir().join("sync"),
                PathBuf::from,
            ),
            ffmpeg: ffmpeg_path
                .filter(|p| !p.is_empty())
                .map(PathBuf::from)
                .filter(|p| p.is_file()),
            observer,
            stop: Mutex::new(None),
        })
    }

    /// Starts a run for the file at `path`; `title` names the synchronized track. False when a run is going.
    pub fn start(self: Arc<Self>, path: String, title: String) -> bool {
        let stop = Arc::new(AtomicBool::new(false));
        {
            let mut slot = lock_unpoisoned(&self.stop);
            if slot.is_some() {
                return false;
            }
            *slot = Some(Arc::clone(&stop));
        }
        let Some(ffmpeg) = self.ffmpeg.clone() else {
            self.finish(
                &stop,
                SubtitleSyncOutcome::Refused {
                    reason: SubtitleSyncRefusal::MissingFfmpeg,
                },
            );
            return true;
        };
        let job = Job {
            player: Arc::clone(&self.player),
            observer: Arc::clone(&self.observer),
            cache: self.cache.clone(),
            ffmpeg,
            path,
            title,
            stop: Arc::clone(&stop),
        };
        let me = Arc::clone(&self);
        let run_stop = Arc::clone(&stop);
        let spawned = std::thread::Builder::new()
            .name("lanterna-subtitle-sync".into())
            .spawn(move || {
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job.run()))
                    .unwrap_or(Some(SubtitleSyncOutcome::Refused {
                        reason: SubtitleSyncRefusal::ReadFailed,
                    }));
                match outcome {
                    // The synchronized track is selected: the app is told even if a cancel came at the last
                    // moment, so what it shows is what the player has.
                    Some(done @ SubtitleSyncOutcome::Done { .. }) => {
                        me.release(&run_stop);
                        me.observer.finished(done);
                    }
                    Some(outcome) => me.finish(&run_stop, outcome),
                    None => me.release(&run_stop),
                }
            });
        if let Err(e) = spawned {
            log::warn!("subtitle sync: cannot start the worker: {e}");
            self.finish(
                &stop,
                SubtitleSyncOutcome::Refused {
                    reason: SubtitleSyncRefusal::ReadFailed,
                },
            );
        }
        true
    }

    /// Stops the run, if any. Nothing more is reported for it, except that a synchronized track that was
    /// already selected is reported as done.
    pub fn cancel(&self) {
        if let Some(stop) = lock_unpoisoned(&self.stop).take() {
            stop.store(true, Ordering::SeqCst);
        }
    }

    /// A run is going.
    pub fn is_running(&self) -> bool {
        lock_unpoisoned(&self.stop).is_some()
    }
}

impl SubtitleSync {
    /// Frees the slot of the run `stop` belongs to, telling nobody.
    fn release(&self, stop: &Arc<AtomicBool>) {
        let mut slot = lock_unpoisoned(&self.stop);
        if slot.as_ref().is_some_and(|s| Arc::ptr_eq(s, stop)) {
            *slot = None;
        }
    }

    /// Ends the run `stop` belongs to: the slot is freed and the observer told, unless it was cancelled.
    fn finish(&self, stop: &Arc<AtomicBool>, outcome: SubtitleSyncOutcome) {
        let mut slot = lock_unpoisoned(&self.stop);
        if slot.as_ref().is_some_and(|s| Arc::ptr_eq(s, stop)) {
            *slot = None;
            drop(slot);
            self.observer.finished(outcome);
        }
    }
}

struct Job {
    player: Arc<lc::Player>,
    observer: Arc<dyn SubtitleSyncObserver>,
    cache: PathBuf,
    ffmpeg: PathBuf,
    path: String,
    title: String,
    stop: Arc<AtomicBool>,
}

impl Job {
    /// Prepares, aligns and applies. `None` when the run was cancelled.
    fn run(&self) -> Option<SubtitleSyncOutcome> {
        let refused = |reason| Some(SubtitleSyncOutcome::Refused { reason });
        let request = match self
            .player
            .prepare_subtitle_sync(&self.path, self.cache.clone())
        {
            Ok(Some(request)) => request,
            Ok(None) => return refused(SubtitleSyncRefusal::TracksChanged),
            Err(e) => {
                log::warn!("subtitle sync preparation: {e}");
                return refused(SubtitleSyncRefusal::TracksChanged);
            }
        };
        let progress: Progress = Arc::new({
            let stop = Arc::clone(&self.stop);
            let observer = Arc::clone(&self.observer);
            let last = AtomicU8::new(0);
            move |percent| {
                let percent = if percent < 20 {
                    percent / 2 * 2
                } else {
                    percent / 5 * 5
                };
                if !stop.load(Ordering::Relaxed)
                    && percent > last.fetch_max(percent, Ordering::Relaxed)
                {
                    observer.progress(percent);
                }
            }
        });
        let synced = match request.run(&self.ffmpeg, &self.stop, &progress) {
            Ok(synced) => synced,
            Err(SyncError::Cancelled) => return None,
            Err(error) => return refused(refusal(&error)),
        };
        let correction = synced.correction;
        let loses_styling = synced.loses_styling;
        if self.stop.load(Ordering::SeqCst) {
            return None;
        }
        self.observer.ready();
        match self
            .player
            .apply_subtitle_sync(&request, synced, self.title.clone(), &self.stop)
        {
            Ok(true) => Some(SubtitleSyncOutcome::Done {
                shift_ms: correction.shift_ms,
                variable: correction.variable,
                loses_styling,
            }),
            Ok(false) => refused(SubtitleSyncRefusal::TracksChanged),
            Err(e) => {
                log::warn!("subtitle sync apply: {e}");
                refused(SubtitleSyncRefusal::ReadFailed)
            }
        }
    }
}

fn refusal(error: &SyncError) -> SubtitleSyncRefusal {
    log::warn!("subtitle sync: refused, {error}");
    match error {
        SyncError::Refused(Refusal::NoSpeech) => SubtitleSyncRefusal::NoSpeech,
        SyncError::Refused(Refusal::CueRange) => SubtitleSyncRefusal::CueRange,
        SyncError::Refused(Refusal::PoorMatch) => SubtitleSyncRefusal::PoorMatch,
        SyncError::Refused(Refusal::TracksChanged) => SubtitleSyncRefusal::TracksChanged,
        _ => SubtitleSyncRefusal::ReadFailed,
    }
}
