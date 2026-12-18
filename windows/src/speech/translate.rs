//! One translation on its own thread: read the subtitles to translate, make sure the local engine
//! and model are installed, then translate from the playback position onwards, ten lines at a time,
//! into a second cache entry that the window shows as a track. Like the generation it never touches
//! mpv; it only sends [`TranslateEvent`]s.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use lanterna_core::speech::catalog::{self, Component, CpuCheck, TranslationChoice, TranslationModel};
use lanterna_core::speech::planner::{self, PlanRequest, merge_ranges};
use lanterna_core::speech::source::{CANCELLED, TrackSource, load_cues_cancellable};
use lanterna_core::speech::translate::CONTEXT_LINES;
use lanterna_core::speech::whisper::wait_ready;
use lanterna_core::speech::{ChatClient, Cue, HttpTransport, LocalHttp, SubtitleCache, cache_key, cache_key_for_file};
use windows::Win32::Foundation::HWND;

use super::coord::{Claim, Feed};
use super::gpu::Hardware;
use super::logic::{self, IDLE_STOP_SECS};
use super::models::{self, CalibrationOutcome, CpuState, Placement, Plan, Why};
use super::procs::{Server, ServerSlot, free_port};
use super::{Dirs, Fail, Outcome, TFail, TOutcome, TPhase, TranslateEvent, gpu, install};
use crate::dialogs::{self, Buttons};
use crate::engine::{CoreEvent, Events};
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
const MAX_LINE_TRIES: u32 = 2;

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

fn send(cfg: &Config, event: TranslateEvent) {
    cfg.events.push(CoreEvent::Translate(event));
}

