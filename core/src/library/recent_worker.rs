//! The thread that owns `recent.json` while an app runs, and the clock the progress tracker uses.
//!
//! The list lives on a thread of its own because even normalising a path can touch a network
//! drive. Every answer carries the generation of the request, so a list that was cleared meanwhile
//! is not shown again.

use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::recent::{RecentEntry, RecentList};
use super::recent_tracker::Progress;

/// Monotonic time for the tracker: the time since the first call.
pub fn now() -> Duration {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed()
}

/// The path a recent entry is stored under: a file's absolute path, a network address as it is
/// (made absolute it would turn into a path under the current folder).
pub fn absolute_media_path(path: PathBuf) -> PathBuf {
    if crate::media::address::from_path(&path).is_some() {
        return path;
    }
    std::path::absolute(&path).unwrap_or(path)
}

/// What the app asks of the list; the number is the generation the answer carries.
pub enum Request {
    Refresh(u64),
    Touch(Progress, u64),
    Clear(u64),
    Stop,
}

pub struct Worker {
    tx: Sender<Request>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    /// `on_list` is called on the worker thread with the list after each request; `on_stop` once
    /// when the thread ends. `None` when the thread cannot start.
    pub fn start(
        dir: PathBuf,
        on_list: impl Fn(u64, Vec<RecentEntry>) + Send + 'static,
        on_stop: impl FnOnce() + Send + 'static,
    ) -> Option<Worker> {
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("lanterna-recent".into())
            .spawn(move || {
                let mut list = RecentList::load(&dir);
                while let Ok(request) = rx.recv() {
                    let (generation, changed) = match request {
                        // The list itself is not trimmed: files on a drive that is away stay in it.
                        Request::Refresh(generation) => (generation, false),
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
                        log::warn!("cannot save recent files: {e}");
                    }
                    on_list(generation, list.existing_entries());
                }
                on_stop();
            })
            .map_err(|e| log::warn!("cannot start the recent-files thread: {e}"))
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
    /// so the caller can join it later, once other shutdown work has overlapped with the last save.
    /// `None` when the thread is already gone.
    pub fn stop(mut self) -> Option<JoinHandle<()>> {
        self.tx.send(Request::Stop).ok()?;
        self.thread.take()
    }
}

#[cfg(test)]
mod tests;
