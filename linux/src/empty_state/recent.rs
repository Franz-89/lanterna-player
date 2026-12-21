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

use lanterna_core::library::recent::{ContinuePolicy, continue_position};
use lanterna_core::{RecentEntry, RecentList};

pub use lanterna_core::library::recent::progress;

/// The name a recent file is listed under.
pub fn recent_name(path: &Path) -> String {
    lanterna_core::media::address::display_name(path)
}

/// Where "Continue watching" resumes the entry; `None` when it starts from the beginning.
pub fn resume_position(entry: &RecentEntry) -> Option<f64> {
    continue_position(entry, ContinuePolicy::default())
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
    lanterna_core::library::recent::continue_entries(entries, ContinuePolicy::default())
}

pub use lanterna_core::library::recent_tracker::{Progress, RecentTracker as Tracker};

/// Monotonic time for the tracker: the time since the first call.
pub fn now() -> Duration {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed()
}

// ---------------------------------------------------------------------------------------------
// The list on its worker thread

pub enum Request {
    Refresh(u64),
    Touch(Progress, u64),
    Clear(u64),
    Stop,
}

/// The path a recent entry is stored under: a file's absolute path, a network address as it is
/// (made absolute it would turn into a path under the current folder).
pub fn absolute_media_path(path: PathBuf) -> PathBuf {
    if lanterna_core::media::address::from_path(&path).is_some() {
        return path;
    }
    std::path::absolute(&path).unwrap_or(path)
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
                            // The list itself is not trimmed: files on a drive that is away stay in it.
                            (generation, false)
                        }
                        Request::Touch(progress, generation) => {
                            let path = absolute_media_path(progress.path);
                            list.touch(&path, progress.position, progress.duration);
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
                    on_list(generation, list.existing_entries());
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
