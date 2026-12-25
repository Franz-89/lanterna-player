use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use lanterna_core as lc;
use lanterna_core::library::recent_tracker as tracker;

use crate::*;

/// What is remembered about the open file: where it is and how long it is (seconds).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RecentProgress {
    pub path: String,
    pub position: f64,
    pub duration: f64,
}

impl From<tracker::Progress> for RecentProgress {
    fn from(p: tracker::Progress) -> Self {
        RecentProgress {
            path: path_string(&p.path),
            position: p.position,
            duration: p.duration,
        }
    }
}

/// What a loaded file asks of the app.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RecentLoaded {
    /// The file was opened from "Continue watching" and was not resumed by the core: seek here.
    pub seek_to: Option<f64>,
    /// The file that was open before, with the position it ended at.
    pub previous: Option<RecentProgress>,
    /// The new file, to put at the top of the list. `None` for a picture, or when the list is off.
    pub current: Option<RecentProgress>,
}

/// Follows the playback position of the open file and says when the recent list must be written.
/// The app owns the clock (`now` is seconds on any steady clock), the thread that writes the list
/// and the setting that turns the list off. Pictures leave no trace.
#[derive(uniffi::Object)]
pub struct RecentTracking {
    inner: Mutex<tracker::RecentTracker>,
}

impl RecentTracking {
    fn locked(&self) -> std::sync::MutexGuard<'_, tracker::RecentTracker> {
        crate::sync::lock_unpoisoned(&self.inner)
    }
}

fn clock(now: f64) -> Duration {
    Duration::try_from_secs_f64(now).unwrap_or_default()
}

#[uniffi::export]
impl RecentTracking {
    #[uniffi::constructor]
    pub fn new() -> Arc<RecentTracking> {
        Arc::new(RecentTracking {
            inner: Mutex::new(tracker::RecentTracker::default()),
        })
    }

    /// A "Continue watching" row was chosen: the next load of `path` continues at `position`
    /// (`None` starts from the beginning).
    pub fn continue_from(&self, path: String, position: Option<f64>) {
        self.locked().continue_from(PathBuf::from(path), position);
    }

    /// Something else was opened: a pending "continue" no longer applies.
    pub fn cancel_continue(&self) {
        self.locked().cancel_continue();
    }

    /// A playback state arrived. Returns the progress to write when the periodic save is due.
    pub fn track(&self, state: PlaybackState, now: f64) -> Option<RecentProgress> {
        let state = lc::PlaybackState {
            path: state.path,
            position: state.position,
            duration: state.duration,
            paused: state.paused,
            eof_reached: state.eof_reached,
            ..lc::PlaybackState::default()
        };
        self.locked().track(&state, clock(now)).map(Into::into)
    }

    /// The user seeked: from here on the playback position is real progress.
    pub fn user_seeked(&self) {
        self.locked().user_seeked();
    }

    /// The progress of the tracked file as it is now, `None` when no file is tracked. It stays tracked.
    pub fn current(&self) -> Option<RecentProgress> {
        self.locked().current().map(Into::into)
    }

    /// The tracked file stops being tracked; its last progress comes back to be written.
    pub fn finish(&self) -> Option<RecentProgress> {
        self.locked().finish().map(Into::into)
    }

    /// A file was loaded. `remember` is the "remember recent files" setting.
    pub fn loaded(
        &self,
        path: String,
        kind: MediaKind,
        duration: f64,
        resume_position: Option<f64>,
        remember: bool,
        now: f64,
    ) -> RecentLoaded {
        let out = self.locked().loaded_file(
            &path,
            kind.into(),
            duration,
            resume_position,
            remember,
            clock(now),
        );
        RecentLoaded {
            seek_to: out.seek_to,
            previous: out.previous.map(Into::into),
            current: out.current.map(Into::into),
        }
    }
}
