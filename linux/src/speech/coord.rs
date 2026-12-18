//! What the worker threads of the speech features agree on: who may write a cache entry, and how a
//! translation learns that the generated text it follows has grown (or will not grow any more).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The newest run that claimed each cache entry. A run that was stopped, or that a newer run for the
/// same entry has replaced, can no longer write: it never overwrites what the new run saved.
static CURRENT: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);
static NEXT: AtomicU64 = AtomicU64::new(1);

/// A run's right to write one cache entry.
#[derive(Debug)]
pub struct Claim {
    key: String,
    id: u64,
}

impl Claim {
    /// Makes this run the writer of `key`; any earlier run of the entry loses the right.
    pub fn new(key: &str) -> Claim {
        let id = NEXT.fetch_add(1, Ordering::SeqCst);
        lock(&CURRENT)
            .get_or_insert_with(HashMap::new)
            .insert(key.to_string(), id);
        Claim {
            key: key.to_string(),
            id,
        }
    }

    /// Runs `write` while nobody else can take the entry over, unless `stop` is set or a newer run has the
    /// entry; then it does not run and the answer is `None`. A new run's [`Claim::new`] waits for a write
    /// that is under way, so two writes of one entry never interleave.
    pub fn write<T>(&self, stop: &AtomicBool, write: impl FnOnce() -> T) -> Option<T> {
        let guard = lock(&CURRENT);
        let mine = guard.as_ref().and_then(|m| m.get(&self.key)) == Some(&self.id);
        (mine && !stop.load(Ordering::SeqCst)).then(write)
    }
}

/// What the generation tells the translations that follow its text.
#[derive(Debug, Default)]
pub struct Feed {
    state: Mutex<FeedState>,
    changed: Condvar,
}

#[derive(Debug, Default)]
struct FeedState {
    /// Counts the chunks added and the starts and ends of runs.
    version: u64,
    /// The newest generation run; an older one that ends later must not end this one.
    run: u64,
    /// A generation is alive; `key` names its cache entry once it knows it.
    running: bool,
    key: Option<String>,
}

impl Feed {
    /// A generation run begins (its entry is not known yet). The number identifies the run.
    pub fn started(&self) -> u64 {
        let mut s = lock(&self.state);
        *s = FeedState {
            version: s.version + 1,
            run: s.run + 1,
            running: true,
            key: None,
        };
        self.changed.notify_all();
        s.run
    }

    /// The generation `run` works on the entry `key`.
    pub fn entry(&self, run: u64, key: &str) {
        let mut s = lock(&self.state);
        if s.run == run {
            s.key = Some(key.to_string());
            s.version += 1;
            self.changed.notify_all();
        }
    }

    /// The generation added a chunk.
    pub fn grew(&self) {
        lock(&self.state).version += 1;
        self.changed.notify_all();
    }

    /// The generation `run` is over; a newer run is not touched.
    pub fn ended(&self, run: u64) {
        let mut s = lock(&self.state);
        if s.run == run {
            s.running = false;
            s.version += 1;
            self.changed.notify_all();
        }
    }

    #[allow(
        dead_code,
        reason = "used by the translation of subtitles, which plugs in here"
    )]
    pub fn version(&self) -> u64 {
        lock(&self.state).version
    }

    /// Text of the entry `key` may still grow: a generation is alive and works on it (or has not said yet).
    #[allow(
        dead_code,
        reason = "used by the translation of subtitles, which plugs in here"
    )]
    pub fn active_for(&self, key: &str) -> bool {
        let s = lock(&self.state);
        s.running && s.key.as_deref().is_none_or(|k| k == key)
    }

    /// Waits until the version differs from `seen`, at most `timeout`. Returns the current version.
    #[allow(
        dead_code,
        reason = "used by the translation of subtitles, which plugs in here"
    )]
    pub fn wait_change(&self, seen: u64, timeout: Duration) -> u64 {
        let guard = lock(&self.state);
        let (guard, _) = self
            .changed
            .wait_timeout_while(guard, timeout, |s| s.version == seen)
            .unwrap_or_else(|e| e.into_inner());
        guard.version
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Instant;

    #[test]
    fn only_the_newest_run_of_an_entry_writes_and_a_stopped_one_never_does() {
        let stop = AtomicBool::new(false);
        let old = Claim::new("entry-a");
        assert_eq!(old.write(&stop, || 1), Some(1));
        let new = Claim::new("entry-a");
        assert_eq!(old.write(&stop, || 2), None, "superseded");
        assert_eq!(new.write(&stop, || 3), Some(3));
        let other = Claim::new("entry-b");
        assert_eq!(other.write(&stop, || 4), Some(4), "entries are independent");
        assert_eq!(new.write(&stop, || 5), Some(5));
        stop.store(true, Ordering::SeqCst);
        assert_eq!(new.write(&stop, || 6), None, "stopped");
    }

    #[test]
    fn a_new_run_waits_for_a_write_in_progress() {
        let stop = Arc::new(AtomicBool::new(false));
        let old = Claim::new("entry-c");
        let (started, finished) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );
        let (s, f, st) = (
            Arc::clone(&started),
            Arc::clone(&finished),
            Arc::clone(&stop),
        );
        let writer = std::thread::spawn(move || {
            old.write(&st, || {
                s.store(true, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(200));
                f.store(true, Ordering::SeqCst);
            })
        });
        while !started.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let _new = Claim::new("entry-c");
        assert!(
            finished.load(Ordering::SeqCst),
            "the claim came after the write ended"
        );
        assert!(writer.join().unwrap().is_some());
    }

    #[test]
    fn the_feed_wakes_a_waiter_and_tells_whether_the_text_can_still_grow() {
        let feed = Arc::new(Feed::default());
        assert!(!feed.active_for("k"));
        let first = feed.started();
        assert!(
            feed.active_for("k"),
            "a run that has not named its entry yet may be the one"
        );
        feed.entry(first, "other");
        assert!(!feed.active_for("k") && feed.active_for("other"));
        feed.entry(first, "k");
        let seen = feed.version();
        let waker = Arc::clone(&feed);
        let thread = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            waker.grew();
        });
        let began = Instant::now();
        let now = feed.wait_change(seen, Duration::from_secs(10));
        assert!(now > seen && began.elapsed() < Duration::from_secs(5));
        thread.join().unwrap();
        assert_eq!(
            feed.wait_change(now, Duration::from_millis(50)),
            now,
            "nothing happened: the wait times out"
        );
        // A run that ends after a newer one began does not end the newer one.
        let second = feed.started();
        feed.ended(first);
        assert!(feed.active_for("k"));
        feed.ended(second);
        assert!(!feed.active_for("k"));
    }
}
