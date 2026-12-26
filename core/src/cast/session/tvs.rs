//! The list of TVs and the search that fills it.

use super::events::{CastEvent, Sink};
use crate::cast::discovery::{CastDevice, KnownDevice, discover, merge_devices};
use crate::settings::KnownTv;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// A TV of the list, as the menus show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedTv {
    /// Stable for the run.
    pub id: u64,
    pub name: String,
    /// Empty when it adds nothing to the name.
    pub model: String,
}

pub struct Tvs {
    devices: Vec<KnownDevice>,
    next_id: u64,
    searching: Arc<AtomicBool>,
    last_search: Option<Instant>,
}

impl Default for Tvs {
    fn default() -> Tvs {
        Tvs {
            devices: Vec::new(),
            next_id: 1,
            searching: Arc::new(AtomicBool::new(false)),
            last_search: None,
        }
    }
}

impl Tvs {
    pub fn is_empty(&self) -> bool {
        self.devices.is_empty()
    }

    /// Sorted by name.
    pub fn list(&self) -> Vec<ListedTv> {
        let mut out: Vec<ListedTv> = self
            .devices
            .iter()
            .map(|k| ListedTv {
                id: k.id,
                name: k.device.name.clone(),
                model: k.device.model.clone(),
            })
            .collect();
        out.sort_by_key(|tv| tv.name.to_lowercase());
        out
    }

    pub fn device(&self, id: u64) -> Option<&CastDevice> {
        self.devices.iter().find(|k| k.id == id).map(|k| &k.device)
    }

    pub(super) fn id_of(&self, key: &str) -> Option<u64> {
        let known = self.devices.iter().find(|k| k.device.key == key)?;
        Some(known.id)
    }

    pub fn is_searching(&self) -> bool {
        self.searching.load(Ordering::SeqCst)
    }

    /// No search has started in the last `age`.
    pub fn search_is_older_than(&self, age: Duration) -> bool {
        self.last_search.is_none_or(|t| t.elapsed() >= age)
    }

    pub fn never_searched(&self) -> bool {
        self.last_search.is_none()
    }

    /// Takes in the result of a search ([`CastEvent::Devices`]).
    pub fn found(&mut self, found: Vec<CastDevice>) {
        let before = self.devices.len();
        merge_devices(&mut self.devices, found, Instant::now(), &mut self.next_id);
        if self.devices.len() != before {
            log::info!("cast: {} TV(s) known", self.devices.len());
        }
    }

    /// Searches on a worker thread, from the addresses `from` gives there, unless a search is running. The
    /// result comes to `sink`. `probe_without_addresses`: see [`discover`]. True when a search started.
    pub fn search(
        &mut self,
        known: Vec<KnownTv>,
        probe_without_addresses: bool,
        from: impl FnOnce() -> Vec<Ipv4Addr> + Send + 'static,
        sink: Sink,
    ) -> bool {
        if self.searching.swap(true, Ordering::SeqCst) {
            return false;
        }
        // The guard clears the flag on every path: a normal end, a panic, or a thread that never
        // started (the closure is dropped with it).
        let guard = SearchGuard(Arc::clone(&self.searching));
        let spawned = std::thread::Builder::new()
            .name("lanterna-cast-search".into())
            .spawn(move || {
                let guard = guard;
                let addresses = from();
                log::info!("cast: searching for TVs from {addresses:?}");
                let (devices, known) = discover(&addresses, &known, probe_without_addresses);
                log::info!(
                    "cast: found {} TV(s): {:?}",
                    devices.len(),
                    devices.iter().map(|d| d.name.as_str()).collect::<Vec<_>>()
                );
                // Before the result: a search asked for right after the list shows must not be refused.
                drop(guard);
                sink(CastEvent::Devices(devices, known));
            });
        if let Err(e) = spawned {
            log::warn!("cast: cannot start the search thread: {e}");
            return false;
        }
        self.last_search = Some(Instant::now());
        true
    }
}

/// Clears the "searching" flag when dropped.
struct SearchGuard(Arc<AtomicBool>);

impl Drop for SearchGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn one_search_at_a_time_and_the_flag_is_down_when_the_result_comes() {
        let mut tvs = Tvs::default();
        assert!(tvs.search_is_older_than(Duration::ZERO));
        let (tx, rx) = channel();
        let searching = Arc::clone(&tvs.searching);
        let sink: Sink = Arc::new(move |event| {
            tx.send((event, searching.load(Ordering::SeqCst))).unwrap();
        });
        let (go, wait) = channel::<()>();
        let from = move || {
            let _ = wait.recv();
            Vec::new()
        };
        assert!(tvs.search(Vec::new(), false, from, Arc::clone(&sink)));
        assert!(tvs.is_searching());
        assert!(!tvs.search(Vec::new(), false, Vec::new, Arc::clone(&sink)));
        assert!(!tvs.search_is_older_than(Duration::from_secs(60)));
        go.send(()).unwrap();
        let (event, still_searching) = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(matches!(event, CastEvent::Devices(d, k) if d.is_empty() && k.is_empty()));
        assert!(!still_searching);
    }
}
