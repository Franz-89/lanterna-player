//! One translation on its own thread: read the subtitles to translate, make sure the engine is there
//! (a model on this computer, or the online service the user set up), then translate from the
//! playback position onwards, ten lines at a time, into a second cache entry that the window shows
//! as a track. Like the generation it never touches the player; it only sends [`TranslateEvent`]s.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use lanterna_core::speech::catalog::{self, Component};
use lanterna_core::speech::planner::{self, PlanRequest, merge_ranges};
use lanterna_core::speech::source::{CANCELLED, TrackSource, load_cues_cancellable};
use lanterna_core::speech::translate::CONTEXT_LINES;
use lanterna_core::speech::whisper::wait_ready;
use lanterna_core::speech::{
    ChatClient, Cue, HttpTransport, LocalHttp, SubtitleCache, TranslationChoice, TranslationModel, cache_key,
    cache_key_for_file,
};

use super::coord::{Claim, Feed};
use super::engine::{self, Resolution};
use super::logic::{self, IDLE_STOP_SECS};
use super::models::{self, Capacity, Why};
use super::procs::{Server, ServerSlot, free_port};
use super::{
    AskKind, Dirs, Events, Fail, Outcome, SpeechEvent, TFail, TOutcome, TPhase, TranslateEvent,
    ask_with, install,
};
use crate::strings::{self, Key};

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
    /// A background run must never prompt, even if a model disappeared.
    pub silent: bool,
    /// An opt-in from the settings can prepare the engine with no subtitle selected.
    pub setup_only: bool,
    /// Where the run reports, and asks its questions.
    pub events: Arc<Events>,
    pub media: PathBuf,
    pub duration: f64,
    pub ffmpeg: PathBuf,
    pub dirs: Dirs,
    /// The translation model setting and what this Mac's GPU can hold: together they say which of the
    /// two Hy-MT3 models this run uses (see [`models::choose`]).
    pub choice: TranslationChoice,
    pub capacity: Capacity,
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
const MAX_LINE_TRIES: u32 = 2;

/// The cache entry of a translation: the file, the target and the source. For generated subtitles
/// the source is the key of their own entry, so another spoken language or audio track is another
/// translation.
pub fn cache_tag(target: &str, source_tag: &str) -> String {
    format!("tr-{}-{source_tag}", target.to_ascii_lowercase())
}

/// Finds the saved SRT for this translation when its cache entry has cues, and whether the entry is
/// complete for a file `duration` long. Reads the disk: not for the window thread.
pub fn check_cache(
    dirs: &Dirs,
    media: &Path,
    target: &str,
    source_tag: &str,
    duration: f64,
) -> Option<(PathBuf, bool)> {
    let key = cache_key_for_file(media, 0, &cache_tag(target, source_tag)).ok()?;
    let cache = SubtitleCache::open(&dirs.subtitles, &key, media);
    (!cache.cues().is_empty()).then(|| (cache.srt_path().to_path_buf(), cache.is_complete(duration)))
}