fn phase(cfg: &Config, phase: TPhase) {
    send(cfg, TranslateEvent::Phase { session: cfg.session, phase });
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

fn format_gib(gib: f32) -> String {
    if (gib - gib.round()).abs() < 0.05 {
        format!("{}", gib.round() as u32)
    } else {
        format!("{gib:.1}")
    }
}

/// Human-readable message explaining why local translation cannot run on this PC.
pub fn unavailable_reason_text(why: Why) -> String {
    let reason = match why {
        Why::Cpu(models::CpuReason::NoAvx2) => strings::text(Key::TranslationCpuNoAvx2).to_string(),
        Why::Cpu(models::CpuReason::FewProcessors) => strings::text(Key::TranslationCpuFewProcessors).to_string(),
        Why::Cpu(models::CpuReason::LittleRam) => strings::text(Key::TranslationCpuLittleRam).to_string(),
        Why::Cpu(models::CpuReason::LowFreeRam) => strings::text(Key::TranslationCpuLowFreeRam).to_string(),
        Why::TooSlow => strings::text(Key::TranslationTooSlowReason).to_string(),
        Why::NeedsGpu { gib_needed } => {
            strings::text_with(Key::TranslationNeedsGpu, &[("size", &format_gib(gib_needed))])
        }
    };
    strings::text_with(Key::TranslationUnavailable, &[("reason", &reason)])
}

/// How a run ends when no plan fits: a lasting reason is a refusal that undoes an opt-in, a passing one
/// (little free memory right now) is only not-ready.
fn unavailable_outcome(why: Why) -> TOutcome {
    if why.is_temporary() { TOutcome::NotReady } else { TOutcome::Declined }
}

fn calibration_slow_text(secs: f64, limit: f64, model_bytes: u64) -> String {
    let secs_str = format!("{secs:.1}");
    let limit_str = format!("{}", limit.round() as u64);
    let size_str = logic::megabytes(model_bytes).to_string();
    strings::text_with(
        Key::TranslationCalibrationSlow,
        &[("secs", &secs_str), ("limit", &limit_str), ("size", &size_str)],
    )
}

/// What the confirmation of the local model says: the parts, the total, the folder, and a note
/// about deleting a legacy model when one is on disk.
pub fn confirm_text(components: &[&Component], folder: &Path) -> String {
    let items: Vec<String> = components
        .iter()
        .map(|c| {
            let name = match c.id {
                id if id == catalog::LLAMA_SERVER.id => Key::TranslationComponentEngine,
                id if id == catalog::HY_MT3_ACCURATE.id => Key::TranslationComponentModelAccurate,
                _ => Key::TranslationComponentModelLight,
            };
            strings::text_with(Key::SpeechDownloadItem, &[("name", strings::text(name)), ("size", &logic::megabytes(c.size).to_string())])
        })
        .collect();
    let total = logic::megabytes(logic::total_bytes(components)).to_string();
    let mut text = strings::text_with(
        Key::TranslationConfirmDownload,
        &[("items", &items.join("\n")), ("total", &total), ("folder", &folder.to_string_lossy())],
    );
    if !logic::legacy_translation_files(folder).is_empty() {
        let legacy_bytes = logic::legacy_translation_bytes(folder);
        let note = strings::text_with(
            Key::TranslationConfirmDeleteOld,
            &[("size", &logic::megabytes(legacy_bytes).to_string())],
        );
        text.push('\n');
        text.push_str(&note);
    }
    text
}

/// Held while a model file is verified and the legacy one is removed on its account, and while a model
/// is deleted: runs of different sessions never see one of them half done.
static MODEL_FILES: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Removes legacy translation files only after `model_component` has been verified by SHA-256
/// (either just downloaded via `fetch_verified`, and still there, or verified on disk here) and the run
/// was not cancelled meanwhile. Never trusts size alone.
fn cleanup_legacy_if_verified(root: &Path, model_component: &Component, just_downloaded: bool, stop: &AtomicBool) -> u64 {
    if logic::legacy_translation_files(root).is_empty() {
        return 0;
    }
    let _files = MODEL_FILES.lock().unwrap_or_else(|e| e.into_inner());
    let verified = if just_downloaded { model_component.main_file(root).is_file() } else { install::verify_component(root, model_component) };
    // Hashing takes long: a cancellation that came meanwhile leaves the old model where it is.
    logic::cleanup_legacy(root, verified && !stop.load(Ordering::SeqCst))
}

/// Stops the running `llama-server` and waits for it to exit before removing `model_path`,
/// leaving the engine binary untouched. Returns true when the file is gone. A run that is
/// cancelled meanwhile (its cancellation may have emptied the slot already) deletes nothing.
fn delete_model_after_stopping_server(slot: &ServerSlot, stop: &AtomicBool, backend: &mut Backend, model_path: &Path) -> bool {
    slot.stop_and_wait();
    backend.port = None;
    let _files = MODEL_FILES.lock().unwrap_or_else(|e| e.into_inner());
    if stop.load(Ordering::SeqCst) {
        return false;
    }
    match std::fs::remove_file(model_path) {
        Ok(()) => {
            log::info!("translate: deleted slow model {}", model_path.display());
            true
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
        Err(e) => {
            log::warn!("translate: could not delete {}: {e}", model_path.display());
            false
        }
    }
}

/// Local `llama-server` on this PC, started when needed.
#[derive(Default)]
struct Backend {
    port: Option<u16>,
    /// Tests can point directly at an already-running loopback server instead of spawning `llama-server`.
    #[cfg(test)]
    fixed_port: bool,
}

fn ensure_server(
    cfg: &Config,
    plan: Plan,
    backend: &mut Backend,
    start_server: &mut impl FnMut(&Config, Plan) -> Result<u16, TOutcome>,
) -> Result<(u16, bool), TOutcome> {
    match backend.port {
        #[cfg(test)]
        Some(p) if backend.fixed_port => Ok((p, false)),
        Some(p) if !cfg.slot.exited() => Ok((p, false)),
        _ => {
            let port = start_server(cfg, plan)?;
            backend.port = Some(port);
            Ok((port, true))
        }
    }
}

fn run(cfg: &Config) -> TOutcome {
    phase(cfg, TPhase::Preparing);
    if stopped(cfg) {
        return TOutcome::Cancelled;
    }
    // Serve a complete cached translation before checking hardware, models or calibration:
    // only new translation work requires a viable plan and an installed model.
    if !cfg.setup_only
        && !cfg.force_calibration
        && let Some((srt, true)) = check_cache(&cfg.dirs, &cfg.media, &cfg.target, &cfg.source_tag, cfg.duration)
    {
        if let Ok(key) = cache_key_for_file(&cfg.media, 0, &cache_tag(&cfg.target, &cfg.source_tag)) {
            let cache = SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media);
            send(cfg, TranslateEvent::Progress { session: cfg.session, percent: 100 });
            send(cfg, TranslateEvent::Covered { session: cfg.session, ranges: cache.covered().to_vec() });
        } else {
            send(cfg, TranslateEvent::Progress { session: cfg.session, percent: 100 });
        }
        send(cfg, TranslateEvent::Track { session: cfg.session, srt });
        return TOutcome::Complete;
    }
    let owner = HWND(cfg.owner as *mut _);
    let saved_check = (!cfg.force_calibration).then_some(cfg.cpu_check.as_ref()).flatten();
    let cap = models::capacity(&cfg.hardware, gpu::available_ram(), saved_check);
    let Some(plan) = models::choose(cfg.choice, &cap) else {
        let why = models::availability(TranslationModel::Light, &cap).err().unwrap_or(Why::TooSlow);
        if !cfg.silent {
            dialogs::ask_unless_stopped(owner, &unavailable_reason_text(why), Buttons::OkCancel, &cfg.stop);
        }
        return unavailable_outcome(why);
    };
    let model_comp = plan.model.component();
    let missing = logic::missing_translation_components(&cfg.dirs.models, plan.model);
    let mut downloaded_model = false;
    if !missing.is_empty() {
        // The window found everything installed a moment ago: this is not a refusal of the user.
        if cfg.silent {
            return TOutcome::NotReady;
        }
        if missing.iter().any(|c| !c.is_pinned()) {
            return TOutcome::Failed(TFail::Download(Fail::Unavailable));
        }
        let agreed = dialogs::ask_unless_stopped(owner, &confirm_text(&missing, &cfg.dirs.models), Buttons::Download, &cfg.stop);
        if stopped(cfg) {
            return TOutcome::Cancelled;
        }
        if !agreed {
            return TOutcome::Declined;
        }
        phase(cfg, TPhase::Downloading);
        // Each component tells the window as soon as it is on disk, so that a cancellation right after
        // cannot leave the cached readiness saying it is missing.
        let downloaded = install::download_all(
            &missing,
            &cfg.dirs.models,
            &cfg.stop,
            |_, percent| send(cfg, TranslateEvent::Progress { session: cfg.session, percent }),
            |_| send(cfg, TranslateEvent::ModelsChanged),
        );
        if let Err(outcome) = downloaded {
            return match outcome {
                Outcome::Cancelled => TOutcome::Cancelled,
                Outcome::Failed(fail) => TOutcome::Failed(TFail::Download(fail)),
                _ => TOutcome::Failed(TFail::Unknown),
            };
        }
        downloaded_model = missing.iter().any(|c| c.id == model_comp.id);
    }
    if stopped(cfg) {
        return TOutcome::Cancelled;
    }
    if cleanup_legacy_if_verified(&cfg.dirs.models, model_comp, downloaded_model, &cfg.stop) > 0 {
        send(cfg, TranslateEvent::ModelsChanged);
    }
    let overrides = models::DebugOverrides::from_env();
    let limit = models::calibration_limit(&overrides);
    let overridden = overrides.fakes_verdict();
    let mut backend = Backend::default();
    finish_with_calibration(
        cfg,
        plan,
        cap.cpu,
        &mut backend,
        limit,
        overridden,
        start_llama,
        |secs, limit, size_bytes| {
            let text = calibration_slow_text(secs, limit, size_bytes);
            dialogs::ask_unless_stopped(owner, &text, Buttons::DeleteKeep, &cfg.stop)
        },
    )
}

/// Runs CPU calibration when the plan uses the processor and calibration is untested or forced,
/// reusing the same `llama-server` for translation on success.
#[allow(clippy::too_many_arguments, reason = "internal orchestration helper testable without spawning llama-server")]
fn finish_with_calibration(
    cfg: &Config,
    plan: Plan,
    cpu_state: CpuState,
    backend: &mut Backend,
    limit: f64,
    overridden: bool,
    mut start_server: impl FnMut(&Config, Plan) -> Result<u16, TOutcome>,
    ask_delete: impl FnOnce(f64, f64, u64) -> bool,
) -> TOutcome {
    if stopped(cfg) {
        return TOutcome::Cancelled;
    }
    let needs_calibration = plan.placement == Placement::Cpu && (cfg.force_calibration || cpu_state == CpuState::Untested);
    if needs_calibration
        && let Err(outcome) = calibrate_cpu(cfg, plan, backend, limit, overridden, &mut start_server, ask_delete)
    {
        return outcome;
    }
    finish_setup_with(cfg, plan, backend, start_server)
}

fn calibrate_cpu(
    cfg: &Config,
    plan: Plan,
    backend: &mut Backend,
    limit: f64,
    overridden: bool,
    start_server: &mut impl FnMut(&Config, Plan) -> Result<u16, TOutcome>,
    ask_delete: impl FnOnce(f64, f64, u64) -> bool,
) -> Result<(), TOutcome> {
    send(cfg, TranslateEvent::Calibrating { session: cfg.session });
    let (port, _) = ensure_server(cfg, plan, backend, start_server)?;
    let lines: Vec<String> = models::CALIBRATION_LINES.iter().map(|s| (*s).to_string()).collect();
    let transport: Arc<dyn HttpTransport> = Arc::new(LocalHttp);
    let mut client = ChatClient::new(transport, &format!("http://127.0.0.1:{port}"), plan.model.id());
    client.timeout = Duration::from_secs(180);
    let began = Instant::now();
    let result = client.translate_batch(&[], &lines, &cfg.target_name);
    let elapsed = began.elapsed();
    if stopped(cfg) {
        return Err(TOutcome::Cancelled);
    }
    if let Err(e) = result {
        log::warn!("translate: CPU calibration aborted: {}", logic::describe_failure(&e));
        return Err(TOutcome::Failed(TFail::Service(logic::translate_failure(&e))));
    }
    let outcome = models::classify(elapsed, limit);
    // An overridden check still gives a verdict, but the window keeps it for this session only.
    let check = models::to_save(outcome, &cfg.hardware.cpu.name, plan.model.id(), limit, false);
    send(cfg, TranslateEvent::Calibrated { session: cfg.session, check, persist: !overridden });
    match outcome {
        CalibrationOutcome::Passed(secs) => {
            log::info!("translate: CPU calibration passed ({secs:.1} s <= {limit:.1} s)");
            Ok(())
        }
        CalibrationOutcome::TooSlow(secs) => {
            log::info!("translate: CPU calibration too slow ({secs:.1} s > {limit:.1} s)");
            if !cfg.silent {
                let model_path = plan.model.component().main_file(&cfg.dirs.models);
                let size_bytes = std::fs::metadata(&model_path).map(|m| m.len()).unwrap_or(plan.model.component().size);
                if ask_delete(secs, limit, size_bytes)
                    && !stopped(cfg)
                    && delete_model_after_stopping_server(&cfg.slot, &cfg.stop, backend, &model_path)
                {
                    send(cfg, TranslateEvent::ModelsChanged);
                }
            }
            Err(TOutcome::TooSlow)
        }
        CalibrationOutcome::Aborted => Err(TOutcome::Cancelled),
    }
}

fn finish_setup_with(
    cfg: &Config,
    plan: Plan,
    backend: &mut Backend,
    start_server: impl FnMut(&Config, Plan) -> Result<u16, TOutcome>,
) -> TOutcome {
    if stopped(cfg) {
        return TOutcome::Cancelled;
    }
    if cfg.setup_only { TOutcome::Complete } else { translate_with(cfg, plan, backend, start_server) }
}

#[cfg(test)]
fn finish_setup(cfg: &Config, plan: Plan, backend: &mut Backend) -> TOutcome {
    finish_setup_with(cfg, plan, backend, start_llama)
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
            Text { cues: cache.cues().to_vec(), covered: cache.covered().to_vec(), finished: cache.is_complete(cfg.duration) }
        }
        (Source::Track(_), Some(cues)) => Text { cues: cues.clone(), covered: vec![(0.0, cfg.duration)], finished: true },
        (Source::Track(_), None) => Text { cues: Vec::new(), covered: vec![(0.0, cfg.duration)], finished: true },
    }
}

