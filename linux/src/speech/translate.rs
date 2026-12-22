//! One translation on its own thread: read the subtitles to translate, make sure the engine and
//! the model are there (both on this computer), then translate from the
//! playback position onwards, ten lines at a time, into a second cache entry that the window shows
//! as a track. Like the generation it never touches the player; it only sends [`TranslateEvent`]s.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use lanterna_core::speech::catalog::{self, Component, CpuCheck, TranslationChoice};
use lanterna_core::speech::generation::StartFailure;
use lanterna_core::speech::process::{
    PORT_ATTEMPTS, PortStartError, confirm_port_is_ours, generate_api_key, start_with_fresh_port,
};
use lanterna_core::speech::source::TrackSource;
use lanterna_core::speech::translate::TranslateFail;
use lanterna_core::speech::translation::{
    CalibrationRun, TranslationConfig, TranslationEvent, TranslationFailure, TranslationOutcome,
    TranslationPhase, TranslationRuntime, TranslationSource, run_cpu_calibration, run_translation,
};
use lanterna_core::speech::whisper::wait_ready;
use lanterna_core::speech::{ChatClient, HttpTransport, LocalHttp, SpeechError};

use super::gpu::{self, Hardware};
use super::logic;
use super::models::{self, CalibrationOutcome, CpuState, Placement, Plan, Why};
use super::procs::{Server, ServerSlot};
use super::{
    AskKind, Dirs, Events, Fail, Outcome, SpeechEvent, TFail, TOutcome, TPhase, TranslateEvent,
    ask_with, install,
};
use crate::i18n;
use crate::i18n::Key;
use lanterna_core::speech::coord::Feed;
use lanterna_core::speech::runtime::{self, Resolution, RuntimeKind};

mod backend;
mod cleanup;
mod cues;
mod session;
mod texts;

pub(crate) use backend::*;
use cleanup::*;
use cues::*;
use session::*;
pub(crate) use texts::*;

/// Where the lines to translate come from.
#[derive(Debug, Clone)]
pub enum Source {
    /// The generated subtitles of this cache entry: they grow while the translation follows them.
    Generated { key: String },
    /// A subtitle track, read once.
    Track(TrackSource),
}

/// What a translation needs; all of it is decided on the window thread.
pub struct Config {
    pub session: u64,
    /// Where the run reports, and asks its questions.
    pub events: Arc<Events>,
    pub media: PathBuf,
    pub duration: f64,
    pub ffmpeg: PathBuf,
    pub dirs: Dirs,
    /// Tests only: the loopback port of a fake chat server, used instead of starting `llama-server`.
    #[cfg(test)]
    pub test_server: Option<u16>,
    pub source: Source,
    /// Tells translations of different subtitle tracks of one file apart.
    pub source_tag: String,
    /// Target language code and its English name for the prompt.
    pub target: String,
    pub target_name: String,
    pub position: Arc<AtomicU64>,
    pub stop: Arc<AtomicBool>,
    pub slot: Arc<ServerSlot>,
    /// Says when the generated text grows and whether it still can.
    pub feed: Arc<Feed>,
    /// Copy the finished subtitles next to the video (the setting when the run started).
    pub save_next_to_video: bool,
    /// Only gets the engine and the model ready (the question, the download) and ends: the opt-in
    /// of the automatic translation, before there is anything to translate.
    pub setup_only: bool,
    /// A background resumption must never ask, even if a model disappeared.
    pub silent: bool,
    /// The translation model the user chose (or automatic) and the hardware it is chosen from.
    pub choice: TranslationChoice,
    pub hardware: Arc<Hardware>,
    /// The saved verdict of the processor check, if there is one.
    pub cpu_check: Option<CpuCheck>,
    /// Run the processor check again even when a verdict was saved.
    pub force_calibration: bool,
}

#[cfg(test)]
pub use lanterna_core::speech::cache::translation_cache_tag as cache_tag;

/// Finds the saved SRT of this translation when its cache entry has lines, and whether it covers the
/// whole file. Reads the disk: not for the window thread.
pub fn check_cache(
    dirs: &Dirs,
    media: &Path,
    target: &str,
    source_tag: &str,
    duration: f64,
) -> Option<(PathBuf, bool)> {
    lanterna_core::speech::cache::lookup_translation(
        &dirs.subtitles,
        media,
        target,
        source_tag,
        duration,
    )
}

pub fn spawn(cfg: Config) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("lanterna-translate".into())
        .spawn(move || {
            let (events, session, slot) =
                (Arc::clone(&cfg.events), cfg.session, Arc::clone(&cfg.slot));
            // A panic must still end the run: the window waits for this event.
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&cfg)))
                .unwrap_or_else(|_| {
                    log::error!("translate: run {session} panicked");
                    TOutcome::Failed(TFail::Unknown)
                });
            slot.kill();
            log::info!("translate: run {session} ended: {outcome:?}");
            events.push(SpeechEvent::Translate(TranslateEvent::Finished {
                session,
                outcome,
            }));
        })?;
    Ok(())
}

fn send(cfg: &Config, event: TranslateEvent) {
    cfg.events.push(SpeechEvent::Translate(event));
}

fn phase(cfg: &Config, phase: TPhase) {
    send(
        cfg,
        TranslateEvent::Phase {
            session: cfg.session,
            phase,
        },
    );
}

fn stopped(cfg: &Config) -> bool {
    cfg.stop.load(Ordering::SeqCst)
}

/// A question of this run: `true` when the user agreed.
fn ask(cfg: &Config, text: String, kind: AskKind, link: Option<String>) -> bool {
    ask_with(
        &cfg.events,
        cfg.session,
        text,
        (kind, link),
        true,
        &cfg.stop,
    )
}

#[cfg(test)]
mod tests;
