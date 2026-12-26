//! The queue between worker threads and an application's window: events keep their order, and the
//! window is woken once for a burst.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::common::util::lock;

/// The queue between the worker threads and the window: events keep their order, and the window
/// is woken once for a burst. The application sets the waker; tests read the queue directly.
pub struct EventQueue<E> {
    pub(crate) queue: Mutex<VecDeque<E>>,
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