/// Whether the local translation engine or the model `model` must be downloaded (or cannot be had at
/// all): the answer a run without prompts needs before it starts. Reads the disk.
pub fn local_missing(root: &Path, model: TranslationModel) -> bool {
    match local_plan(engine::resolve_llama_here(root), root) {
        LocalPlan::Ready { download, .. } => {
            !logic::missing_translation_components(root, download, model).is_empty()
        }
        LocalPlan::Unavailable => true,
    }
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

/// Why local translation cannot run on this Mac, in the user's words.
pub fn unavailable_reason_text(why: Why) -> String {
    let reason = match why {
        Why::NoAppleChip => strings::text(Key::TranslationNeedsAppleChip).to_string(),
        Why::NeedsMemory { ram_gib } => {
            strings::text_with(Key::TranslationNeedsGpu, &[("size", &ram_gib.to_string())])
        }
    };
    strings::text_with(Key::TranslationUnavailable, &[("reason", &reason)])
}

/// The reason a request to the local translation server failed, in the user's language.
pub fn failure_text(fail: logic::TranslateFail) -> String {
    use logic::TranslateFail as F;
    let key = match fail {
        F::Network => Key::TranslationReasonNetwork,
        F::Timeout => Key::TranslationReasonTimeout,
        F::Server(code) => {
            return strings::text_with(Key::TranslationReasonServer, &[("code", &code.to_string())]);
        }
        F::Other => Key::TranslationReasonOther,
    };
    strings::text(key).to_string()
}

/// What the confirmation of the local model says: the parts, the total, the folder, and a note
/// about the old translation model when one is on disk (it is deleted once the new one is verified).
pub fn confirm_text(components: &[&Component], folder: &Path) -> String {
    let items: Vec<String> = components
        .iter()
        .map(|c| {
            let name = match c.id {
                id if id == catalog::HY_MT3_ACCURATE.id => Key::TranslationComponentModelAccurate,
                id if id == catalog::HY_MT3_LIGHT.id => Key::TranslationComponentModelLight,
                _ => Key::TranslationComponentEngine,
            };
            strings::text_with(
                Key::SpeechDownloadItem,
                &[
                    ("name", strings::text(name)),
                    ("size", &logic::megabytes(c.size).to_string()),
                ],
            )
        })
        .collect();
    let total = logic::megabytes(logic::total_bytes(components)).to_string();
    let mut text = strings::text_with(
        Key::TranslationConfirmDownload,
        &[
            ("items", &items.join("\n")),
            ("total", &total),
            ("folder", &folder.to_string_lossy()),
        ],
    );
    if !logic::legacy_translation_files(folder).is_empty() {
        let size = logic::megabytes(logic::legacy_translation_bytes(folder)).to_string();
        text.push('\n');
        text.push_str(&strings::text_with(Key::TranslationConfirmDeleteOld, &[("size", &size)]));
    }
    text
}

/// Held while a model file is verified and the old one is removed on its account: runs of different
/// sessions never see one of them half done.
static MODEL_FILES: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Removes the old translation model only after `model` has been verified by SHA-256 (just downloaded
/// and still there, or verified on disk here) and the run was not cancelled meanwhile. Returns the bytes
/// freed.
fn cleanup_legacy_if_verified(root: &Path, model: &Component, just_downloaded: bool, stop: &AtomicBool) -> u64 {
    if logic::legacy_translation_files(root).is_empty() {
        return 0;
    }
    let _files = MODEL_FILES.lock().unwrap_or_else(|e| e.into_inner());
    let verified = if just_downloaded { model.main_file(root).is_file() } else { install::verify_component(root, model) };
    // Hashing takes long: a cancellation that came meanwhile leaves the old model where it is.
    logic::cleanup_legacy(root, verified && !stop.load(Ordering::SeqCst))
}

/// `llama-server` on this Mac, started when needed.
struct Backend {
    exe: PathBuf,
    port: Option<u16>,
    /// Tests can point directly at an already-running loopback server instead of spawning `llama-server`.
    #[cfg(test)]
    fixed_port: bool,
}

impl Backend {
    /// The server died: the next request starts it again.
    fn forget_if_exited(&mut self, slot: &ServerSlot) {
        #[cfg(test)]
        if self.fixed_port {
            return;
        }
        if slot.exited() {
            self.port = None;
        }
    }

    fn new(exe: PathBuf) -> Self {
        Backend {
            exe,
            port: None,
            #[cfg(test)]
            fixed_port: false,
        }
    }
}

/// What the local engine needs before it can start.
enum LocalPlan {
    /// This computer cannot translate locally in this version (no engine can be had).
    Unavailable,
    Ready {
        exe: PathBuf,
        download: Option<&'static Component>,
    },
}

/// Where the engine comes from: the search of [`engine::resolve_llama_here`], and "unavailable" when
/// there is no engine and none that can be downloaded (the Flatpak, or a release not published yet).
fn local_plan(resolution: Resolution, models: &Path) -> LocalPlan {
    match resolution {
        Resolution::Found(engine) => LocalPlan::Ready {
            exe: engine.exe,
            download: None,
        },
        Resolution::Download(component) if component.is_pinned() => LocalPlan::Ready {
            exe: component.main_file(models),
            download: Some(component),
        },
        Resolution::Download(_) | Resolution::Unavailable => LocalPlan::Unavailable,
    }
}

fn run(cfg: &Config) -> TOutcome {
    phase(cfg, TPhase::Preparing);
    let Some(model) = models::choose(cfg.choice, &cfg.capacity) else {
        // An Intel Mac has no engine at all; an Apple Silicon Mac always has the room for the Light model.
        let why = models::availability(TranslationModel::Light, &cfg.capacity)
            .err()
            .unwrap_or(Why::NoAppleChip);
        if !cfg.silent {
            ask(cfg, unavailable_reason_text(why), AskKind::Ok, None);
        }
        return TOutcome::Declined;
    };
    let LocalPlan::Ready { exe, download } = local_plan(
        engine::resolve_llama_here(&cfg.dirs.models),
        &cfg.dirs.models,
    ) else {
        if cfg.silent {
            return TOutcome::Declined;
        }
        ask(
            cfg,
            strings::text(Key::SpeechErrorUnavailable).to_string(),
            AskKind::Ok,
            None,
        );
        return TOutcome::Declined;
    };
    let component = model.component();
    let missing = logic::missing_translation_components(&cfg.dirs.models, download, model);
    let mut downloaded_model = false;
    if !missing.is_empty() {
        if cfg.silent {
            return TOutcome::Declined;
        }
        if missing.iter().any(|c| !c.is_pinned()) {
            return TOutcome::Failed(TFail::Download(Fail::Unavailable));
        }
        let text = confirm_text(&missing, &cfg.dirs.models);
        let agreed = ask(cfg, text, AskKind::Download, None);
        if stopped(cfg) {
            return TOutcome::Cancelled;
        }
        if !agreed {
            return TOutcome::Declined;
        }
        phase(cfg, TPhase::Downloading);
        let downloaded = install::download_all(&missing, &cfg.dirs.models, &cfg.stop, |_, percent| {
            send(
                cfg,
                TranslateEvent::Progress {
                    session: cfg.session,
                    percent,
                },
            );
        });
        if let Err(outcome) = downloaded {
            return match outcome {
                Outcome::Cancelled => TOutcome::Cancelled,
                Outcome::Failed(fail) => TOutcome::Failed(TFail::Download(fail)),
                _ => TOutcome::Failed(TFail::Unknown),
            };
        }
        downloaded_model = missing.iter().any(|c| c.id == component.id);
    }
    if stopped(cfg) {
        return TOutcome::Cancelled;
    }
    cleanup_legacy_if_verified(&cfg.dirs.models, component, downloaded_model, &cfg.stop);
    let mut backend = Backend::new(exe);
    if cfg.setup_only {
        TOutcome::Complete
    } else {
        translate(cfg, model, &mut backend)
    }
}

/// The lines to translate and the stretches of time they cover.
struct Text {
    cues: Vec<Cue>,
    covered: Vec<(f64, f64)>,
    /// No more lines will come.
    finished: bool,
}

fn read_source(cfg: &Config, fixed: Option<&Vec<Cue>>) -> Text {
    match (&cfg.source, fixed) {
        (Source::Generated { key }, _) => {
            let cache = SubtitleCache::open(&cfg.dirs.subtitles, key, &cfg.media);
            Text {
                cues: cache.cues().to_vec(),
                covered: cache.covered().to_vec(),
                finished: cache.is_complete(cfg.duration),
            }
        }
        (Source::Track(_), Some(cues)) => Text {
            cues: cues.clone(),
            covered: vec![(0.0, cfg.duration)],
            finished: true,
        },
        (Source::Track(_), None) => Text {
            cues: Vec::new(),
            covered: vec![(0.0, cfg.duration)],
            finished: true,
        },
    }
}

fn start_llama(cfg: &Config, exe: &Path, model: TranslationModel) -> Result<u16, TOutcome> {
    phase(cfg, TPhase::Starting);
    let model = model.component().main_file(&cfg.dirs.models);
    let port = free_port().map_err(|_| TOutcome::Failed(TFail::Engine))?;
    let log = std::fs::File::create(cfg.dirs.data.join("llama-server.log")).ok();
    let server = Server::start(exe, &logic::llama_args(&model, port), log).map_err(|e| {
        log::warn!("translate: cannot start {}: {e}", exe.display());
        TOutcome::Failed(TFail::Engine)
    })?;
    cfg.slot.set(server);
    let began = Instant::now();
    let deadline = began + Duration::from_secs(240);
    loop {
        if stopped(cfg) {
            return Err(TOutcome::Cancelled);
        }
        match wait_ready(port, Duration::from_millis(500)) {
            Ok(()) => {
                log::info!(
                    "translate: llama-server ready in {:.1} s",
                    began.elapsed().as_secs_f64()
                );
                return Ok(port);
            }
            Err(_) if cfg.slot.exited() || Instant::now() >= deadline => {
                log::warn!("translate: llama-server did not become ready");
                return Err(if stopped(cfg) {
                    TOutcome::Cancelled
                } else {
                    TOutcome::Failed(TFail::Engine)
                });
            }
            Err(_) => {}
        }
    }
}

fn translate(cfg: &Config, model: TranslationModel, backend: &mut Backend) -> TOutcome {
    // The lines of a subtitle track are read once; ffmpeg is needed for tracks inside the video.
    let fixed = match &cfg.source {
        Source::Track(track) => {
            if !matches!(track, TrackSource::Srt(_)) && !cfg.ffmpeg.is_file() {
                return TOutcome::Failed(TFail::MissingFfmpeg);
            }
            match load_cues_cancellable(
                &cfg.ffmpeg,
                &cfg.media,
                track,
                Duration::from_secs(120),
                &cfg.stop,
            ) {
                Ok(cues) => Some(cues),
                Err(why) if why == CANCELLED || stopped(cfg) => return TOutcome::Cancelled,
                Err(why) => {
                    log::warn!("translate: cannot read the subtitles: {why}");
                    return TOutcome::Failed(TFail::Source);
                }
            }
        }
        Source::Generated { .. } => None,
    };
    // The translation does not depend on the audio track: the generated source carries its own in its key.
    let key = match cache_key_for_file(&cfg.media, 0, &cache_tag(&cfg.target, &cfg.source_tag)) {
        Ok(key) => key,
        Err(e) => {
            log::warn!("translate: no cache key for {}: {e}", cfg.media.display());
            return TOutcome::Failed(TFail::Unknown);
        }
    };
    if let Err(e) = std::fs::create_dir_all(&cfg.dirs.subtitles) {
        log::warn!(
            "translate: cannot create {}: {e}",
            cfg.dirs.subtitles.display()
        );
        return TOutcome::Failed(TFail::Unknown);
    }
    // From here on this run is the only writer of the entry (a run that was stopped can no longer write).
    let claim = Claim::new(&key);
    let mut cache = SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media);
    let duration = cfg.duration;
    let show = |cache: &SubtitleCache| {
        send(
            cfg,
            TranslateEvent::Track {
                session: cfg.session,
                srt: cache.srt_path().to_path_buf(),
            },
        )
    };
    let covered = |cache: &SubtitleCache| {
        send(
            cfg,
            TranslateEvent::Covered {
                session: cfg.session,
                ranges: cache.covered().to_vec(),
            },
        )
    };
    let progress = |cache: &SubtitleCache, percent| {
        send(
            cfg,
            TranslateEvent::Progress {
                session: cfg.session,
                percent,
            },
        );
        covered(cache);
    };
    let mut last_percent = logic::coverage_percent(cache.covered(), duration);
    progress(&cache, last_percent);
    if !cache.cues().is_empty() {
        show(&cache);
    }
    let mut idle_since: Option<Instant> = None;
    let mut failures = 0u32;
    let mut lines = 0usize;
    let mut began_translating: Option<Instant> = None;
    // Lines the model could not give back: how often each was tried, and what this run has given up on.
    let mut tries: HashMap<i64, u32> = HashMap::new();
    let mut given_up: Vec<(f64, f64)> = Vec::new();
    let generated_key = match &cfg.source {
        Source::Generated { key } => Some(key.as_str()),
        Source::Track(_) => None,
    };
    // The generated text is read again only when the generation says it grew.
    let mut text_version = u64::MAX;
    let mut text = Text {
        cues: Vec::new(),
        covered: Vec::new(),
        finished: false,
    };
    phase(cfg, TPhase::Translating);
    loop {
        if stopped(cfg) {
            return TOutcome::Cancelled;
        }
        let version = cfg.feed.version();
        if version != text_version {
            text_version = version;
            text = read_source(cfg, fixed.as_ref());
        }
        let mut blocked = cache.covered().to_vec();
        blocked.extend(logic::gaps(
            &merge_ranges(text.covered.clone(), planner::GAP_EPS),
            duration,
        ));
        blocked.extend(given_up.iter().copied());
        let blocked = merge_ranges(blocked, planner::GAP_EPS);
        let position = f64::from_bits(cfg.position.load(Ordering::SeqCst));
        let request = PlanRequest::new(position, duration, &blocked);
        let Some((start, end)) = planner::next_chunk(&request) else {
            // Finished text that was translated in full. A line given up on keeps the entry open, so that a
            // later run tries it again.
            if cache.is_complete(duration) || (text.finished && given_up.is_empty()) {
                return match claim.write(&cfg.stop, || cache.mark_complete()) {
                    None => TOutcome::Cancelled,
                    Some(result) => {
                        if let Err(e) = result {
                            log::warn!("translate: cannot mark the translation complete: {e}");
                        }
                        progress(&cache, 100);
                        TOutcome::Complete
                    }
                };
            }
            // Something is left that the model could not do: this run is done with it.
            if text.finished || generated_key.is_none() {
                progress(&cache, last_percent);
                return TOutcome::UpTo;
            }
            // The generated text is ahead of the translation. While the generation goes on, wait for
            // more (the feed wakes this up when a chunk is added); when it has stopped and nothing new
            // came, everything there is has been translated.
            if let Some(key) = generated_key
                && !cfg.feed.active_for(key)
                && cfg.feed.version() == text_version
            {
                log::info!(
                    "translate: caught up with the generated subtitles, which are not being generated now"
                );
                return TOutcome::UpTo;
            }
            if idle_since.is_none() {
                phase(cfg, TPhase::Waiting);
            }
            let since = *idle_since.get_or_insert_with(Instant::now);
            if backend.port.is_some() && since.elapsed() >= Duration::from_secs(IDLE_STOP_SECS)
            {
                log::info!(
                    "translate: idle for {} s, stopping llama-server",
                    since.elapsed().as_secs()
                );
                cfg.slot.kill();
                backend.port = None;
            }
            cfg.feed
                .wait_change(text_version, Duration::from_millis(250));
            continue;
        };
        if idle_since.take().is_some() {
            phase(cfg, TPhase::Translating);
        }
        let inside: Vec<Cue> = text
            .cues
            .iter()
            .filter(|c| c.start >= start - 0.01 && c.start < end)
            .cloned()
            .collect();
        if inside.is_empty() {
            match claim.write(&cfg.stop, || cache.add_chunk((start, end), Vec::new())) {
                None => return TOutcome::Cancelled,
                Some(Err(e)) => {
                    log::warn!("translate: cannot save the translation: {e}");
                    return TOutcome::Failed(TFail::Unknown);
                }
                Some(Ok(())) => {}
            }
            continue;
        }
        let before: Vec<Cue> = {
            let earlier: Vec<&Cue> = text
                .cues
                .iter()
                .filter(|c| c.start < start - 0.01)
                .collect();
            earlier[earlier.len().saturating_sub(CONTEXT_LINES)..]
                .iter()
                .map(|c| (*c).clone())
                .collect()
        };
        let port = match backend.port {
            #[cfg(test)]
            Some(p) if backend.fixed_port => p,
            Some(p) if !cfg.slot.exited() => p,
            _ => match start_llama(cfg, &backend.exe, model) {
                Ok(p) => {
                    backend.port = Some(p);
                    phase(cfg, TPhase::Translating);
                    p
                }
                Err(outcome) => return outcome,
            },
        };
        let transport: Arc<dyn HttpTransport> = Arc::new(LocalHttp);
        let mut client = ChatClient::new(transport, &format!("http://127.0.0.1:{port}"), model.id());
        client.timeout = Duration::from_secs(180);
        began_translating.get_or_insert_with(Instant::now);
        let took = Instant::now();
        let translated =
            match client.translate_cues_detailed(&before, &inside, &cfg.target_name, |_| {}) {
                Ok(cues) => cues,
                Err(_) if stopped(cfg) => return TOutcome::Cancelled,
                Err(e) => {
                    let fail = logic::translate_failure(&e);
                    failures += 1;
                    // The text of the error, never the answer of the service: it may repeat what was sent.
                    log::warn!(
                        "translate: request failed ({failures}): {}",
                        logic::describe_failure(&e)
                    );
                    if logic::is_final(fail) || failures >= 3 {
                        return TOutcome::Failed(TFail::Service(fail));
                    }
                    backend.forget_if_exited(&cfg.slot);
                    nap(cfg, Duration::from_secs(2));
                    continue;
                }
            };
        failures = 0;
        lines += translated.len();
        log::debug!(
            "translate: {start:.1}-{end:.1} s, {} lines in {:.2} s",
            translated.len(),
            took.elapsed().as_secs_f64()
        );
        // Only what was translated counts as done: the rest keeps its text in the track and is tried
        // again, in this run a couple of times and in a later one after that.
        let failed: Vec<(f64, f64)> = translated
            .iter()
            .filter(|t| !t.done)
            .map(|t| (t.cue.start, t.cue.end))
            .collect();
        for &(s, e) in &failed {
            let tried = tries.entry((s * 1000.0).round() as i64).or_insert(0);
            *tried += 1;
            if *tried >= MAX_LINE_TRIES {
                log::warn!("translate: giving up on the line at {s:.1} s for now");
                given_up.push((s, e));
            }
        }
        let done = logic::done_ranges((start, end), &failed);
        let cues: Vec<Cue> = translated.into_iter().map(|t| t.cue).collect();
        let saved = claim.write(&cfg.stop, || {
            cache.remove_cues_in((start, end));
            cache.add_chunk_ranges(&done, cues)
        });
        match saved {
            None => return TOutcome::Cancelled,
            Some(Err(e)) => {
                log::warn!("translate: cannot save the translation: {e}");
                return TOutcome::Failed(TFail::Unknown);
            }
            Some(Ok(())) => {}
        }
        let percent = logic::coverage_percent(cache.covered(), duration);
        if percent != last_percent {
            last_percent = percent;
            progress(&cache, percent);
        } else {
            // A small range can change coverage without changing the rounded percentage.
            covered(&cache);
        }
        show(&cache);
        if let Some(t) = began_translating {
            let secs = t.elapsed().as_secs_f64();
            if secs > 0.0 {
                log::debug!(
                    "translate: {lines} lines so far, {:.2} lines/s",
                    lines as f64 / secs
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speech::gpu;
    use crate::speech::logic::Gpu;
    use crate::strings::Lang;

    #[test]
    fn the_translation_entry_depends_on_target_and_source() {
        assert_eq!(cache_tag("IT", "gen"), "tr-it-gen");
        assert_ne!(cache_tag("it", "emb3"), cache_tag("it", "emb4"));
        // A generated source is told apart by the key of its own entry (spoken language, audio track).
        assert_ne!(
            cache_tag("it", "0123456789abcdef"),
            cache_tag("it", "fedcba9876543210")
        );
        assert_ne!(file_tag(Path::new("/a.srt")), file_tag(Path::new("/b.srt")));
    }

    #[test]
    fn an_edited_subtitle_file_is_translated_again() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.srt");
        std::fs::write(&file, "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n").unwrap();
        let first = file_tag(&file);
        assert_eq!(
            first,
            file_tag(&file),
            "stable while the file does not change"
        );
        std::fs::write(&file, "1\n00:00:01,000 --> 00:00:02,000\nHello there\n\n").unwrap();
        assert_ne!(first, file_tag(&file), "the size changed");
        // Same size, later modification time.
        let second = file_tag(&file);
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(std::time::SystemTime::now() + Duration::from_secs(3600))
            .unwrap();
        assert_ne!(second, file_tag(&file), "the modification time changed");
    }

    #[test]
    fn the_confirmation_names_the_parts_the_size_and_the_folder() {
        strings::set_language(Lang::En);
        let text = confirm_text(
            &[&catalog::LLAMA_SERVER, &catalog::HY_MT3_LIGHT],
            Path::new("/models"),
        );
        assert!(
            text.contains("31 MB") && text.contains("1348 MB") && text.contains("1379 MB"),
            "{text}"
        );
        assert!(
            text.contains("/models") && text.contains("Hy-MT3"),
            "{text}"
        );
        assert!(text.contains("1.8B") && !text.contains("7B"), "{text}");
        let accurate = confirm_text(&[&catalog::HY_MT3_ACCURATE], Path::new("/models"));
        assert!(accurate.contains("7B") && accurate.contains("5146 MB"), "{accurate}");
        assert!(!accurate.contains("will be deleted"), "{accurate}");
    }

    #[test]
    fn the_confirmation_says_the_old_model_goes_when_one_is_on_disk() {
        strings::set_language(Lang::En);
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("translation").join(catalog::LEGACY_TRANSLATION_FILES[0]);
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        std::fs::write(&old, vec![0u8; 3 << 20]).unwrap();
        let text = confirm_text(&[&catalog::HY_MT3_LIGHT], dir.path());
        assert!(text.contains("old translation model (3 MB) will be deleted"), "{text}");
    }

    #[test]
    fn a_mac_without_an_apple_chip_is_told_why_and_nothing_is_downloaded() {
        strings::set_language(Lang::En);
        let dir = tempfile::tempdir().unwrap();
        let events = Events::new();
        let mut cfg = config(dir.path(), &events, Source::Generated { key: "k".into() }, 100.0);
        cfg.capacity = Capacity { gpu: Gpu::None, vram: 0 };
        // Nobody answers: the question ends with "no" as soon as the run is stopped.
        let stop = Arc::clone(&cfg.stop);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            stop.store(true, Ordering::SeqCst);
        });
        assert_eq!(run(&cfg), TOutcome::Declined);
        let asked: Vec<_> = events
            .take()
            .into_iter()
            .filter_map(|e| match e {
                SpeechEvent::Ask { question, .. } => Some(question),
                _ => None,
            })
            .collect();
        assert_eq!(asked.len(), 1);
        assert!(asked[0].kind == AskKind::Ok && asked[0].text.contains("not available on this"), "{}", asked[0].text);
        assert!(!cfg.dirs.models.exists());
        // A background run asks nothing.
        cfg.silent = true;
        cfg.stop.store(false, Ordering::SeqCst);
        assert_eq!(run(&cfg), TOutcome::Declined);
        assert!(events.take().iter().all(|e| !matches!(e, SpeechEvent::Ask { .. })));
    }

    #[test]
    fn every_failure_has_a_text() {
        strings::set_language(Lang::En);
        assert!(failure_text(logic::TranslateFail::Server(502)).contains("502"));
        let texts: Vec<_> = [
            logic::TranslateFail::Network,
            logic::TranslateFail::Timeout,
            logic::TranslateFail::Other,
        ]
        .map(failure_text)
        .into();
        assert!(texts.iter().all(|t| !t.starts_with("translation_")));
        assert!(texts[0] != texts[1] && texts[1] != texts[2]);
    }

    #[test]
    fn the_reasons_name_the_chip_or_the_memory() {
        strings::set_language(Lang::En);
        assert!(unavailable_reason_text(Why::NoAppleChip).contains("Apple"));
        let memory = unavailable_reason_text(Why::NeedsMemory { ram_gib: 16 });
        assert!(memory.contains("16"), "{memory}");
    }

    fn config(
        dir: &std::path::Path,
        events: &Arc<Events>,
        source: Source,
        duration: f64,
    ) -> Config {
        let media = dir.join("film.mkv");
        std::fs::write(&media, b"x").unwrap();
        Config {
            session: 1,
            silent: false,
            setup_only: false,
            events: Arc::clone(events),
            media,
            duration,
            ffmpeg: "no-ffmpeg".into(),
            dirs: Dirs {
                models: dir.join("models"),
                subtitles: dir.join("subtitles"),
                data: dir.to_path_buf(),
            },
            choice: TranslationChoice::Auto,
            capacity: Capacity { gpu: Gpu::Discrete, vram: 16 * gpu::GIB },
            source,
            source_tag: "t".into(),
            target: "it".into(),
            target_name: "Italian".into(),
            position: Arc::new(AtomicU64::new(0f64.to_bits())),
            stop: Arc::new(AtomicBool::new(false)),
            slot: Arc::new(ServerSlot::default()),
            feed: Arc::new(Feed::default()),
        }
    }

    /// A run of the translation itself against a fake server on `port`, with no engine to start.
    fn on(cfg: &Config, port: u16) -> TOutcome {
        let mut backend = Backend::new(PathBuf::new());
        backend.port = Some(port);
        backend.fixed_port = true;
        translate(cfg, TranslationModel::Light, &mut backend)
    }

    fn json_string(text: &str) -> String {
        let mut out = String::from("\"");
        for c in text.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }

    /// A fake chat service on a local port: answers `count` requests, each with `reply(request text)`
    /// as the content (or with the status the reply starts with, `401 ...`), and returns how many it saw.
    fn chat_server(
        count: usize,
        reply: impl Fn(&str) -> String + Send + 'static,
    ) -> (u16, std::thread::JoinHandle<usize>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let mut seen = 0;
            for stream in listener.incoming().take(count) {
                let mut stream = stream.unwrap();
                let mut got = Vec::new();
                let mut buf = [0u8; 8192];
                loop {
                    let n = stream.read(&mut buf).unwrap();
                    got.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&got).into_owned();
                    if let Some(at) = text.find("\r\n\r\n") {
                        let length = text[..at]
                            .to_lowercase()
                            .split("content-length: ")
                            .nth(1)
                            .and_then(|l| l.split("\r\n").next())
                            .and_then(|l| l.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        if got.len() >= at + 4 + length {
                            break;
                        }
                    }
                }
                let answer = reply(&String::from_utf8_lossy(&got));
                let (status, body) = match answer.strip_prefix("401 ") {
                    Some(rest) => ("401 Unauthorized", rest.to_string()),
                    None => (
                        "200 OK",
                        format!(
                            r#"{{"choices":[{{"message":{{"content":{}}}}}]}}"#,
                            json_string(&answer)
                        ),
                    ),
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(head.as_bytes()).unwrap();
                seen += 1;
            }
            seen
        });
        (port, handle)
    }

    #[test]
    fn a_whole_translation_runs_against_a_local_service_and_resumes_complete() {
        let dir = tempfile::tempdir().unwrap();
        let srt = dir.path().join("a.srt");
        std::fs::write(
            &srt,
            "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n2\n00:00:40,000 --> 00:00:41,000\nBye\n\n",
        )
        .unwrap();
        let events = Events::new();
        let cfg = config(
            dir.path(),
            &events,
            Source::Track(TrackSource::Srt(srt)),
            60.0,
        );
        let (port, served) = chat_server(2, |request| {
            if request.contains("1. Hello") {
                "1. Ciao".into()
            } else {
                "1. Addio".into()
            }
        });
        assert_eq!(on(&cfg, port), TOutcome::Complete);
        assert_eq!(served.join().unwrap(), 2);
        let key = cache_key_for_file(&cfg.media, 0, &cache_tag("it", "t")).unwrap();
        let cache = SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media);
        let texts: Vec<_> = cache
            .cues()
            .iter()
            .map(|c| (c.start, c.text.as_str()))
            .collect();
        assert_eq!(texts, [(1.0, "Ciao"), (40.0, "Addio")]);
        assert!(cache.is_complete(60.0));
        // Every progress report is followed by the ranges the entry covers.
        let reported = events.take();
        for (i, event) in reported.iter().enumerate() {
            if let SpeechEvent::Translate(TranslateEvent::Progress { session, .. }) = event {
                assert!(
                    matches!(reported.get(i + 1), Some(SpeechEvent::Translate(TranslateEvent::Covered { session: s, .. })) if s == session)
                );
            }
        }
        // A second run finds everything done and asks nothing.
        assert_eq!(on(&cfg, 1), TOutcome::Complete);
        let ranges = events.take().into_iter().find_map(|event| match event {
            SpeechEvent::Translate(TranslateEvent::Covered { session, ranges })
                if session == cfg.session =>
            {
                Some(ranges)
            }
            _ => None,
        });
        assert_eq!(ranges.as_deref(), Some(cache.covered()));
    }

    #[test]
    fn cache_lookup_finds_only_the_requested_translation_with_cues() {
        let dir = tempfile::tempdir().unwrap();
        let events = Events::new();
        let cfg = config(
            dir.path(),
            &events,
            Source::Generated { key: "gen0".into() },
            60.0,
        );
        let lookup = |target, source_tag| {
            check_cache(&cfg.dirs, &cfg.media, target, source_tag, cfg.duration)
        };
        assert_eq!(lookup("it", "t"), None);

        std::fs::create_dir_all(&cfg.dirs.subtitles).unwrap();
        let key = cache_key_for_file(&cfg.media, 0, &cache_tag("it", "t")).unwrap();
        let mut cache = SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media);
        cache.add_chunk((0.0, 10.0), Vec::new()).unwrap();
        assert_eq!(lookup("it", "t"), None);

        cache
            .add_chunk((10.0, 20.0), vec![Cue::new(11.0, 12.0, "Ciao")])
            .unwrap();
        assert_eq!(
            lookup("IT", "t"),
            Some((cache.srt_path().to_path_buf(), false))
        );
        cache.mark_complete().unwrap();
        assert_eq!(
            lookup("it", "t"),
            Some((cache.srt_path().to_path_buf(), true))
        );
        assert_eq!(lookup("en", "t"), None);
        assert_eq!(lookup("it", "e3"), None);
    }

    #[test]
    fn a_server_that_keeps_failing_ends_the_translation_after_three_tries() {
        let dir = tempfile::tempdir().unwrap();
        let srt = dir.path().join("a.srt");
        std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n").unwrap();
        let events = Events::new();
        let cfg = config(
            dir.path(),
            &events,
            Source::Track(TrackSource::Srt(srt)),
            60.0,
        );
        let (port, served) = chat_server(3, |_| r#"401 {"error":{"message":"refused"}}"#.into());
        assert_eq!(
            on(&cfg, port),
            TOutcome::Failed(TFail::Service(logic::TranslateFail::Server(401)))
        );
        assert_eq!(served.join().unwrap(), 3);
    }

    /// A generated entry with the lines of `0..60` s of a 100 s file; the generation is not running.
    fn generated_entry(cfg: &Config, key: &str) {
        std::fs::create_dir_all(&cfg.dirs.subtitles).unwrap();
        let mut generated = SubtitleCache::open(&cfg.dirs.subtitles, key, &cfg.media);
        generated
            .add_chunk(
                (0.0, 60.0),
                vec![Cue::new(1.0, 2.0, "Hello"), Cue::new(50.0, 51.0, "Bye")],
            )
            .unwrap();
    }

    #[test]
    fn a_translation_that_caught_up_with_stopped_generation_ends_and_does_not_poll() {
        let dir = tempfile::tempdir().unwrap();
        let events = Events::new();
        let cfg = config(
            dir.path(),
            &events,
            Source::Generated { key: "gen0".into() },
            100.0,
        );
        generated_entry(&cfg, "gen0");
        // The lines are 30 s chunks apart: one request each.
        let (port, served) = chat_server(2, |request| {
            if request.contains("1. Hello") {
                "1. Ciao".into()
            } else {
                "1. Addio".into()
            }
        });
        let began = Instant::now();
        assert_eq!(
            on(&cfg, port),
            TOutcome::UpTo,
            "what exists is translated, then it ends"
        );
        assert!(began.elapsed() < Duration::from_secs(10));
        assert_eq!(served.join().unwrap(), 2);
        let key = cache_key_for_file(&cfg.media, 0, &cache_tag("it", "t")).unwrap();
        let cache = SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media);
        assert_eq!(
            cache
                .cues()
                .iter()
                .map(|c| c.text.as_str())
                .collect::<Vec<_>>(),
            ["Ciao", "Addio"]
        );
        assert_eq!(cache.covered(), [(0.0, 60.0)]);
        assert!(
            !cache.is_complete(100.0),
            "not marked complete: more text may come"
        );
    }

    #[test]
    fn a_translation_follows_running_generation_and_goes_on_when_it_grows() {
        let dir = tempfile::tempdir().unwrap();
        let events = Events::new();
        let cfg = config(
            dir.path(),
            &events,
            Source::Generated { key: "gen1".into() },
            100.0,
        );
        generated_entry(&cfg, "gen1");
        let run_id = cfg.feed.started();
        cfg.feed.entry(run_id, "gen1");
        let (port, served) = chat_server(3, |request| {
            if request.contains("1. Hello") {
                "1. Ciao".into()
            } else if request.contains("1. Bye") {
                "1. Addio".into()
            } else {
                "1. Ancora".into()
            }
        });
        let (feed, subtitles, media) = (
            Arc::clone(&cfg.feed),
            cfg.dirs.subtitles.clone(),
            cfg.media.clone(),
        );
        let more = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(600));
            let mut generated = SubtitleCache::open(&subtitles, "gen1", &media);
            generated
                .add_chunk((60.0, 100.0), vec![Cue::new(70.0, 71.0, "Again")])
                .unwrap();
            generated.mark_complete().unwrap();
            feed.grew();
            feed.ended(run_id);
        });
        assert_eq!(on(&cfg, port), TOutcome::Complete);
        more.join().unwrap();
        assert_eq!(served.join().unwrap(), 3);
    }

    #[test]
    fn a_stopped_run_never_writes_after_a_new_one_took_over() {
        let dir = tempfile::tempdir().unwrap();
        let srt = dir.path().join("a.srt");
        std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n").unwrap();
        let events = Events::new();
        let cfg = config(
            dir.path(),
            &events,
            Source::Track(TrackSource::Srt(srt)),
            60.0,
        );
        // The service answers while the run is cancelled: the answer must not reach the cache.
        let stop = Arc::clone(&cfg.stop);
        let (port, served) = chat_server(1, move |_| {
            stop.store(true, Ordering::SeqCst);
            "1. Ciao".into()
        });
        assert_eq!(on(&cfg, port), TOutcome::Cancelled);
        served.join().unwrap();
        let key = cache_key_for_file(&cfg.media, 0, &cache_tag("it", "t")).unwrap();
        assert!(
            SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media)
                .cues()
                .is_empty()
        );
    }

    #[test]
    fn a_line_the_model_cannot_give_back_is_kept_but_not_counted_as_done_and_tried_a_couple_of_times()
     {
        let dir = tempfile::tempdir().unwrap();
        let srt = dir.path().join("a.srt");
        std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:03,000\nHello\n\n").unwrap();
        let events = Events::new();
        let cfg = config(
            dir.path(),
            &events,
            Source::Track(TrackSource::Srt(srt)),
            30.0,
        );
        // Every answer is nonsense: batch and single line both fail, in each of the two tries.
        let (port, served) = chat_server(4, |_| "5. wrong number".into());
        assert_eq!(on(&cfg, port), TOutcome::UpTo);
        assert_eq!(
            served.join().unwrap(),
            4,
            "two tries of two requests, then it gives up for this run"
        );
        let key = cache_key_for_file(&cfg.media, 0, &cache_tag("it", "t")).unwrap();
        let cache = SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media);
        assert_eq!(
            cache
                .cues()
                .iter()
                .map(|c| c.text.as_str())
                .collect::<Vec<_>>(),
            ["Hello"],
            "shown untranslated"
        );
        assert!(!cache.is_complete(30.0), "so that a later run tries again");
        assert_eq!(cache.covered(), [(0.0, 1.0), (3.0, 30.0)]);
        // A later run gets it right and completes the entry, replacing the original text.
        let (port, served) = chat_server(1, |_| "1. Ciao".into());
        assert_eq!(on(&cfg, port), TOutcome::Complete);
        served.join().unwrap();
        let cache = SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media);
        assert_eq!(
            cache
                .cues()
                .iter()
                .map(|c| c.text.as_str())
                .collect::<Vec<_>>(),
            ["Ciao"]
        );
        assert!(cache.is_complete(30.0));
    }

    #[test]
    fn the_local_engine_is_unavailable_without_a_program_or_a_published_download() {
        let models = Path::new("/models");
        let found = engine::Engine {
            exe: "/usr/bin/llama-server".into(),
            gpu: true,
        };
        assert!(matches!(
            local_plan(Resolution::Found(found), models),
            LocalPlan::Ready { download: None, .. }
        ));
        // An engine that is not pinned (not published) counts as no engine at all.
        let unpublished: &'static Component = Box::leak(Box::new(Component {
            size: catalog::UNPINNED_SIZE,
            ..catalog::LLAMA_SERVER_MACOS_ARM64
        }));
        assert!(!unpublished.is_pinned());
        assert!(matches!(
            local_plan(Resolution::Download(unpublished), models),
            LocalPlan::Unavailable
        ));
        assert!(matches!(
            local_plan(Resolution::Unavailable, models),
            LocalPlan::Unavailable
        ));
        let pinned: &'static Component = &catalog::LLAMA_SERVER;
        match local_plan(Resolution::Download(pinned), models) {
            LocalPlan::Ready { exe, download } => {
                assert_eq!(exe, pinned.main_file(models));
                assert_eq!(download.map(|c| c.id), Some(pinned.id));
            }
            LocalPlan::Unavailable => panic!("a pinned component can be downloaded"),
        }
    }

    #[test]
    fn a_local_run_without_an_engine_says_so_and_declines() {
        let dir = tempfile::tempdir().unwrap();
        let events = Events::new();
        let cfg = config(
            dir.path(),
            &events,
            Source::Generated { key: "k".into() },
            100.0,
        );
        // Nobody answers: the question ends with "no" as soon as the run is stopped.
        let stop = Arc::clone(&cfg.stop);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            stop.store(true, Ordering::SeqCst);
        });
        // Only meaningful where there is no engine to download (an Intel Mac) and no llama-server is
        // installed; the test machine may have one.
        if catalog::llama_runtime().is_none()
            && !matches!(
                engine::resolve_llama_here(&cfg.dirs.models),
                Resolution::Found(_)
            )
        {
            assert_eq!(run(&cfg), TOutcome::Declined);
            let asked: Vec<_> = events
                .take()
                .into_iter()
                .filter_map(|e| match e {
                    SpeechEvent::Ask { question, .. } => Some(question),
                    _ => None,
                })
                .collect();
            assert_eq!(asked.len(), 1);
            assert!(asked[0].translation && asked[0].kind == AskKind::Ok);
        }
    }
}
