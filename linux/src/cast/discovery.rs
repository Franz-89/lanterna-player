//! Finding the TVs: the device list and the search live in the core
//! (`lanterna_core::cast::discovery`); here the search runs on a worker thread from this
//! computer's usable interfaces.

use super::*;
use lanterna_core::cast::discovery::discover;

pub(crate) use lanterna_core::cast::discovery::{CastDevice, KnownDevice, merge_devices};

/// Starts a search on a worker thread unless one is running. Returns true when it started.
pub fn spawn_search(
    events: &Arc<Events>,
    searching: &Arc<AtomicBool>,
    known: Vec<KnownTv>,
) -> bool {
    if searching.swap(true, Ordering::SeqCst) {
        return false;
    }
    // The guard clears the flag on every path: a normal end, a panic, or a thread that never started
    // (the closure is dropped with it).
    let guard = SearchGuard(Arc::clone(searching));
    let events = Arc::clone(events);
    let spawned = std::thread::Builder::new()
        .name("lanterna-cast-search".into())
        .spawn(move || {
            let interfaces = search_addresses();
            log::info!("cast: searching for TVs from {interfaces:?}");
            let (devices, known) = discover(&interfaces, &known, false);
            log::info!(
                "cast: found {} TV(s): {:?}",
                devices.len(),
                devices.iter().map(|d| d.name.as_str()).collect::<Vec<_>>()
            );
            // The flag goes down first, so the list the main loop builds on this event is not "searching".
            drop(guard);
            events.push(CastEvent::Devices(devices, known));
        });
    if let Err(e) = spawned {
        log::warn!("cast: cannot start the search thread: {e}");
        return false;
    }
    true
}

/// Clears the "searching" flag when dropped.
pub(super) struct SearchGuard(Arc<AtomicBool>);

impl Drop for SearchGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}
