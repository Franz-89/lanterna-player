//! Finding TVs on the network: the device list and the search live in the core
//! (`lanterna_core::cast::discovery`); here the search runs on a worker thread from this PC's adapters.

use super::adapters::local_adapters;
use super::adapters::usable_addresses;
use super::job::CastEvent;
use crate::video::engine::{CoreEvent, Events};
use lanterna_core::cast::discovery::discover;
use lanterna_core::settings::KnownTv;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub use lanterna_core::cast::discovery::{CastDevice, KnownDevice, merge_devices};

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
            let guard = guard;
            let adapters = usable_addresses(&local_adapters());
            log::info!("cast: searching for TVs from {adapters:?}");
            let (devices, known) = discover(&adapters, &known, false);
            log::info!(
                "cast: found {} TV(s): {:?}",
                devices.len(),
                devices.iter().map(|d| d.name.as_str()).collect::<Vec<_>>()
            );
            // Cleared before the result is pushed (as on the other platforms): a search asked for
            // right after the list shows must not be refused.
            drop(guard);
            events.push(CoreEvent::Cast(CastEvent::Devices(devices, known)));
        });
    if let Err(e) = spawned {
        log::warn!("cast: cannot start the search thread: {e}");
        return false;
    }
    true
}

/// Clears the "searching" flag when dropped.
struct SearchGuard(Arc<AtomicBool>);

impl Drop for SearchGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}
