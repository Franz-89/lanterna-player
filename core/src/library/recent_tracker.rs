//! Follows the playback position of the open file and says when it must be saved to the recent
//! list. The caller owns the clock (`now` is any monotonic time since a fixed start), the worker
//! that writes the list, and the setting that turns the list off.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::library::recent::same_recent_file;
use crate::media::address;
use crate::media::formats::MediaKind;
use crate::media::profile::MediaProfile;
use crate::{MediaInfo, PlaybackState};

/// How often the list is saved while a file plays, so a crash does not lose the session.
pub const SAVE_EVERY: Duration = Duration::from_secs(30);

/// What is remembered about the open file.
#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub path: PathBuf,
    pub position: f64,
    pub duration: f64,
    /// A resume seek is still to be applied: positions below this point are not progress yet.
    resume_to: Option<f64>,
}

/// What a loaded file asks of the controller.
#[derive(Debug, Default, PartialEq)]
pub struct Loaded {
    /// The file was opened from "Continue watching" and the core did not resume it: seek here.
    pub seek_to: Option<f64>,
    /// The file that was open before, with the position it ended at.
    pub previous: Option<Progress>,
    /// The new file, to put at the top of the list.
    pub current: Option<Progress>,
}

/// Follows the playback position of the open file and says when it must be saved.
#[derive(Default)]
pub struct RecentTracker {
    progress: Option<Progress>,
    /// The file "Continue watching" is about to open and the position it should start from.
    resume: Option<(PathBuf, f64)>,
    /// The state's path and whether it is the tracked file (compared once per distinct path).
    state_path: Option<(String, bool)>,
    last_save: Option<Duration>,
}

impl RecentTracker {
    /// A row of "Continue watching" was chosen: the next load of `path` continues at `position`.
    pub fn continue_from(&mut self, path: PathBuf, position: Option<f64>) {
        self.resume = position.map(|position| (path, position));
    }

    /// Something else was opened: a pending "continue" no longer applies.
    pub fn cancel_continue(&mut self) {
        self.resume = None;
    }

    /// Whether the state belongs to the tracked file: plain equality first, then the list's own
    /// (canonical, case-insensitive) comparison, done once per distinct path.
    fn is_tracked(&mut self, state_path: &str) -> bool {
        let Some(progress) = &self.progress else {
            return false;
        };
        if let Some(url) = address::from_path(&progress.path) {
            return state_path == url;
        }
        if Path::new(state_path) == progress.path {
            return true;
        }
        if let Some((known, same)) = &self.state_path
            && known == state_path
        {
            return *same;
        }
        let same = same_recent_file(Path::new(state_path), &progress.path);
        self.state_path = Some((state_path.to_owned(), same));
        same
    }

    /// A playback state arrived. Returns the progress to save when the periodic save is due.
    pub fn track(&mut self, state: &PlaybackState, now: Duration) -> Option<Progress> {
        let path = state.path.as_deref()?;
        if !self.is_tracked(path) {
            return None;
        }
        let progress = self.progress.as_mut()?;
        if state.duration > 0.0 {
            progress.duration = state.duration;
        }
        if state.eof_reached {
            progress.position = progress.duration;
            progress.resume_to = None;
        } else if let Some(target) = progress.resume_to {
            // The resume seek is not applied yet: keep the saved position until playback passes it.
            if state.position >= target - 2.0 {
                progress.resume_to = None;
                progress.position = state.position;
            }
        } else {
            progress.position = state.position;
        }
        let due = self
            .last_save
            .is_some_and(|t| now.saturating_sub(t) >= SAVE_EVERY);
        if due && !state.paused {
            self.last_save = Some(now);
            return self.progress.clone();
        }
        None
    }

    /// The user seeked: from here on the playback position is real progress.
    pub fn user_seeked(&mut self) {
        if let Some(progress) = &mut self.progress {
            progress.resume_to = None;
        }
    }

    /// The progress of the tracked file as it is now, `None` when no file is tracked.
    pub fn current(&self) -> Option<Progress> {
        self.progress.clone()
    }

    /// The tracked file stops being tracked; its last progress comes back to be saved.
    pub fn finish(&mut self) -> Option<Progress> {
        self.last_save = None;
        self.state_path = None;
        self.progress.take()
    }

    /// A file was loaded. `remember` is the "remember recent files" setting.
    pub fn loaded(&mut self, info: &MediaInfo, remember: bool, now: Duration) -> Loaded {
        self.loaded_file(
            &info.path,
            info.kind,
            info.duration,
            info.resume_position,
            remember,
            now,
        )
    }

    /// Same as [`Self::loaded`], from the few facts about the file it looks at (for shells that
    /// hold their own copy of the media info).
    pub fn loaded_file(
        &mut self,
        path: &str,
        kind: MediaKind,
        duration: f64,
        resume_position: Option<f64>,
        remember: bool,
        now: Duration,
    ) -> Loaded {
        let previous = self.finish();
        if !MediaProfile::for_kind(kind).history {
            self.resume = None;
            return Loaded {
                seek_to: None,
                previous,
                current: None,
            };
        }
        let path = PathBuf::from(path);
        let manual = self
            .resume
            .take()
            .filter(|(p, _)| match address::from_path(&path) {
                Some(url) => p.to_str() == Some(url),
                None => p == &path,
            })
            .map(|(_, position)| position);
        let seek_to = manual.filter(|pos| resume_position.is_none() && *pos < duration);
        let mut out = Loaded {
            seek_to,
            previous,
            current: None,
        };
        if remember && !path.as_os_str().is_empty() {
            let resume = resume_position.or(manual);
            let progress = Progress {
                path,
                position: resume.unwrap_or(0.0),
                duration,
                resume_to: resume.filter(|p| *p > 0.0),
            };
            self.last_save = Some(now);
            self.progress = Some(progress.clone());
            out.current = Some(progress);
        }
        out
    }
}

#[cfg(test)]
mod tests;