fn start_llama(cfg: &Config, plan: Plan) -> Result<u16, TOutcome> {
    phase(cfg, TPhase::Starting);
    let exe = catalog::LLAMA_SERVER.main_file(&cfg.dirs.models);
    let model = plan.model.component().main_file(&cfg.dirs.models);
    let port = free_port().map_err(|_| TOutcome::Failed(TFail::Engine))?;
    let threads = logic::thread_count(cfg.hardware.cpu.logical as usize);
    let args = logic::llama_args(&model, port, plan.placement, threads);
    let envs = logic::server_env(&cfg.hardware.gpu, plan.placement);
    let log = std::fs::File::create(cfg.dirs.data.join("llama-server.log")).ok();
    let server = Server::start(&exe, &args, &envs, log).map_err(|e| {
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
                log::info!("translate: llama-server ready in {:.1} s", began.elapsed().as_secs_f64());
                return Ok(port);
            }
            Err(_) if cfg.slot.exited() || Instant::now() >= deadline => {
                log::warn!("translate: llama-server did not become ready");
                return Err(if stopped(cfg) { TOutcome::Cancelled } else { TOutcome::Failed(TFail::Engine) });
            }
            Err(_) => {}
        }
    }
}

#[cfg(test)]
fn translate(cfg: &Config, plan: Plan, backend: &mut Backend) -> TOutcome {
    translate_with(cfg, plan, backend, start_llama)
}

