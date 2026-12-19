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
use crate::video::engine::{CoreEvent, Events};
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
mod tests;
