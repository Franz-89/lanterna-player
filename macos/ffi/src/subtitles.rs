//! The second subtitle track and the synchronization of a subtitle with the audio, for the Swift app.
//!
//! The player calls are thin wrappers over the core. The synchronization runs on a thread of its own
//! (reading the audio takes minutes) and reports to a Swift observer; the core refuses to apply a result
//! that belongs to another file or other tracks, and the app cancels the run when the file changes.

use std::path::PathBuf;
use std::sync::Arc;

use lanterna_core as lc;
use lanterna_core::media::tracks::sync::{
    StartError, SyncEvent, SyncFacts, SyncFailure, SyncJob, SyncOutcome, SyncRunner,
    can_sync_subtitles,
};

use crate::speech_ctl::lc_track;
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
    can_sync_subtitles(&SyncFacts {
        path: &path,
        tracks: &tracks,
        audio_track,
        subtitle_track,
        insta360_preview,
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
    /// 0..=100, never going back, in steps of 2 below 20 and of 5 above. `run` is the number `start` returned:
    /// a report that comes late, after a new run began, carries the old one.
    fn progress(&self, run: u64, percent: u8);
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
    runner: SyncRunner,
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
            ffmpeg: ffmpeg_path.filter(|p| !p.is_empty()).map(PathBuf::from),
            observer,
            runner: SyncRunner::default(),
        })
    }

    /// Starts a run for the file at `path`; `title` names the synchronized track. The number of the run, or
    /// `None` when a run is going. Without a usable ffmpeg the run is refused through the observer and the
    /// number is 0, which no run has.
    pub fn start(&self, path: String, title: String) -> Option<u64> {
        let job = SyncJob {
            path,
            cache: self.cache.clone(),
            ffmpeg: self.ffmpeg.clone(),
        };
        let (player, observer) = (Arc::clone(&self.player), Arc::clone(&self.observer));
        let notify = move |event| match event {
            SyncEvent::Progress(id, percent) => observer.progress(id.get(), percent),
            SyncEvent::Ready(_, ready) => {
                observer.ready();
                ready.apply(&*player, title.clone());
            }
            SyncEvent::Finished(_, outcome) => observer.finished(outcome_of(outcome)),
        };
        match self.runner.start(Arc::clone(&self.player), job, notify) {
            Ok(id) => Some(id.get()),
            Err(StartError::Busy) => None,
            Err(StartError::MissingFfmpeg) => {
                self.observer.finished(SubtitleSyncOutcome::Refused {
                    reason: SubtitleSyncRefusal::MissingFfmpeg,
                });
                Some(0)
            }
        }
    }

    /// Stops the run, if any. Nothing more is reported for it, except that a synchronized track that was
    /// already selected is reported as done.
    pub fn cancel(&self) {
        self.runner.cancel();
    }

    /// A run is going.
    pub fn is_running(&self) -> bool {
        self.runner.progress().is_some()
    }
}

fn outcome_of(outcome: SyncOutcome) -> SubtitleSyncOutcome {
    match outcome {
        SyncOutcome::Done(applied) => SubtitleSyncOutcome::Done {
            shift_ms: applied.correction.shift_ms,
            variable: applied.correction.variable,
            loses_styling: applied.loses_styling,
        },
        SyncOutcome::Failed(failure) => SubtitleSyncOutcome::Refused {
            reason: match failure {
                SyncFailure::NoSpeech => SubtitleSyncRefusal::NoSpeech,
                SyncFailure::CueRange => SubtitleSyncRefusal::CueRange,
                SyncFailure::PoorMatch => SubtitleSyncRefusal::PoorMatch,
                SyncFailure::TracksChanged => SubtitleSyncRefusal::TracksChanged,
                SyncFailure::ReadFailed => SubtitleSyncRefusal::ReadFailed,
            },
        },
    }
}