fn translate_with(
    cfg: &Config,
    plan: Plan,
    backend: &mut Backend,
    mut start_server: impl FnMut(&Config, Plan) -> Result<u16, TOutcome>,
) -> TOutcome {
    // The lines of a subtitle track are read once; ffmpeg is needed for tracks inside the video.
    let fixed = match &cfg.source {
        Source::Track(track) => {
            if !matches!(track, TrackSource::Srt(_)) && !cfg.ffmpeg.is_file() {
                return TOutcome::Failed(TFail::MissingFfmpeg);
            }
            match load_cues_cancellable(&cfg.ffmpeg, &cfg.media, track, Duration::from_secs(120), &cfg.stop) {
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
        log::warn!("translate: cannot create {}: {e}", cfg.dirs.subtitles.display());
        return TOutcome::Failed(TFail::Unknown);
    }
    // From here on this run is the only writer of the entry (a run that was stopped can no longer write).
    let claim = Claim::new(&key);
    let mut cache = SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media);
    let duration = cfg.duration;
    let show = |cache: &SubtitleCache| send(cfg, TranslateEvent::Track { session: cfg.session, srt: cache.srt_path().to_path_buf() });
    let covered = |cache: &SubtitleCache| {
        send(cfg, TranslateEvent::Covered { session: cfg.session, ranges: cache.covered().to_vec() });
    };
    let progress = |cache: &SubtitleCache, percent| {
        send(cfg, TranslateEvent::Progress { session: cfg.session, percent });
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
    let mut text = Text { cues: Vec::new(), covered: Vec::new(), finished: false };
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
        blocked.extend(logic::gaps(&merge_ranges(text.covered.clone(), planner::GAP_EPS), duration));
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
                log::info!("translate: caught up with the generated subtitles, which are not being generated now");
                return TOutcome::UpTo;
            }
            if idle_since.is_none() {
                phase(cfg, TPhase::Waiting);
            }
            let since = *idle_since.get_or_insert_with(Instant::now);
            if backend.port.is_some() && since.elapsed() >= Duration::from_secs(IDLE_STOP_SECS) {
                log::info!("translate: idle for {} s, stopping llama-server", since.elapsed().as_secs());
                cfg.slot.kill();
                backend.port = None;
            }
            cfg.feed.wait_change(text_version, Duration::from_millis(250));
            continue;
        };
        if idle_since.take().is_some() {
            phase(cfg, TPhase::Translating);
        }
        let inside: Vec<Cue> = text.cues.iter().filter(|c| c.start >= start - 0.01 && c.start < end).cloned().collect();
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
            let earlier: Vec<&Cue> = text.cues.iter().filter(|c| c.start < start - 0.01).collect();
            earlier[earlier.len().saturating_sub(CONTEXT_LINES)..].iter().map(|c| (*c).clone()).collect()
        };
        let port = match ensure_server(cfg, plan, backend, &mut start_server) {
            Ok((p, started_new)) => {
                if started_new {
                    phase(cfg, TPhase::Translating);
                }
                p
            }
            Err(outcome) => return outcome,
        };
        let transport: Arc<dyn HttpTransport> = Arc::new(LocalHttp);
        let mut client = ChatClient::new(transport, &format!("http://127.0.0.1:{port}"), plan.model.id());
        client.timeout = Duration::from_secs(180);
        began_translating.get_or_insert_with(Instant::now);
        let took = Instant::now();
        let translated = match client.translate_cues_detailed(&before, &inside, &cfg.target_name, |_| {}) {
            Ok(cues) => cues,
            Err(_) if stopped(cfg) => return TOutcome::Cancelled,
            Err(e) => {
                let fail = logic::translate_failure(&e);
                failures += 1;
                // The text of the error, never the answer of the service: it may repeat what was sent.
                log::warn!("translate: request failed ({failures}): {}", logic::describe_failure(&e));
                if logic::is_final(fail) || failures >= 3 {
                    return TOutcome::Failed(TFail::Service(fail));
                }
                #[cfg(test)]
                let keep_fixed = backend.fixed_port;
                #[cfg(not(test))]
                let keep_fixed = false;
                if !keep_fixed && cfg.slot.exited() {
                    backend.port = None;
                }
                nap(cfg, Duration::from_secs(2));
                continue;
            }
        };
        failures = 0;
        lines += translated.len();
        log::debug!("translate: {start:.1}-{end:.1} s, {} lines in {:.2} s", translated.len(), took.elapsed().as_secs_f64());
        // Only what was translated counts as done: the rest keeps its text in the track and is tried
        // again, in this run a couple of times and in a later one after that.
        let failed: Vec<(f64, f64)> = translated.iter().filter(|t| !t.done).map(|t| (t.cue.start, t.cue.end)).collect();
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
            // A translation is in the target language by definition: settled from the start.
            cache.lock_language(&cfg.target);
            cache.set_model(plan.model.id());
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
                log::debug!("translate: {lines} lines so far, {:.2} lines/s", lines as f64 / secs);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::Lang;

    #[test]
    fn the_translation_entry_depends_on_target_and_source() {
        assert_eq!(cache_tag("IT", "gen"), "tr-it-gen");
        assert_ne!(cache_tag("it", "emb3"), cache_tag("it", "emb4"));
        // A generated source is told apart by the key of its own entry (spoken language, audio track).
        assert_ne!(cache_tag("it", "0123456789abcdef"), cache_tag("it", "fedcba9876543210"));
        assert_ne!(file_tag(std::path::Path::new("C:/a.srt")), file_tag(std::path::Path::new("C:/b.srt")));
        assert_eq!(file_tag(std::path::Path::new("C:/a.srt")), file_tag(std::path::Path::new("c:\\A.srt")));
    }

    #[test]
    fn an_edited_subtitle_file_is_translated_again() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.srt");
        std::fs::write(&file, "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n").unwrap();
        let first = file_tag(&file);
        assert_eq!(first, file_tag(&file), "stable while the file does not change");
        std::fs::write(&file, "1\n00:00:01,000 --> 00:00:02,000\nHello there\n\n").unwrap();
        assert_ne!(first, file_tag(&file), "the size changed");
        // Same size, later modification time.
        let second = file_tag(&file);
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(std::time::SystemTime::now() + Duration::from_secs(3600)).unwrap();
        assert_ne!(second, file_tag(&file), "the modification time changed");
    }

    #[test]
    fn the_confirmation_names_the_old_model_only_when_it_exists() {
        strings::set_language(Lang::En);
        let dir = tempfile::tempdir().unwrap();
        let light = confirm_text(&[&catalog::LLAMA_SERVER, &catalog::HY_MT3_LIGHT], dir.path());
        assert!(light.contains("31 MB") && light.contains("1348 MB") && light.contains("1379 MB"), "{light}");
        assert!(light.contains("Hy-MT3 1.8B") && light.contains(&dir.path().to_string_lossy().into_owned()), "{light}");
        assert!(!light.contains("Gemma") && !light.contains("Google") && !light.contains("old translation model"), "{light}");

        let accurate = confirm_text(&[&catalog::HY_MT3_ACCURATE], dir.path());
        assert!(accurate.contains("Hy-MT3 7B") && accurate.contains("5146 MB"), "{accurate}");
        assert!(!accurate.contains("old translation model"), "{accurate}");

        // Place a legacy Gemma model in `translation/`: the confirmation now notes it will be deleted.
        let tr_dir = dir.path().join("translation");
        std::fs::create_dir_all(&tr_dir).unwrap();
        let legacy = tr_dir.join(catalog::LEGACY_TRANSLATION_FILES[0]);
        std::fs::write(&legacy, vec![0u8; 2_500_000]).unwrap();
        let with_old = confirm_text(&[&catalog::HY_MT3_LIGHT], dir.path());
        assert!(with_old.contains("old translation model") && with_old.contains("3 MB"), "{with_old}");
    }

    fn gpu_hardware() -> Arc<Hardware> {
        Arc::new(Hardware {
            gpu: super::gpu::GpuInfo {
                kind: logic::Gpu::Discrete,
                name: "Test GPU".into(),
                vram: 12 * super::gpu::GIB,
                index: 0,
            },
            cpu: super::gpu::CpuInfo {
                name: "Test CPU".into(),
                logical: 8,
                avx2: true,
                ram_total: 16 * super::gpu::GIB,
            },
        })
    }

    fn unfit_hardware() -> Arc<Hardware> {
        Arc::new(Hardware {
            gpu: super::gpu::GpuInfo { kind: logic::Gpu::None, name: String::new(), vram: 0, index: 0 },
            cpu: super::gpu::CpuInfo { name: "Old CPU".into(), logical: 2, avx2: false, ram_total: 2 * super::gpu::GIB },
        })
    }

    fn cpu_hardware() -> Arc<Hardware> {
        Arc::new(Hardware {
            gpu: super::gpu::GpuInfo { kind: logic::Gpu::None, name: String::new(), vram: 0, index: 0 },
            cpu: super::gpu::CpuInfo {
                name: "AMD Ryzen 5 3600".into(),
                logical: 12,
                avx2: true,
                ram_total: 16 * super::gpu::GIB,
            },
        })
    }

    fn default_plan() -> Plan {
        Plan { model: TranslationModel::Light, placement: Placement::Gpu }
    }

    fn config(dir: &std::path::Path, events: &Arc<Events>, source: Source, duration: f64) -> Config {
        let media = dir.join("film.mkv");
        std::fs::write(&media, b"x").unwrap();
        Config {
            session: 1,
            owner: 0,
            silent: false,
            setup_only: false,
            choice: TranslationChoice::Auto,
            hardware: gpu_hardware(),
            cpu_check: None,
            force_calibration: false,
            events: Arc::clone(events),
            media,
            duration,
            ffmpeg: "no-ffmpeg".into(),
            dirs: Dirs { models: dir.join("models"), subtitles: dir.join("subtitles"), data: dir.to_path_buf() },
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

    fn local_backend(port: u16) -> Backend {
        Backend { port: Some(port), fixed_port: true }
    }

    /// A fake chat server on loopback: answers `count` requests, each with `reply(request text)`
    /// as the content (or raw response body if prefixed with `RAW `), and returns how many it saw.
    fn chat_server(count: usize, reply: impl Fn(&str) -> String + Send + 'static) -> (u16, std::thread::JoinHandle<usize>) {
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
                        let length = text[..at].to_lowercase().split("content-length: ").nth(1).and_then(|l| l.split("\r\n").next()).and_then(|l| l.trim().parse::<usize>().ok()).unwrap_or(0);
                        if got.len() >= at + 4 + length {
                            break;
                        }
                    }
                }
                let answer = reply(&String::from_utf8_lossy(&got));
                let body = match answer.strip_prefix("RAW ") {
                    Some(raw) => raw.to_string(),
                    None => format!(r#"{{"choices":[{{"message":{{"content":{}}}}}]}}"#, serde_json::to_string(&answer).unwrap()),
                };
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                stream.write_all(head.as_bytes()).unwrap();
                seen += 1;
            }
            seen
        });
        (port, handle)
    }

    #[test]
    fn a_silent_run_that_finds_a_component_missing_is_not_ready_and_does_not_prompt() {
        let dir = tempfile::tempdir().unwrap();
        let events = Events::new();
        let mut cfg = config(dir.path(), &events, Source::Generated { key: "k".into() }, 100.0);
        // Inject a discrete GPU so run() passes hardware selection and reaches the missing-model branch.
        cfg.hardware = gpu_hardware();
        cfg.silent = true;
        let cap = models::capacity(&cfg.hardware, gpu::available_ram(), None);
        let plan = models::choose(cfg.choice, &cap).expect("discrete GPU must yield a viable plan");
        assert!(!logic::missing_translation_components(&cfg.dirs.models, plan.model).is_empty());
        assert_eq!(run(&cfg), TOutcome::NotReady, "the opt-in is not refused by a component that vanished");
    }

    #[test]
    fn only_a_lasting_reason_makes_a_run_a_refusal() {
        use models::CpuReason;
        assert_eq!(unavailable_outcome(Why::Cpu(CpuReason::LowFreeRam)), TOutcome::NotReady);
        for why in [Why::Cpu(CpuReason::NoAvx2), Why::Cpu(CpuReason::FewProcessors), Why::Cpu(CpuReason::LittleRam), Why::TooSlow, Why::NeedsGpu { gib_needed: 7.5 }] {
            assert_eq!(unavailable_outcome(why), TOutcome::Declined, "{why:?}");
        }
    }

    /// A model is never deleted by a run that was cancelled, even when its cancellation came after the last check.
    #[test]
    fn a_cancelled_run_deletes_no_model() {
        let dir = tempfile::tempdir().unwrap();
        let model = dir.path().join("model.gguf");
        std::fs::write(&model, b"m").unwrap();
        let mut backend = Backend::default();
        assert!(!delete_model_after_stopping_server(&ServerSlot::default(), &AtomicBool::new(true), &mut backend, &model));
        assert!(model.is_file());
        assert!(delete_model_after_stopping_server(&ServerSlot::default(), &AtomicBool::new(false), &mut backend, &model));
        assert!(!model.exists());
    }

    /// A calibration run against a fake server that answers with `body`: its outcome and whether a verdict was sent.
    fn calibrate_against(body: String, overridden: bool) -> (TOutcome, Vec<(Option<CpuCheck>, bool)>) {
        let dir = tempfile::tempdir().unwrap();
        let events = Events::new();
        let mut cfg = config(dir.path(), &events, Source::Generated { key: "k".into() }, 30.0);
        cfg.hardware = cpu_hardware();
        cfg.setup_only = true;
        let plan = Plan { model: TranslationModel::Light, placement: Placement::Cpu };
        let (port, served) = chat_server(1, move |_| format!("RAW {body}"));
        let mut backend = Backend { port: None, fixed_port: true };
        let outcome = finish_with_calibration(
            &cfg,
            plan,
            CpuState::Untested,
            &mut backend,
            models::CALIBRATION_MAX_SECS,
            overridden,
            |_, _| Ok(port),
            |_, _, _| panic!("a verdict that was not reached must not ask to delete"),
        );
        served.join().unwrap();
        let verdicts = events
            .drain()
            .into_iter()
            .filter_map(|e| match e {
                CoreEvent::Translate(TranslateEvent::Calibrated { check, persist, .. }) => Some((check, persist)),
                _ => None,
            })
            .collect();
        (outcome, verdicts)
    }

    fn reply_body(content: &str, finish: &str) -> String {
        serde_json::json!({"choices": [{"message": {"content": content}, "finish_reason": finish}]}).to_string()
    }

    #[test]
    fn a_verdict_needs_ten_nonempty_numbered_lines_from_a_complete_answer() {
        let ten = (1..=10).map(|i| format!("{i}. Riga {i}")).collect::<Vec<_>>().join("\n");
        // Ten numbered lines, but the server stopped at its token limit: no verdict.
        let (outcome, verdicts) = calibrate_against(reply_body(&ten, "length"), false);
        assert!(matches!(outcome, TOutcome::Failed(_)), "{outcome:?}");
        assert!(verdicts.is_empty());
        // An empty entry that prose would fill in: no verdict.
        let filled = ten.replace("5. Riga 5", "5.\nsome prose");
        let (outcome, verdicts) = calibrate_against(reply_body(&filled, "stop"), false);
        assert!(matches!(outcome, TOutcome::Failed(_)), "{outcome:?}");
        assert!(verdicts.is_empty());
        // Nine lines: no verdict.
        let nine = (1..=9).map(|i| format!("{i}. Riga {i}")).collect::<Vec<_>>().join("\n");
        assert!(calibrate_against(reply_body(&nine, "stop"), false).1.is_empty());
        // A complete answer gives a verdict that is saved.
        let (outcome, verdicts) = calibrate_against(reply_body(&ten, "stop"), false);
        assert_eq!(outcome, TOutcome::Complete);
        assert!(matches!(verdicts.as_slice(), [(Some(_), true)]), "{verdicts:?}");
    }

    #[test]
    fn an_overridden_calibration_gives_a_verdict_that_is_not_saved() {
        let ten = (1..=10).map(|i| format!("{i}. Riga {i}")).collect::<Vec<_>>().join("\n");
        let (_, verdicts) = calibrate_against(reply_body(&ten, "stop"), true);
        assert!(matches!(verdicts.as_slice(), [(Some(_), false)]), "{verdicts:?}");
    }

    #[test]
    fn setup_without_a_file_stops_before_reading_subtitles() {
        let dir = tempfile::tempdir().unwrap();
        let events = Events::new();
        let mut cfg = config(dir.path(), &events, Source::Generated { key: "k".into() }, 100.0);
        cfg.setup_only = true;
        cfg.media = PathBuf::new();
        assert_eq!(finish_setup(&cfg, default_plan(), &mut Backend::default()), TOutcome::Complete);
        assert!(!cfg.dirs.subtitles.exists());
    }

    #[test]
    fn a_whole_translation_runs_against_a_local_service_and_resumes_complete() {
        let dir = tempfile::tempdir().unwrap();
        let srt = dir.path().join("a.srt");
        std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n2\n00:00:40,000 --> 00:00:41,000\nBye\n\n").unwrap();
        let events = Events::new();
        let cfg = config(dir.path(), &events, Source::Track(TrackSource::Srt(srt)), 60.0);
        let (port, served) = chat_server(2, |request| if request.contains("1. Hello") { "1. Ciao".into() } else { "1. Addio".into() });
        assert_eq!(translate(&cfg, default_plan(), &mut local_backend(port)), TOutcome::Complete);
        assert_eq!(served.join().unwrap(), 2);
        let key = cache_key_for_file(&cfg.media, 0, &cache_tag("it", "t")).unwrap();
        let cache = SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media);
        let texts: Vec<_> = cache.cues().iter().map(|c| (c.start, c.text.as_str())).collect();
        assert_eq!(texts, [(1.0, "Ciao"), (40.0, "Addio")]);
        assert!(cache.is_complete(60.0));
        let reported = events.drain();
        for (i, event) in reported.iter().enumerate() {
            if let CoreEvent::Translate(TranslateEvent::Progress { session, .. }) = event {
                assert!(matches!(reported.get(i + 1), Some(CoreEvent::Translate(TranslateEvent::Covered { session: s, .. })) if s == session));
            }
        }
        // A second run finds everything done and asks nothing.
        assert_eq!(translate(&cfg, default_plan(), &mut local_backend(1)), TOutcome::Complete);
        let reported = events.drain();
        let ranges = reported.iter().find_map(|event| match event {
            CoreEvent::Translate(TranslateEvent::Covered { session, ranges }) if *session == cfg.session => Some(ranges.as_slice()),
            _ => None,
        });
        assert_eq!(ranges, Some(cache.covered()));
    }

    #[test]
    fn cache_lookup_finds_only_the_requested_translation_with_cues() {
        let dir = tempfile::tempdir().unwrap();
        let events = Events::new();
        let cfg = config(dir.path(), &events, Source::Generated { key: "gen0".into() }, 60.0);
        let lookup = |target, source_tag| check_cache(&cfg.dirs, &cfg.media, target, source_tag, cfg.duration);
        assert_eq!(lookup("it", "t"), None);

        std::fs::create_dir_all(&cfg.dirs.subtitles).unwrap();
        let key = cache_key_for_file(&cfg.media, 0, &cache_tag("it", "t")).unwrap();
        let mut cache = SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media);
        cache.add_chunk((0.0, 10.0), Vec::new()).unwrap();
        assert_eq!(lookup("it", "t"), None);

        cache.add_chunk((10.0, 20.0), vec![Cue::new(11.0, 12.0, "Ciao")]).unwrap();
        assert_eq!(lookup("IT", "t"), Some((cache.srt_path().to_path_buf(), false)));
        cache.mark_complete().unwrap();
        assert_eq!(lookup("it", "t"), Some((cache.srt_path().to_path_buf(), true)));
        assert_eq!(lookup("en", "t"), None);
        assert_eq!(lookup("it", "e3"), None);
    }

    #[test]
    fn a_final_failure_stops_the_translation_without_retrying() {
        let dir = tempfile::tempdir().unwrap();
        let srt = dir.path().join("a.srt");
        std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n").unwrap();
        let events = Events::new();
        let cfg = config(dir.path(), &events, Source::Track(TrackSource::Srt(srt)), 60.0);
        let (port, served) = chat_server(1, |_| "RAW not-json".into());
        assert_eq!(translate(&cfg, default_plan(), &mut local_backend(port)), TOutcome::Failed(TFail::Service(logic::TranslateFail::Other)));
        assert_eq!(served.join().unwrap(), 1);
    }

    #[test]
    fn a_404_from_the_local_server_stops_after_a_single_attempt() {
        use std::io::{Read, Write};
        use std::sync::atomic::AtomicUsize;

        let dir = tempfile::tempdir().unwrap();
        let srt = dir.path().join("a.srt");
        std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n").unwrap();
        let events = Events::new();
        let cfg = config(dir.path(), &events, Source::Track(TrackSource::Srt(srt)), 60.0);

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let attempts = Arc::new(AtomicUsize::new(0));
        let done = Arc::new(AtomicBool::new(false));
        let (attempts_srv, done_srv) = (Arc::clone(&attempts), Arc::clone(&done));
        let handle = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if done_srv.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(mut stream) = stream else { break };
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    let n = stream.read(&mut buf).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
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
                attempts_srv.fetch_add(1, Ordering::SeqCst);
                let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nnot found");
            }
        });

        let outcome = translate(&cfg, default_plan(), &mut local_backend(port));
        done.store(true, Ordering::SeqCst);
        let _ = std::net::TcpStream::connect(("127.0.0.1", port));
        handle.join().unwrap();

        assert_eq!(outcome, TOutcome::Failed(TFail::Service(logic::TranslateFail::Server(404))));
        assert_eq!(attempts.load(Ordering::SeqCst), 1, "HTTP 404 must stop at once without retrying");
    }

    /// A generated entry with the lines of `0..60` s of a 100 s file; the generation is not running.
    fn generated_entry(cfg: &Config, key: &str) {
        std::fs::create_dir_all(&cfg.dirs.subtitles).unwrap();
        let mut generated = SubtitleCache::open(&cfg.dirs.subtitles, key, &cfg.media);
        generated.add_chunk((0.0, 60.0), vec![Cue::new(1.0, 2.0, "Hello"), Cue::new(50.0, 51.0, "Bye")]).unwrap();
    }

    #[test]
    fn a_translation_that_caught_up_with_stopped_generation_ends_and_does_not_poll() {
        let dir = tempfile::tempdir().unwrap();
        let events = Events::new();
        let cfg = config(dir.path(), &events, Source::Generated { key: "gen0".into() }, 100.0);
        generated_entry(&cfg, "gen0");
        // The lines are 30 s chunks apart: one request each.
        let (port, served) = chat_server(2, |request| if request.contains("1. Hello") { "1. Ciao".into() } else { "1. Addio".into() });
        let began = Instant::now();
        assert_eq!(translate(&cfg, default_plan(), &mut local_backend(port)), TOutcome::UpTo, "what exists is translated, then it ends");
        assert!(began.elapsed() < Duration::from_secs(10));
        assert_eq!(served.join().unwrap(), 2);
        let key = cache_key_for_file(&cfg.media, 0, &cache_tag("it", "t")).unwrap();
        let cache = SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media);
        assert_eq!(cache.cues().iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["Ciao", "Addio"]);
        assert_eq!(cache.covered(), [(0.0, 60.0)]);
        assert!(!cache.is_complete(100.0), "not marked complete: more text may come");
    }

    #[test]
    fn a_translation_follows_running_generation_and_goes_on_when_it_grows() {
        let dir = tempfile::tempdir().unwrap();
        let events = Events::new();
        let cfg = config(dir.path(), &events, Source::Generated { key: "gen1".into() }, 100.0);
        generated_entry(&cfg, "gen1");
        let run_id = cfg.feed.started();
        cfg.feed.entry(run_id, "gen1");
        let (port, served) = chat_server(3, |request| if request.contains("1. Hello") { "1. Ciao".into() } else if request.contains("1. Bye") { "1. Addio".into() } else { "1. Ancora".into() });
        let (feed, subtitles, media) = (Arc::clone(&cfg.feed), cfg.dirs.subtitles.clone(), cfg.media.clone());
        let more = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(600));
            let mut generated = SubtitleCache::open(&subtitles, "gen1", &media);
            generated.add_chunk((60.0, 100.0), vec![Cue::new(70.0, 71.0, "Again")]).unwrap();
            generated.mark_complete().unwrap();
            feed.grew();
            feed.ended(run_id);
        });
        assert_eq!(translate(&cfg, default_plan(), &mut local_backend(port)), TOutcome::Complete);
        more.join().unwrap();
        assert_eq!(served.join().unwrap(), 3);
    }

    #[test]
    fn a_stopped_run_never_writes_after_a_new_one_took_over() {
        let dir = tempfile::tempdir().unwrap();
        let srt = dir.path().join("a.srt");
        std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n").unwrap();
        let events = Events::new();
        let cfg = config(dir.path(), &events, Source::Track(TrackSource::Srt(srt)), 60.0);
        // The service answers while the run is cancelled: the answer must not reach the cache.
        let stop = Arc::clone(&cfg.stop);
        let (port, served) = chat_server(1, move |_| {
            stop.store(true, Ordering::SeqCst);
            "1. Ciao".into()
        });
        assert_eq!(translate(&cfg, default_plan(), &mut local_backend(port)), TOutcome::Cancelled);
        served.join().unwrap();
        let key = cache_key_for_file(&cfg.media, 0, &cache_tag("it", "t")).unwrap();
        assert!(SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media).cues().is_empty());
    }

    #[test]
    fn a_line_the_model_cannot_give_back_is_kept_but_not_counted_as_done_and_tried_a_couple_of_times() {
        let dir = tempfile::tempdir().unwrap();
        let srt = dir.path().join("a.srt");
        std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:03,000\nHello\n\n").unwrap();
        let events = Events::new();
        let cfg = config(dir.path(), &events, Source::Track(TrackSource::Srt(srt)), 30.0);
        // Every answer is nonsense: batch and single line both fail, in each of the two tries.
        let (port, served) = chat_server(4, |_| "5. wrong number".into());
        assert_eq!(translate(&cfg, default_plan(), &mut local_backend(port)), TOutcome::UpTo);
        assert_eq!(served.join().unwrap(), 4, "two tries of two requests, then it gives up for this run");
        let key = cache_key_for_file(&cfg.media, 0, &cache_tag("it", "t")).unwrap();
        let cache = SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media);
        assert_eq!(cache.cues().iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["Hello"], "shown untranslated");
        assert!(!cache.is_complete(30.0), "so that a later run tries again");
        assert_eq!(cache.covered(), [(0.0, 1.0), (3.0, 30.0)]);
        // A later run gets it right and completes the entry, replacing the original text.
        let (port, served) = chat_server(1, |_| "1. Ciao".into());
        assert_eq!(translate(&cfg, default_plan(), &mut local_backend(port)), TOutcome::Complete);
        served.join().unwrap();
        let cache = SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media);
        assert_eq!(cache.cues().iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["Ciao"]);
        assert!(cache.is_complete(30.0));
    }

    #[test]
    fn a_complete_cache_hit_is_served_without_the_model() {
        let dir = tempfile::tempdir().unwrap();
        let events = Events::new();
        let mut cfg = config(dir.path(), &events, Source::Generated { key: "gen0".into() }, 60.0);
        cfg.hardware = unfit_hardware();
        cfg.silent = true;
        assert!(!cfg.dirs.models.exists(), "no model or engine is installed");

        std::fs::create_dir_all(&cfg.dirs.subtitles).unwrap();
        let key = cache_key_for_file(&cfg.media, 0, &cache_tag("it", "t")).unwrap();
        let mut cache = SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media);
        cache.add_chunk((0.0, 30.0), vec![Cue::new(1.0, 2.0, "Ciao")]).unwrap();
        // Partial cache still needs new work, which the unfit PC cannot do.
        assert_eq!(run(&cfg), TOutcome::Declined);

        // Once complete, the cached translation is served without any model or hardware check.
        cache.mark_complete().unwrap();
        events.drain();
        assert_eq!(run(&cfg), TOutcome::Complete);
        let reported = events.drain();
        let expected_srt = cache.srt_path().to_path_buf();
        assert!(reported.iter().any(|e| matches!(
            e,
            CoreEvent::Translate(TranslateEvent::Track { session: 1, srt }) if *srt == expected_srt
        )));
        assert!(reported.iter().any(|e| matches!(
            e,
            CoreEvent::Translate(TranslateEvent::Progress { session: 1, percent: 100 })
        )));
    }

    #[test]
    fn new_cues_record_the_model_id_in_the_sidecar() {
        let dir = tempfile::tempdir().unwrap();
        let srt = dir.path().join("a.srt");
        std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n").unwrap();
        let events = Events::new();
        let cfg = config(dir.path(), &events, Source::Track(TrackSource::Srt(srt)), 30.0);
        let plan = Plan { model: TranslationModel::Accurate, placement: Placement::Gpu };
        let saw_model = Arc::new(AtomicBool::new(false));
        let saw_model_srv = Arc::clone(&saw_model);
        let (port, served) = chat_server(1, move |request| {
            if request.contains(TranslationModel::Accurate.id()) && !request.contains("\"gemma\"") {
                saw_model_srv.store(true, Ordering::SeqCst);
            }
            "1. Ciao".into()
        });
        assert_eq!(translate(&cfg, plan, &mut local_backend(port)), TOutcome::Complete);
        served.join().unwrap();
        assert!(saw_model.load(Ordering::SeqCst), "request must carry the active model id, not gemma");

        // Cache key does not include the model; the sidecar records the model id and target language.
        let key = cache_key_for_file(&cfg.media, 0, &cache_tag("it", "t")).unwrap();
        let cache = SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media);
        assert_eq!(cache.model(), TranslationModel::Accurate.id());
        assert_eq!(cache.language(), Some("it"));
    }

    #[test]
    fn calibration_reuses_the_server_on_success() {
        let dir = tempfile::tempdir().unwrap();
        let srt = dir.path().join("a.srt");
        std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n").unwrap();
        let events = Events::new();
        let mut cfg = config(dir.path(), &events, Source::Track(TrackSource::Srt(srt)), 30.0);
        cfg.hardware = cpu_hardware();
        let plan = Plan { model: TranslationModel::Light, placement: Placement::Cpu };

        let cal_reply = (1..=10).map(|i| format!("{i}. Riga {i}")).collect::<Vec<_>>().join("\n");
        let (port, served) = chat_server(2, move |request| {
            if request.contains(models::CALIBRATION_LINES[0]) {
                assert!(request.contains(models::CALIBRATION_LINES[9]), "all 10 calibration lines must be sent");
                assert!(request.contains(TranslationModel::Light.id()));
                cal_reply.clone()
            } else {
                assert!(request.contains("1. Hello"));
                "1. Ciao".into()
            }
        });

        let mut starts = 0usize;
        let mut backend = Backend { port: None, fixed_port: true };
        let outcome = finish_with_calibration(
            &cfg,
            plan,
            CpuState::Untested,
            &mut backend,
            models::CALIBRATION_MAX_SECS,
            false,
            |_cfg, p| {
                assert_eq!(p, plan);
                starts += 1;
                Ok(port)
            },
            |_, _, _| panic!("passing calibration must not ask to delete"),
        );
        assert_eq!(outcome, TOutcome::Complete);
        assert_eq!(starts, 1, "calibration and translation share a single llama-server");
        assert_eq!(served.join().unwrap(), 2);

        let calibrated = events.drain().into_iter().find_map(|e| match e {
            CoreEvent::Translate(TranslateEvent::Calibrated { session: 1, check, persist: true }) => check,
            _ => None,
        });
        let check = calibrated.expect("passing calibration must emit a check to save");
        assert_eq!(check.cpu, "AMD Ryzen 5 3600");
        assert_eq!(check.model, TranslationModel::Light.id());
        assert_eq!(check.limit, models::CALIBRATION_MAX_SECS);
        assert!(check.secs <= check.limit);

        // An aborted calibration (invalid response) is not TooSlow, saves nothing, and does not ask to delete.
        let (bad_port, bad_served) = chat_server(1, |_| "RAW not-json".into());
        let mut bad_backend = Backend { port: None, fixed_port: true };
        let bad_outcome = finish_with_calibration(
            &cfg,
            plan,
            CpuState::Untested,
            &mut bad_backend,
            models::CALIBRATION_MAX_SECS,
            false,
            |_, _| Ok(bad_port),
            |_, _, _| panic!("aborted calibration must not ask to delete"),
        );
        bad_served.join().unwrap();
        assert_eq!(bad_outcome, TOutcome::Failed(TFail::Service(logic::TranslateFail::Other)));
        assert!(
            !events.drain().iter().any(|e| matches!(e, CoreEvent::Translate(TranslateEvent::Calibrated { .. }))),
            "aborted calibration must not save a verdict"
        );
    }

    #[test]
    fn the_model_is_deleted_only_after_the_server_has_stopped() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = tempfile::tempdir().unwrap();
        let engine_dir = catalog::LLAMA_SERVER.install_dir(dir.path());
        let model_dir = catalog::HY_MT3_LIGHT.install_dir(dir.path());
        std::fs::create_dir_all(&engine_dir).unwrap();
        std::fs::create_dir_all(&model_dir).unwrap();
        let engine_path = catalog::LLAMA_SERVER.main_file(dir.path());
        let model_path = catalog::HY_MT3_LIGHT.main_file(dir.path());
        std::fs::write(&engine_path, b"engine").unwrap();
        std::fs::write(&model_path, b"model-bytes").unwrap();

        // Hand an exclusively opened handle on the model file to a real child process in ServerSlot
        // (and drop our own handle when `Server::start` returns) so only the running child keeps
        // the model file undeletable, just like llama-server mapping the GGUF file.
        let held = std::fs::OpenOptions::new().write(true).share_mode(0).open(&model_path).unwrap();
        let system = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| "C:/Windows".into());
        let ping = system.join("System32").join("PING.EXE");
        let args: Vec<std::ffi::OsString> = ["-n", "30", "127.0.0.1"].map(Into::into).to_vec();
        let slot = ServerSlot::default();
        slot.set(Server::start(&ping, &args, &[], Some(held)).unwrap());
        let mut backend = Backend { port: Some(9999), fixed_port: false };

        assert!(
            std::fs::remove_file(&model_path).is_err(),
            "while the server child is alive, deleting the locked model file must fail"
        );

        let stop = AtomicBool::new(false);
        assert!(delete_model_after_stopping_server(&slot, &stop, &mut backend, &model_path));
        assert!(slot.exited() && !slot.is_running());
        assert_eq!(backend.port, None);
        assert!(!model_path.exists(), "model file must be deleted once the server stopped");
        assert!(engine_path.is_file(), "llama-server engine must not be deleted");
    }

    #[test]
    fn legacy_model_is_deleted_only_after_the_new_one_is_verified() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = tempfile::tempdir().unwrap();
        let tr_dir = dir.path().join("translation");
        std::fs::create_dir_all(&tr_dir).unwrap();
        let legacy = tr_dir.join(catalog::LEGACY_TRANSLATION_FILES[0]);
        let legacy_bytes = b"old gemma model data";
        std::fs::write(&legacy, legacy_bytes).unwrap();

        let good_payload = b"hello world";
        let fake_model = Component {
            size: good_payload.len() as u64,
            sha256: "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9",
            ..catalog::HY_MT3_LIGHT
        };
        let new_model_path = fake_model.main_file(dir.path());

        // 1. New model has the right byte size but wrong SHA-256 -> Gemma stays.
        std::fs::write(&new_model_path, b"hello there").unwrap();
        assert!(fake_model.installed(dir.path()), "size-only installed() passes");
        let go = AtomicBool::new(false);
        assert_eq!(cleanup_legacy_if_verified(dir.path(), &fake_model, false, &go), 0);
        assert!(legacy.is_file(), "size alone must never delete the legacy model");

        // 2. Cancelled download -> Gemma stays.
        assert_eq!(logic::cleanup_legacy(dir.path(), false), 0);
        assert!(legacy.is_file());

        // 3. Locked legacy file does not fail or panic, and returns 0.
        std::fs::write(&new_model_path, good_payload).unwrap();
        let lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(&legacy).unwrap();
        assert_eq!(cleanup_legacy_if_verified(dir.path(), &fake_model, false, &go), 0);
        assert!(legacy.is_file());
        drop(lock);

        // A cancellation that came while the new model was being verified keeps the old one.
        let cancelled = AtomicBool::new(true);
        assert_eq!(cleanup_legacy_if_verified(dir.path(), &fake_model, false, &cancelled), 0);
        assert_eq!(cleanup_legacy_if_verified(dir.path(), &fake_model, true, &cancelled), 0);
        assert!(legacy.is_file(), "a cancelled run must not delete the legacy model");

        // A model that is not there any more is not "just downloaded" either.
        std::fs::remove_file(&new_model_path).unwrap();
        assert_eq!(cleanup_legacy_if_verified(dir.path(), &fake_model, true, &go), 0);
        assert!(legacy.is_file());
        std::fs::write(&new_model_path, good_payload).unwrap();

        // 4. Verified new model + unlocked legacy file -> Gemma is deleted and its size returned.
        assert_eq!(cleanup_legacy_if_verified(dir.path(), &fake_model, false, &go), legacy_bytes.len() as u64);
        assert!(!legacy.exists());
        assert!(logic::legacy_translation_files(dir.path()).is_empty());
    }
}
