//! Things to tell the observer, in the order they happened.

use super::*;
use std::collections::VecDeque;

/// Filled with the lock of the cast mode held, so in the order things happened; emptied without it, by one
/// thread at a time. Several workers report at once: were each to call the observer for itself, "play the new
/// file" could overtake the end of the cast it follows.
pub(super) struct Outbox<T>(Mutex<Inner<T>>);

struct Inner<T> {
    queue: VecDeque<T>,
    delivering: bool,
}

impl<T> Default for Outbox<T> {
    fn default() -> Self {
        Outbox(Mutex::new(Inner {
            queue: VecDeque::new(),
            delivering: false,
        }))
    }
}

impl<T> Outbox<T> {
    pub(super) fn push(&self, item: T) {
        lock_unpoisoned(&self.0).queue.push_back(item);
    }

    /// Hands everything queued to `tell`, also what is queued meanwhile. Does nothing when another thread is at
    /// it: that one takes these too.
    pub(super) fn deliver(&self, tell: impl Fn(T)) {
        {
            let mut inner = lock_unpoisoned(&self.0);
            if inner.delivering {
                return;
            }
            inner.delivering = true;
        }
        // Also when `tell` panics: the next delivery goes on with the rest.
        let over = Over(self);
        loop {
            let item = {
                let mut inner = lock_unpoisoned(&self.0);
                match inner.queue.pop_front() {
                    Some(item) => item,
                    None => {
                        // In the same step as the look: nothing queued after it is left behind.
                        inner.delivering = false;
                        break;
                    }
                }
            };
            tell(item);
        }
        std::mem::forget(over);
    }
}

struct Over<'a, T>(&'a Outbox<T>);

impl<T> Drop for Over<'_, T> {
    fn drop(&mut self) {
        lock_unpoisoned(&self.0.0).delivering = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn a_later_thing_never_overtakes_an_earlier_one() {
        let outbox = Outbox::default();
        let told = Mutex::new(Vec::new());
        let (began, wait_begin) = channel();
        let (go, wait_go) = channel::<()>();
        std::thread::scope(|scope| {
            let (outbox, told) = (&outbox, &told);
            outbox.push("left");
            scope.spawn(move || {
                outbox.deliver(|item| {
                    if item == "left" {
                        // This thread is slow on its way to the observer.
                        began.send(()).unwrap();
                        wait_go.recv().unwrap();
                    }
                    told.lock().unwrap().push(item);
                });
            });
            wait_begin.recv().unwrap();
            // Another worker, meanwhile.
            outbox.push("play the new file");
            outbox.deliver(|item| told.lock().unwrap().push(item));
            assert!(told.lock().unwrap().is_empty());
            go.send(()).unwrap();
        });
        assert_eq!(*told.lock().unwrap(), ["left", "play the new file"]);
    }

    #[test]
    fn an_observer_that_panics_does_not_stop_the_rest() {
        let outbox = Outbox::default();
        outbox.push(1);
        outbox.push(2);
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            outbox.deliver(|_| panic!("observer"));
        }));
        assert!(failed.is_err());
        let told = Mutex::new(Vec::new());
        outbox.deliver(|item| told.lock().unwrap().push(item));
        assert_eq!(*told.lock().unwrap(), [2]);
    }
}
