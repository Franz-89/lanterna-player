//! TV casting for the Mac app: the list of TVs found on the network, the start-up flow (encoders,
//! controller) on worker threads, and the decisions about what a stream of TV reports means for the
//! window (the "cast mode" state machine).
//!
//! This is the Mac counterpart of `windows/src/cast.rs` and `windows/src/cast/cast_ui.rs`, with the
//! Windows-only parts left out (the firewall flow, the adapter list from `GetAdaptersAddresses`) and
//! the Mac ones put in (`getifaddrs`). The Windows app keeps its state in the UI thread and gets
//! events through a queue; here every event is applied under one lock and the result is handed to the
//! Swift observer ([`CastObserver`]), which hops to the main thread. Swift never holds cast state of
//! its own beyond the last [`CastSnapshot`].

use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use lanterna_core as lc;
use lc::cast::jobs;
use lc::cast::{
    CastController, CastError, CastPrefs, CastSource, ControllerConfig, EncoderCaps,
    FfmpegObserver, Quality, Reason, Renderer,
};
use lc::settings::KnownTv as CoreKnownTv;

use crate::Player;

mod commands;
pub(crate) mod devices;
mod machine;
mod state;
mod types;
mod workers;

pub use devices::*;
pub use machine::*;
pub(crate) use state::*;
pub use types::*;
use workers::*;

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
        let ffmpeg = ffmpeg_path.map_or_else(
            || PathBuf::from("/nonexistent/lanterna-ffmpeg"),
            PathBuf::from,
        );
        Arc::new(CastCoordinator {
            shared: Shared::new(observer, ffmpeg, Box::new(move || adapters.clone())),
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
        let ffmpeg = ffmpeg_path.map_or_else(
            || PathBuf::from("/nonexistent/lanterna-ffmpeg"),
            PathBuf::from,
        );
        let adapters: Box<dyn Fn() -> Vec<Ipv4Addr> + Send + Sync> =
            Box::new(|| usable_addresses(&local_adapters()));
        Arc::new(CastCoordinator {
            shared: Shared::new(observer, ffmpeg, adapters),
        })
    }

    /// Searches for TVs (and probes the remembered ones) unless a search is running. The result comes
    /// through the observer. True when a search started.
    pub fn search(&self, known: Vec<KnownTv>) -> bool {
        self.shared
            .spawn_search(known.into_iter().map(Into::into).collect())
    }

    pub fn snapshot(&self) -> CastSnapshot {
        self.shared.snapshot()
    }

    /// Whether the conversion of files is possible: an `ffmpeg` that runs and has a video encoder.
    /// Known once the first cast has probed the encoders.
    pub fn encoders_known_missing(&self) -> bool {
        self.shared.encoders.get().is_some_and(|caps| !caps.h264)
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
        self.shared.stop();
    }

    /// Another file is being opened: stops the TV and ends the cast mode (resuming as it was).
    pub fn leave(&self) {
        self.shared.leave();
    }

    pub fn play(&self) {
        self.shared.play();
    }

    pub fn pause(&self) {
        self.shared.pause();
    }

    pub fn toggle_pause(&self) {
        self.shared.toggle_pause();
    }

    pub fn seek(&self, secs: f64) {
        self.shared.seek(secs);
    }

    pub fn set_volume(&self, volume: f64) {
        self.shared.set_volume(volume);
    }

    pub fn toggle_mute(&self) {
        self.shared.toggle_mute();
    }

    /// Stops the TV and closes everything, waiting a few seconds at most. Call before the process exits.
    pub fn shutdown(&self) {
        self.shared.shutdown();
    }
}

#[cfg(test)]
mod tests;
