//! TV casting for the Mac app: the list of TVs found on the network, the start-up flow (encoders,
//! controller) on worker threads, and the decisions about what a stream of TV reports means for the
//! window (the "cast mode" state machine).
//!
//! The cast mode itself is the core's (`lanterna_core::cast::session`). Here it sits behind one lock, since its
//! workers report from their own threads, and what comes out goes to the Swift observer ([`CastObserver`]),
//! which hops to the main thread. Swift never holds cast state of its own beyond the last [`CastSnapshot`].

use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use lanterna_core as lc;
use lc::cast::session::Input;
use lc::cast::{CastPrefs, Quality};
use lc::settings::KnownTv as CoreKnownTv;

use crate::Player;
use crate::sync::lock_unpoisoned;

pub(crate) mod devices;
mod machine;
mod outbox;
mod state;
mod types;

use outbox::Outbox;
pub(crate) use state::*;
pub use types::*;

// ---------------------------------------------------------------------------------------------
// The object Swift holds
// ---------------------------------------------------------------------------------------------

/// Finds the TVs on the network and casts the open file to one of them. One per window.
#[derive(uniffi::Object)]
pub struct CastCoordinator {
    shared: Arc<Shared>,
}

impl CastCoordinator {
    /// Like [`CastCoordinator::new`] but searching from `adapters` instead of this Mac's interfaces
    /// (tests search from none: only the remembered TVs are probed).
    pub fn with_adapters(
        observer: Arc<dyn CastObserver>,
        ffmpeg_path: Option<String>,
        adapters: Vec<Ipv4Addr>,
    ) -> Arc<CastCoordinator> {
        let adapters = Arc::new(move || adapters.clone());
        Arc::new(CastCoordinator {
            shared: Shared::new(observer, ffmpeg_path.map(PathBuf::from), adapters),
        })
    }
}

#[uniffi::export]
impl CastCoordinator {
    /// `ffmpeg_path` is the `ffmpeg` to convert files with (`None` when there is none: files the TV
    /// plays as they are still work).
    #[uniffi::constructor]
    pub fn new(
        observer: Arc<dyn CastObserver>,
        ffmpeg_path: Option<String>,
    ) -> Arc<CastCoordinator> {
        let adapters = Arc::new(devices::search_addresses);
        Arc::new(CastCoordinator {
            shared: Shared::new(observer, ffmpeg_path.map(PathBuf::from), adapters),
        })
    }

    /// Searches for TVs (and probes the remembered ones) unless a search is running. The result comes
    /// through the observer. True when a search started.
    pub fn search(&self, known: Vec<KnownTv>) -> bool {
        self.shared
            .search(known.into_iter().map(Into::into).collect())
    }

    pub fn snapshot(&self) -> CastSnapshot {
        self.shared.snapshot()
    }

    /// Whether the conversion of files is possible: an `ffmpeg` that runs and has a video encoder.
    /// Known once the first cast has probed the encoders.
    pub fn encoders_known_missing(&self) -> bool {
        self.shared.cannot_burn_subtitles()
    }

    /// Casts the open file. False when a cast is running or the TV is gone from the list.
    pub fn start(&self, player: Arc<Player>, request: CastRequest) -> bool {
        self.shared.start(Arc::clone(&player.inner), request)
    }

    /// Another audio or subtitle track was chosen: plays again from where the TV is.
    pub fn recast(&self, audio_track: Option<i64>, sub_track: Option<i64>, keep_sub_style: bool) {
        self.shared.recast(audio_track, sub_track, keep_sub_style);
    }

    pub fn stop(&self) {
        self.shared.input(Input::Stop);
    }

    /// Tells whether another file is being opened: a cast that ends meanwhile does not pause that file.
    pub fn set_opening(&self, opening: bool) {
        self.shared.set_opening(opening);
    }

    /// A file finished loading: when it is not the one being cast, the TV stops and the cast mode ends.
    pub fn file_loaded(&self, path: String) {
        self.shared.file_loaded(&path);
    }

    /// The file ended on the TV and the app is about to open the next one for the same TV: the player
    /// opens it without playing. False when that TV is not in the list any more.
    pub fn next_file_follows(&self) -> bool {
        self.shared.next_file_follows()
    }

    /// The TV that gets the file that has just loaded: start a cast of it there.
    pub fn tv_for_next(&self) -> Option<u64> {
        self.shared.tv_for_next()
    }

    /// That file went to the TV, or did not: the player is free again.
    pub fn next_file_done(&self) {
        self.shared.next_file_done();
    }

    pub fn play(&self) {
        self.shared.input(Input::Play);
    }

    pub fn pause(&self) {
        self.shared.input(Input::Pause);
    }

    pub fn toggle_pause(&self) {
        self.shared.input(Input::TogglePause);
    }

    pub fn seek(&self, secs: f64) {
        self.shared.input(Input::SeekTo(secs));
    }

    /// Jumps `secs` (negative goes back) from where the TV is now, not from the last snapshot.
    pub fn seek_by(&self, secs: f64) {
        self.shared.input(Input::SeekBy(secs));
    }

    pub fn set_volume(&self, volume: f64) {
        self.shared.input(Input::SetVolume(volume));
    }

    pub fn toggle_mute(&self) {
        self.shared.input(Input::ToggleMute);
    }

    /// Stops the TV and closes everything, waiting a few seconds at most. Call before the process exits.
    pub fn shutdown(&self) {
        self.shared.shutdown();
    }
}

#[cfg(test)]
mod tests;
