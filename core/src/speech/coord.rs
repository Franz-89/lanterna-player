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
    /// Stretches of generated text that were thrown away to be transcribed again (the entry's key and
    /// the range), oldest first. Kept across runs: a translation counts how many it has seen.
    redone: Vec<(String, f64, f64)>,
}

impl Feed {
    /// A generation run begins (its entry is not known yet). The number identifies the run.
    pub fn started(&self) -> u64 {
        let mut s = lock(&self.state);
        s.version += 1;
        s.run += 1;
        s.running = true;
        s.key = None;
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

    /// The generation threw away the text of `ranges` of the entry `key` and will transcribe them
    /// again (it settled the spoken language). A translation of that text must translate them again too.
    pub fn redone(&self, key: &str, ranges: &[(f64, f64)]) {
        if ranges.is_empty() {
            return;
        }
        let mut s = lock(&self.state);
        s.redone
            .extend(ranges.iter().map(|&(a, b)| (key.to_string(), a, b)));
        s.version += 1;
        self.changed.notify_all();
    }

    /// How many ranges have been reported by [`Self::redone`] so far.
    pub fn redone_len(&self) -> usize {
        lock(&self.state).redone.len()
    }

    /// The ranges of the entry `key` reported after the first `seen`, and the new count to pass next time.
    pub fn redone_since(&self, seen: usize, key: &str) -> (Vec<(f64, f64)>, usize) {
        let s = lock(&self.state);
        let ranges = s
            .redone
            .iter()
            .skip(seen)
            .filter(|(k, _, _)| k == key)
            .map(|&(_, a, b)| (a, b))
            .collect();
        (ranges, s.redone.len())
    }

    pub fn version(&self) -> u64 {
        lock(&self.state).version
    }

    /// Text of the entry `key` may still grow: a generation is alive and works on it (or has not said yet).
    pub fn active_for(&self, key: &str) -> bool {
        let s = lock(&self.state);
        s.running && s.key.as_deref().is_none_or(|k| k == key)
    }

    /// Waits until the version differs from `seen`, at most `timeout`. Returns the current version.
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
mod tests;
