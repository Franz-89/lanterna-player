//! What the speech worker threads use to talk to an application's window: an ordered queue of
//! events that wakes the window once per burst, the single-use reply of a yes/no question, and the
//! counter of file loads that tells a job started for one file to do nothing for the next. It also
//! counts the questions on screen.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Counts the loads of files. A job that was started for one file must do nothing when another
/// file has been loaded since: it compares the number it was started with.
static FILE_SESSION: AtomicU64 = AtomicU64::new(0);

/// The number of the file load that is current.
pub fn file_session() -> u64 {
    FILE_SESSION.load(Ordering::SeqCst)
}

/// A file is being loaded, or finished loading: everything started for the one before is stale.
pub fn file_changed() -> u64 {
    FILE_SESSION.fetch_add(1, Ordering::SeqCst) + 1
}

/// The queue between the worker threads and the window: events keep their order, and the window
/// is woken once for a burst. The application sets the waker; tests read the queue directly.
pub struct EventQueue<E> {
    queue: Mutex<VecDeque<E>>,
    /// A wake-up is already on its way.
    pending: AtomicBool,
    waker: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
}

impl<E> Default for EventQueue<E> {
    fn default() -> Self {
        EventQueue {
            queue: Mutex::new(VecDeque::new()),
            pending: AtomicBool::new(false),
            waker: Mutex::new(None),
        }
    }
}

impl<E> EventQueue<E> {
    pub fn new() -> Arc<EventQueue<E>> {
        Arc::new(EventQueue::default())
    }

    /// What to do when events are waiting (it must not run them inside the call: see
    /// [`EventQueue::take`]). Events queued before are announced at once.
    pub fn set_waker(&self, waker: impl Fn() + Send + Sync + 'static) {
        *lock(&self.waker) = Some(Box::new(waker));
        // Looked at only now: what was queued earlier found no waker to call.
        if !lock(&self.queue).is_empty() {
            self.wake();
        }
    }

    /// Queues an event from any thread.
    pub fn push(&self, event: E) {
        lock(&self.queue).push_back(event);
        self.wake();
    }

    fn wake(&self) {
        // Without a waker nothing is announced: `set_waker` announces what is queued by then.
        if let Some(waker) = lock(&self.waker).as_ref()
            && !self.pending.swap(true, Ordering::SeqCst)
        {
            waker();
        }
    }

    /// Everything queued so far, oldest first.
    pub fn take(&self) -> Vec<E> {
        self.pending.store(false, Ordering::SeqCst);
        lock(&self.queue).drain(..).collect()
    }
}

/// The answering end of a yes/no question: shared by clones, and only the first answer counts. A
/// question whose every holder is dropped unanswered counts as "no" for the one waiting.
#[derive(Clone)]
pub struct ReplySender(Arc<Mutex<Option<Sender<bool>>>>);

impl ReplySender {
    /// A new reply slot and the end the asking thread waits on (see [`await_reply`]).
    pub fn channel() -> (ReplySender, Receiver<bool>) {
        let (tx, rx) = channel();
        (ReplySender(Arc::new(Mutex::new(Some(tx)))), rx)
    }

    /// Gives the answer to the thread that waits for it. Only the first answer counts.
    pub fn answer(&self, yes: bool) {
        if let Some(reply) = lock(&self.0).take() {
            let _ = reply.send(yes);
        }
    }

    /// Both are the same question.
    pub fn same(&self, other: &ReplySender) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// The questions of the runs that wait for their answer. An application is one window.
static OPEN_QUESTIONS: AtomicUsize = AtomicUsize::new(0);

/// Whether a run waits for the answer to a question.
pub(super) fn question_open() -> bool {
    OPEN_QUESTIONS.load(Ordering::SeqCst) > 0
}

/// A question of a run is on screen for as long as this lives.
#[cfg(feature = "pinned-download")]
pub(super) struct QuestionOpen;

#[cfg(feature = "pinned-download")]
impl QuestionOpen {
    pub(super) fn new() -> QuestionOpen {
        OPEN_QUESTIONS.fetch_add(1, Ordering::SeqCst);
        QuestionOpen
    }
}

#[cfg(feature = "pinned-download")]
impl Drop for QuestionOpen {
    fn drop(&mut self) {
        OPEN_QUESTIONS.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Waits for the answer of a question, giving up (with "no") as soon as `stop` is set or the
/// window drops the question. A "yes" that arrives after `stop` was set is a "no" too.
pub fn await_reply(reply: Receiver<bool>, stop: &AtomicBool) -> bool {
    loop {
        match reply.recv_timeout(Duration::from_millis(100)) {
            Ok(answer) => return answer && !stop.load(Ordering::SeqCst),
            Err(RecvTimeoutError::Timeout) if stop.load(Ordering::SeqCst) => return false,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
}

#[cfg(test)]
mod tests;
