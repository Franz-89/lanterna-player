//! The queue between the cast's worker threads and the GLib main loop.

use super::*;

/// Events are kept in order (only the newest position of a session is kept) and the main loop is woken once
/// for a burst.
#[derive(Default)]
struct Events {
    queue: Mutex<VecDeque<CastEvent>>,
    /// A wake-up is already on its way to the main loop.
    pending: AtomicBool,
}

type Handler = std::rc::Rc<dyn Fn(CastEvent)>;

thread_local! {
    /// What the main thread does with an event.
    static HANDLER: std::cell::RefCell<Option<Handler>> = const { std::cell::RefCell::new(None) };
}

/// Sets what the main thread does with the events (call on the main thread, once).
pub fn set_handler(handler: impl Fn(CastEvent) + 'static) {
    HANDLER.with(|s| *s.borrow_mut() = Some(std::rc::Rc::new(handler)));
}

/// Where the workers of a [`Cast`] push their events: from any thread; the handler runs on the main loop, never
/// inside the call.
pub(super) fn main_loop_sink() -> Sink {
    let events = Arc::new(Events::default());
    Arc::new(move |event| Events::push(&events, event))
}

impl Events {
    fn push(self: &Arc<Self>, event: CastEvent) {
        {
            let mut queue = lock(&self.queue);
            match queue.back_mut() {
                Some(last) if event.replaces(last) => *last = event,
                _ => queue.push_back(event),
            }
        }
        if !self.pending.swap(true, Ordering::SeqCst) {
            let me = Arc::clone(self);
            glib::idle_add_once(move || me.deliver());
        }
    }

    fn deliver(&self) {
        self.pending.store(false, Ordering::SeqCst);
        // Without a handler yet the events stay queued: the next push delivers them too.
        let Some(handler) = HANDLER.with(|s| s.borrow().clone()) else {
            return;
        };
        let events: Vec<CastEvent> = lock(&self.queue).drain(..).collect();
        for event in events {
            handler(event);
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
