//! Recent files: the rules that decide what the start screen and the menu show, the tracking of
//! the playback progress of the open file, and the worker thread that keeps `recent.json`
//! (mirrors windows/src/empty_state/recent_ui.rs and the rules of windows/src/empty_state/empty.rs).
//!
//! The list lives on a thread of its own because even normalising a path can touch a network
//! drive; nothing here knows about GTK.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use lanterna_core::{MediaInfo, PlaybackState, RecentEntry, RecentList};

/// How many files "Continue watching" shows at most.
pub const CONTINUE_LIMIT: usize = 5;

/// How often the list is saved while a file plays, so a crash does not lose the session.
pub const SAVE_EVERY: Duration = Duration::from_secs(30);

/// The name a recent file is listed under.
pub fn recent_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// How far into the file the entry is, 0..=1; 0 when the numbers cannot be trusted.
pub fn progress(entry: &RecentEntry) -> f32 {
    if entry.duration > 0.0 && entry.duration.is_finite() && entry.position.is_finite() {
        (entry.position / entry.duration).clamp(0.0, 1.0) as f32
    } else {
        0.0
    }
}

/// Seconds before the end from which a file counts as finished (the resume rules' end margin).
fn end_margin() -> f64 {
    lanterna_core::ResumeRules::default().end_margin
}

/// A file watched to the end has nothing to continue: it stays in "Open recent" only.
pub fn is_finished(entry: &RecentEntry) -> bool {
    progress(entry) >= 0.95
        || (entry.position > 0.0
            && entry.duration.is_finite()
            && entry.position.is_finite()
            && entry.duration - entry.position < end_margin())
}

/// Where "Continue watching" resumes the entry; `None` when it starts from the beginning.
pub fn resume_position(entry: &RecentEntry) -> Option<f64> {
    let progress = progress(entry);
    (progress > 0.0 && !is_finished(entry)).then_some(entry.position)
}

/// Key of a row's thumbnail: the file and the position it shows, so a moved entry gets a new image.
pub fn thumb_key(entry: &RecentEntry) -> (PathBuf, u64) {
    (
        entry.path.clone(),
        resume_position(entry).unwrap_or(0.0).to_bits(),
    )
}

/// The rows of "Continue watching": unfinished files, newest first.
pub fn continue_entries(entries: &[RecentEntry]) -> Vec<RecentEntry> {
    entries
        .iter()
        .filter(|e| !is_finished(e))
        .take(CONTINUE_LIMIT)
        .cloned()
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Progress of the open file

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
pub struct Tracker {
    progress: Option<Progress>,
    /// The file "Continue watching" is about to open and the position it should start from.
    resume: Option<(PathBuf, f64)>,
    /// The state's path and whether it is the tracked file (compared once per distinct path).
    state_path: Option<(String, bool)>,
    last_save: Option<Instant>,
}

impl Tracker {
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
        if Path::new(state_path) == progress.path {
            return true;
        }
        if let Some((known, same)) = &self.state_path
            && known == state_path
        {
            return *same;
        }
        let same = lanterna_core::same_recent_file(Path::new(state_path), &progress.path);
        self.state_path = Some((state_path.to_owned(), same));
        same
    }

    /// A playback state arrived. Returns the progress to save when the periodic save is due.
    pub fn track(&mut self, state: &PlaybackState, now: Instant) -> Option<Progress> {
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
            .is_some_and(|t| now.saturating_duration_since(t) >= SAVE_EVERY);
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

    /// The tracked file stops being tracked; its last progress comes back to be saved.
    pub fn finish(&mut self) -> Option<Progress> {
        self.last_save = None;
        self.state_path = None;
        self.progress.take()
    }

    /// A file was loaded. `remember` is the "remember recent files" setting.
    pub fn loaded(&mut self, info: &MediaInfo, remember: bool, now: Instant) -> Loaded {
        let previous = self.finish();
        let path = PathBuf::from(&info.path);
        let manual = self
            .resume
            .take()
            .filter(|(p, _)| p == &path)
            .map(|(_, position)| position);
        let seek_to = manual.filter(|pos| info.resume_position.is_none() && *pos < info.duration);
        let mut out = Loaded {
            seek_to,
            previous,
            current: None,
        };
        if remember && !path.as_os_str().is_empty() {
            let resume = info.resume_position.or(manual);
            let progress = Progress {
                path,
                position: resume.unwrap_or(0.0),
                duration: info.duration,
                resume_to: resume.filter(|p| *p > 0.0),
            };
            self.last_save = Some(now);
            self.progress = Some(progress.clone());
            out.current = Some(progress);
        }
        out
    }
}

// ---------------------------------------------------------------------------------------------
// The list on its worker thread

pub enum Request {
    Refresh(u64),
    Touch(Progress, u64),
    Clear(u64),
    Stop,
}

/// The thread that owns `recent.json`. Every answer carries the generation of the request, so a
/// list that was cleared meanwhile is not shown again.
pub struct Worker {
    tx: Sender<Request>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    /// `on_list` is called on the worker thread with the list after each request.
    pub fn start(
        dir: PathBuf,
        on_list: impl Fn(u64, Vec<RecentEntry>) + Send + 'static,
    ) -> Option<Worker> {
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("lanterna-recent".into())
            .spawn(move || {
                let mut list = RecentList::load(&dir);
                while let Ok(request) = rx.recv() {
                    let (generation, changed) = match request {
                        Request::Refresh(generation) => {
                            let before = list.entries().len();
                            let after = list.entries_existing().len();
                            (generation, before != after)
                        }
                        Request::Touch(progress, generation) => {
                            let path = std::path::absolute(&progress.path).unwrap_or(progress.path);
                            list.touch(&path, progress.position, progress.duration);
                            list.entries_existing();
                            (generation, true)
                        }
                        Request::Clear(generation) => {
                            list.clear();
                            (generation, true)
                        }
                        Request::Stop => break,
                    };
                    if changed && let Err(e) = list.save() {
                        eprintln!("lanterna: cannot save recent files: {e}");
                    }
                    on_list(generation, list.entries().to_vec());
                }
            })
            .map_err(|e| eprintln!("lanterna: cannot start the recent-files thread: {e}"))
            .ok()?;
        Some(Worker {
            tx,
            thread: Some(thread),
        })
    }

    pub fn send(&self, request: Request) {
        let _ = self.tx.send(request);
    }

    /// Asks the thread to stop after it has handled what was sent before, and hands back its handle
    /// so the caller joins it later, when other shutdown work has overlapped with the last save.
    pub fn stop(mut self) -> Option<JoinHandle<()>> {
        let _ = self.tx.send(Request::Stop);
        self.thread.take()
    }
}

#[cfg(test)]
mod tests;
