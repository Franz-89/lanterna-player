//! Translation job setup: source, configuration, cache tags and the worker thread spawn.

use super::run::run;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use lanterna_core::speech::catalog::{CpuCheck, TranslationChoice};
use lanterna_core::speech::source::TrackSource;
use lanterna_core::speech::{cache_key, cache_key_for_file, SubtitleCache};
use crate::video::engine::{CoreEvent, Events};
use lanterna_core::speech::coord::Feed;
use crate::speech::gpu::Hardware;
use crate::speech::procs::ServerSlot;
use crate::speech::{Dirs, TPhase, TranslateEvent};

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
    pub owner: isize,
    /// A background resumption must never prompt, even if a model disappeared.
    pub silent: bool,
    /// An opt-in from settings can prepare the engine with no subtitle selected.
    pub setup_only: bool,
    pub choice: TranslationChoice,
    pub hardware: Arc<Hardware>,
    pub cpu_check: Option<CpuCheck>,
    /// Re-run processor calibration even when a previous verdict was saved.
    pub force_calibration: bool,
    pub events: Arc<Events>,
    pub media: PathBuf,
    pub duration: f64,
    pub ffmpeg: PathBuf,
    pub dirs: Dirs,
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
}

/// A line that could not be translated is tried this many times in one run, then left for a later one.
pub(crate) const MAX_LINE_TRIES: u32 = 2;

/// The cache entry of a translation: the file, the target and the source. For generated subtitles the
/// source is the key of their own entry, so another spoken language or audio track is another translation.
pub fn cache_tag(target: &str, source_tag: &str) -> String {
    format!("tr-{}-{source_tag}", target.to_ascii_lowercase())
}

/// Finds the saved SRT for this translation when its cache entry has cues. Reads the disk on a worker thread.
pub fn check_cache(dirs: &Dirs, media: &Path, target: &str, source_tag: &str, duration: f64) -> Option<(PathBuf, bool)> {
    let key = cache_key_for_file(media, 0, &cache_tag(target, source_tag)).ok()?;
    let cache = SubtitleCache::open(&dirs.subtitles, &key, media);
    (!cache.cues().is_empty()).then(|| (cache.srt_path().to_path_buf(), cache.is_complete(duration)))
}

/// A tag for an external subtitle file: its path, size and modification time, so that a file that was
/// edited is translated again. Reads the metadata: not for the window thread.
pub fn file_tag(path: &std::path::Path) -> String {
    let (size, mtime) = std::fs::metadata(path)
        .map(|m| (m.len(), m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos())))
        .unwrap_or((0, 0));
    format!("f{}", cache_key(path, size, mtime, 0, "x"))
}

pub fn spawn(cfg: Config) -> std::io::Result<()> {
    std::thread::Builder::new().name("lanterna-translate".into()).spawn(move || {
        let (events, session, slot) = (Arc::clone(&cfg.events), cfg.session, Arc::clone(&cfg.slot));
        let outcome = run(&cfg);
        slot.kill();
        log::info!("translate: run {session} ended: {outcome:?}");
        events.push(CoreEvent::Translate(TranslateEvent::Finished { session, outcome }));
    })?;
    Ok(())
}

pub(crate) fn send(cfg: &Config, event: TranslateEvent) {
    cfg.events.push(CoreEvent::Translate(event));
}

pub(crate) fn phase(cfg: &Config, phase: TPhase) {
    send(cfg, TranslateEvent::Phase { session: cfg.session, phase });
}

pub(crate) fn stopped(cfg: &Config) -> bool {
    cfg.stop.load(Ordering::SeqCst)
}

pub(crate) fn nap(cfg: &Config, total: Duration) {
    let until = Instant::now() + total;
    while Instant::now() < until && !stopped(cfg) {
        std::thread::sleep(Duration::from_millis(50));
    }
}
