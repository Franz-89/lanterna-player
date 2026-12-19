//! The worker thread that runs the queued player commands.

use super::*;

// ---------------------------------------------------------------------------------------------
// Commands worker

pub(super) type Job = Box<dyn FnOnce(&Player) + Send>;

pub(super) struct QueuedJob {
    key: Option<&'static str>,
    run: Job,
}

#[derive(Default)]
pub(super) struct JobQueue {
    jobs: VecDeque<QueuedJob>,
    closed: bool,
}

/// Runs commands on one thread, in order. A keyed command (seeks while dragging, volume) replaces
/// the one with the same key that has not started yet.
pub(super) struct Worker {
    shared: Arc<(Mutex<JobQueue>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    pub(crate) fn start(player: Arc<Player>) -> Option<Worker> {
        let shared: Arc<(Mutex<JobQueue>, Condvar)> = Arc::default();
        let worker_shared = shared.clone();
        let thread = std::thread::Builder::new()
            .name("lanterna-commands".into())
            .spawn(move || {
                let (queue, wake) = &*worker_shared;
                loop {
                    let job = {
                        let mut q = lock(queue);
                        loop {
                            if let Some(job) = q.jobs.pop_front() {
                                break Some(job);
                            }
                            if q.closed {
                                break None;
                            }
                            q = wake.wait(q).unwrap_or_else(|e| e.into_inner());
                        }
                    };
                    match job {
                        Some(job) => (job.run)(&player),
                        None => return,
                    }
                }
            })
            .map_err(|e| eprintln!("lanterna: cannot start the command thread: {e}"))
            .ok()?;
        Some(Worker {
            shared,
            thread: Some(thread),
        })
    }

    pub(crate) fn enqueue(&self, key: Option<&'static str>, run: Job) {
        let (queue, wake) = &*self.shared;
        let mut q = lock(queue);
        if q.closed {
            return;
        }
        // The newer command replaces the older one with the same key and goes to the back, so it
        // keeps its order against unkeyed commands (seek A, seek +10, seek B must end at B + 10).
        if let Some(key) = key {
            q.jobs.retain(|j| j.key != Some(key));
        }
        q.jobs.push_back(QueuedJob { key, run });
        drop(q);
        wake.notify_one();
    }

    /// Drops the queued commands and tells the thread to stop after the one in progress.
    pub(crate) fn close(&self) {
        let (queue, wake) = &*self.shared;
        {
            let mut q = lock(queue);
            q.closed = true;
            q.jobs.clear();
        }
        wake.notify_one();
    }

    /// Waits for the thread to end.
    pub(crate) fn join(&mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
