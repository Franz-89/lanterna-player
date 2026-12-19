//! One translation on its own thread: read the subtitles to translate, make sure the engine and
//! the model are there (both on this computer), then translate from the
//! playback position onwards, ten lines at a time, into a second cache entry that the window shows
//! as a track. Like the generation it never touches the player; it only sends [`TranslateEvent`]s.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use lanterna_core::speech::catalog::{self, Component, CpuCheck, TranslationChoice};
use lanterna_core::speech::planner::{self, PlanRequest, merge_ranges};
use lanterna_core::speech::source::{CANCELLED, TrackSource, load_cues_cancellable};
use lanterna_core::speech::translate::CONTEXT_LINES;
use lanterna_core::speech::whisper::wait_ready;
use lanterna_core::speech::{
    ChatClient, Cue, HttpTransport, LocalHttp, SubtitleCache, cache_key, cache_key_for_file,
};

use super::gpu::{self, Hardware};
use super::logic::{self, IDLE_STOP_SECS};
use super::models::{self, CalibrationOutcome, CpuState, Placement, Plan, Why};
use super::procs::{Server, ServerSlot, free_port};
use super::{
    AskKind, Dirs, Events, Fail, Outcome, SpeechEvent, TFail, TOutcome, TPhase, TranslateEvent,
    ask_with, install,
};
use crate::i18n;
use crate::i18n::Key;
use lanterna_core::speech::coord::{Claim, Feed};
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

/// A line that could not be translated is tried this many times in one run, then left for a later one.
const MAX_LINE_TRIES: u32 = 2;

/// The cache entry of a translation: the file, the target and the source. For generated subtitles
/// the source is the key of their own entry, so another spoken language or audio track is another
/// translation.
pub fn cache_tag(target: &str, source_tag: &str) -> String {
    format!("tr-{}-{source_tag}", target.to_ascii_lowercase())
}

/// Finds the saved SRT of this translation when its cache entry has lines, and whether it covers the
/// whole file. Reads the disk: not for the window thread.
pub fn check_cache(
    dirs: &Dirs,
    media: &Path,
    target: &str,
    source_tag: &str,
    duration: f64,
) -> Option<(PathBuf, bool)> {
    let key = cache_key_for_file(media, 0, &cache_tag(target, source_tag)).ok()?;
    let cache = SubtitleCache::open(&dirs.subtitles, &key, media);
    (!cache.cues().is_empty())
        .then(|| (cache.srt_path().to_path_buf(), cache.is_complete(duration)))
}

/// A tag for an external subtitle file: its path, size and modification time, so that a file that
/// was edited is translated again. Reads the metadata: not for the window thread.
pub fn file_tag(path: &Path) -> String {
    let (size, mtime) = std::fs::metadata(path)
        .map(|m| {
            (
                m.len(),
                m.modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_nanos()),
            )
        })
        .unwrap_or((0, 0));
    format!("f{}", cache_key(path, size, mtime, 0, "x"))
}

pub fn spawn(cfg: Config) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("lanterna-translate".into())
        .spawn(move || {
            let (events, session, slot) =
                (Arc::clone(&cfg.events), cfg.session, Arc::clone(&cfg.slot));
            let outcome = run(&cfg);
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

fn nap(cfg: &Config, total: Duration) {
    let until = Instant::now() + total;
    while Instant::now() < until && !stopped(cfg) {
        std::thread::sleep(Duration::from_millis(50));
    }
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
