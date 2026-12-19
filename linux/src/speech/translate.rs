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

use super::coord::{Claim, Feed};
use super::engine::{self, Resolution};
use super::gpu::{self, Hardware};
use super::logic::{self, IDLE_STOP_SECS};
use super::models::{self, CalibrationOutcome, CpuState, Placement, Plan, Why};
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

fn format_gib(gib: f32) -> String {
    if (gib - gib.round()).abs() < 0.05 {
        format!("{}", gib.round() as u32)
    } else {
        format!("{gib:.1}")
    }
}

/// The words that say why local translation cannot run on this computer.
pub fn unavailable_reason_text(why: Why) -> String {
    let reason = match why {
        Why::Cpu(models::CpuReason::NoAvx2) => strings::text(Key::TranslationCpuNoAvx2).to_string(),
        Why::Cpu(models::CpuReason::FewProcessors) => {
            strings::text(Key::TranslationCpuFewProcessors).to_string()
        }
        Why::Cpu(models::CpuReason::LittleRam) => {
            strings::text(Key::TranslationCpuLittleRam).to_string()
        }
        Why::Cpu(models::CpuReason::LowFreeRam) => {
            strings::text(Key::TranslationCpuLowFreeRam).to_string()
        }
        Why::TooSlow => strings::text(Key::TranslationTooSlowReason).to_string(),
        Why::NeedsGpu { gib_needed } => strings::text_with(
            Key::TranslationNeedsGpu,
            &[("size", &format_gib(gib_needed))],
        ),
    };
    strings::text_with(Key::TranslationUnavailable, &[("reason", &reason)])
}

/// How a run ends when no plan fits: a lasting reason is a refusal that undoes an opt-in, a passing
/// one (little free memory right now) is only not-ready.
fn unavailable_outcome(why: Why) -> TOutcome {
    if why.is_temporary() {
        TOutcome::NotReady
    } else {
        TOutcome::Declined
    }
}

fn calibration_slow_text(secs: f64, limit: f64, model_bytes: u64) -> String {
    strings::text_with(
        Key::TranslationCalibrationSlow,
        &[
            ("secs", &format!("{secs:.1}")),
            ("limit", &format!("{}", limit.round() as u64)),
            ("size", &logic::megabytes(model_bytes).to_string()),
        ],
    )
}

/// What the confirmation of the local model says: the parts, the total, the folder, and a note
/// about deleting the old model when one is on disk.
pub fn confirm_text(components: &[&Component], folder: &Path) -> String {
    let items: Vec<String> = components
        .iter()
        .map(|c| {
            let name = match c.id {
                id if id == catalog::LLAMA_SERVER.id => Key::TranslationComponentEngine,
                id if id == catalog::HY_MT3_ACCURATE.id => Key::TranslationComponentModelAccurate,
                _ if c.kind == catalog::ComponentKind::TranslationEngine => {
                    Key::TranslationComponentEngine
                }
                _ => Key::TranslationComponentModelLight,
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
        let note = strings::text_with(
            Key::TranslationConfirmDeleteOld,
            &[(
                "size",
                &logic::megabytes(logic::legacy_translation_bytes(folder)).to_string(),
            )],
        );
        text.push('\n');
        text.push_str(&note);
    }
    text
}

/// Held while a model file is verified and the old one is removed on its account, and while a model
/// is deleted: runs of different sessions never see one of them half done.
static MODEL_FILES: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Removes the old translation files only after `model` has been verified by SHA-256 (just
/// downloaded and still there, or checked on disk here) and the run was not cancelled meanwhile.
/// Never trusts the size alone.
fn cleanup_legacy_if_verified(
    root: &Path,
    model: &Component,
    just_downloaded: bool,
    stop: &AtomicBool,
) -> u64 {
    if logic::legacy_translation_files(root).is_empty() {
        return 0;
    }
    let _files = MODEL_FILES.lock().unwrap_or_else(|e| e.into_inner());
    let verified = if just_downloaded {
        model.main_file(root).is_file()
    } else {
        install::verify_component(root, model)
    };
    // Hashing takes long: a cancellation that came meanwhile leaves the old model where it is.
    logic::cleanup_legacy(root, verified && !stop.load(Ordering::SeqCst))
}

/// Stops the running `llama-server` and waits for it to exit before removing `model_path`, leaving
/// the engine untouched. True when the file is gone. A run cancelled meanwhile deletes nothing.
fn delete_model_after_stopping_server(
    slot: &ServerSlot,
    stop: &AtomicBool,
    backend: &mut Backend,
    model_path: &Path,
) -> bool {
    slot.stop_and_wait();
    backend.forget_server();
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

/// How the translation reaches its model.
enum Backend {
    /// `llama-server` on this computer, started when needed, with the model and the place the
    /// choice from the hardware gave.
    Local {
        exe: PathBuf,
        plan: Plan,
        port: Option<u16>,
    },
    /// A chat server that is already running (tests only).
    #[cfg(test)]
    Fixed(ChatClient),
}

impl Backend {
    /// A client of the running server, starting one when there is none (or it died).
    fn ensure_client(&mut self, cfg: &Config) -> Result<ChatClient, TOutcome> {
        match self {
            #[cfg(test)]
            Backend::Fixed(client) => Ok(client.clone()),
            Backend::Local { exe, plan, port } => {
                let p = match *port {
                    Some(p) if !cfg.slot.exited() => p,
                    _ => {
                        let p = start_llama(cfg, exe, *plan)?;
                        *port = Some(p);
                        p
                    }
                };
                let transport: Arc<dyn HttpTransport> = Arc::new(LocalHttp);
                let mut client =
                    ChatClient::new(transport, &format!("http://127.0.0.1:{p}"), plan.model.id());
                client.timeout = Duration::from_secs(180);
                Ok(client)
            }
        }
    }

    /// The server was stopped: the next request starts a new one.
    fn forget_server(&mut self) {
        // In tests there is a second kind of backend, so the pattern can fail.
        #[allow(irrefutable_let_patterns)]
        if let Backend::Local { port, .. } = self {
            *port = None;
        }
    }
}

/// What the local engine needs before it can start.
pub enum LocalPlan {
    /// This computer cannot translate locally in this version (no engine can be had).
    Unavailable,
    Ready {
        exe: PathBuf,
        download: Option<&'static Component>,
    },
}

/// Where the engine comes from: the search of [`engine::resolve_llama_here`], and "unavailable" when
/// there is no engine and none that can be downloaded (the Flatpak, or a release not published yet).
pub fn local_plan(resolution: Resolution, models: &Path) -> LocalPlan {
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
    if stopped(cfg) {
        return TOutcome::Cancelled;
    }
    // A complete saved translation is served before the engine or the model are looked at: only new
    // translation work needs them.
    if !cfg.setup_only
        && !cfg.force_calibration
        && let Some((srt, true)) = check_cache(
            &cfg.dirs,
            &cfg.media,
            &cfg.target,
            &cfg.source_tag,
            cfg.duration,
        )
    {
        send(
            cfg,
            TranslateEvent::Progress {
                session: cfg.session,
                percent: 100,
            },
        );
        send(
            cfg,
            TranslateEvent::Covered {
                session: cfg.session,
                ranges: vec![(0.0, cfg.duration)],
            },
        );
        send(
            cfg,
            TranslateEvent::Track {
                session: cfg.session,
                srt,
            },
        );
        return TOutcome::Complete;
    }
    #[cfg(test)]
    if let Some(port) = cfg.test_server {
        let client = ChatClient::new(
            Arc::new(LocalHttp),
            &format!("http://127.0.0.1:{port}"),
            "m",
        );
        let mut backend = Backend::Fixed(client);
        return translate(cfg, &mut backend);
    }
    let LocalPlan::Ready { exe, download } = local_plan(
        engine::resolve_llama_here(&cfg.dirs.models),
        &cfg.dirs.models,
    ) else {
        if !cfg.silent {
            ask(
                cfg,
                strings::text(Key::TranslationLocalUnavailable).to_string(),
                AskKind::Ok,
                None,
            );
        }
        return TOutcome::Declined;
    };
    let saved_check = (!cfg.force_calibration)
        .then_some(cfg.cpu_check.as_ref())
        .flatten();
    let cap = models::capacity(&cfg.hardware, gpu::available_ram(), saved_check);
    let Some(plan) = models::choose(cfg.choice, &cap) else {
        let why = models::availability(catalog::TranslationModel::Light, &cap)
            .err()
            .unwrap_or(Why::TooSlow);
        if !cfg.silent {
            ask(cfg, unavailable_reason_text(why), AskKind::Ok, None);
        }
        return unavailable_outcome(why);
    };
    let model = plan.model.component();
    let missing = logic::missing_translation_components(&cfg.dirs.models, download, plan.model);
    let mut downloaded_model = false;
    if !missing.is_empty() {
        // The window found everything installed a moment ago: this is not a refusal of the user.
        if cfg.silent {
            return TOutcome::NotReady;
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
        let downloaded =
            install::download_all(&missing, &cfg.dirs.models, &cfg.stop, |_, percent| {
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
        downloaded_model = missing.iter().any(|c| c.id == model.id);
        send(cfg, TranslateEvent::ModelsChanged);
    }
    if stopped(cfg) {
        return TOutcome::Cancelled;
    }
    if cleanup_legacy_if_verified(&cfg.dirs.models, model, downloaded_model, &cfg.stop) > 0 {
        send(cfg, TranslateEvent::ModelsChanged);
    }
    let overrides = models::DebugOverrides::from_env();
    let limit = models::calibration_limit(&overrides);
    let mut backend = Backend::Local {
        exe,
        plan,
        port: None,
    };
    finish_with_calibration(
        cfg,
        plan,
        cap.cpu,
        &mut backend,
        (limit, overrides.fakes_verdict()),
        |secs, limit, size_bytes| {
            let text = calibration_slow_text(secs, limit, size_bytes);
            ask(cfg, text, AskKind::DeleteKeep, None)
        },
    )
}

/// Runs the processor check when the plan uses the processor and the verdict is not known yet (or a
/// new check is forced), reusing the server it started for the translation when the check passes.
fn finish_with_calibration(
    cfg: &Config,
    plan: Plan,
    cpu_state: CpuState,
    backend: &mut Backend,
    (limit, overridden): (f64, bool),
    ask_delete: impl FnOnce(f64, f64, u64) -> bool,
) -> TOutcome {
    if stopped(cfg) {
        return TOutcome::Cancelled;
    }
    let needs_calibration = plan.placement == Placement::Cpu
        && (cfg.force_calibration || cpu_state == CpuState::Untested);
    if needs_calibration
        && let Err(outcome) = calibrate_cpu(cfg, plan, backend, (limit, overridden), ask_delete)
    {
        return outcome;
    }
    if cfg.setup_only {
        return TOutcome::Complete;
    }
    translate(cfg, backend)
}

/// Translates ten fixed lines on the processor and times it. A processor that is too slow ends the
/// run (after offering to delete the model); one that passes keeps its server for the translation.
fn calibrate_cpu(
    cfg: &Config,
    plan: Plan,
    backend: &mut Backend,
    (limit, overridden): (f64, bool),
    ask_delete: impl FnOnce(f64, f64, u64) -> bool,
) -> Result<(), TOutcome> {
    send(
        cfg,
        TranslateEvent::Calibrating {
            session: cfg.session,
        },
    );
    let client = backend.ensure_client(cfg)?;
    let lines: Vec<String> = models::CALIBRATION_LINES
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    let began = Instant::now();
    let result = client.translate_batch(&[], &lines, &cfg.target_name);
    let elapsed = began.elapsed();
    if stopped(cfg) {
        return Err(TOutcome::Cancelled);
    }
    if let Err(e) = result {
        log::warn!(
            "translate: processor check aborted: {}",
            logic::describe_failure(&e)
        );
        return Err(TOutcome::Failed(TFail::Service(logic::translate_failure(
            &e,
        ))));
    }
    let outcome = models::classify(elapsed, limit);
    // A verdict under the calibration-time override still counts for this session, but is not saved.
    let check = models::to_save(
        outcome,
        &cfg.hardware.cpu.name,
        plan.model.id(),
        limit,
        false,
    );
    send(
        cfg,
        TranslateEvent::Calibrated {
            session: cfg.session,
            check,
            persist: !overridden,
        },
    );
    match outcome {
        CalibrationOutcome::Passed(secs) => {
            log::info!("translate: processor check passed ({secs:.1} s <= {limit:.1} s)");
            Ok(())
        }
        CalibrationOutcome::TooSlow(secs) => {
            log::info!("translate: processor check too slow ({secs:.1} s > {limit:.1} s)");
            if !cfg.silent {
                let model_path = plan.model.component().main_file(&cfg.dirs.models);
                let size = std::fs::metadata(&model_path)
                    .map(|m| m.len())
                    .unwrap_or(plan.model.component().size);
                if ask_delete(secs, limit, size)
                    && !stopped(cfg)
                    && delete_model_after_stopping_server(
                        &cfg.slot,
                        &cfg.stop,
                        backend,
                        &model_path,
                    )
                {
                    send(cfg, TranslateEvent::ModelsChanged);
                }
            }
            Err(TOutcome::TooSlow)
        }
        CalibrationOutcome::Aborted => Err(TOutcome::Cancelled),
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

fn start_llama(cfg: &Config, exe: &Path, plan: Plan) -> Result<u16, TOutcome> {
    phase(cfg, TPhase::Starting);
    let model = plan.model.component().main_file(&cfg.dirs.models);
    let port = free_port().map_err(|_| TOutcome::Failed(TFail::Engine))?;
    let threads = logic::thread_count(cfg.hardware.cpu.logical as usize);
    let args = logic::llama_args(&model, port, plan.placement, threads);
    let envs = logic::server_env(&cfg.hardware.gpu, plan.placement);
    let log = std::fs::File::create(cfg.dirs.data.join("llama-server.log")).ok();
    let server = Server::start(exe, &args, &envs, log).map_err(|e| {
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

fn translate(cfg: &Config, backend: &mut Backend) -> TOutcome {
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
            TranslateEvent::Covered {
                session: cfg.session,
                ranges: cache.covered().to_vec(),
            },
        );
        send(
            cfg,
            TranslateEvent::Track {
                session: cfg.session,
                srt: cache.srt_path().to_path_buf(),
            },
        )
    };
    let mut last_percent = logic::coverage_percent(cache.covered(), duration);
    send(
        cfg,
        TranslateEvent::Progress {
            session: cfg.session,
            percent: last_percent,
        },
    );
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
                        send(
                            cfg,
                            TranslateEvent::Progress {
                                session: cfg.session,
                                percent: 100,
                            },
                        );
                        TOutcome::Complete
                    }
                };
            }
            // Something is left that the model could not do: this run is done with it.
            if text.finished || generated_key.is_none() {
                send(
                    cfg,
                    TranslateEvent::Progress {
                        session: cfg.session,
                        percent: last_percent,
                    },
                );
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
            if matches!(backend, Backend::Local { port: Some(_), .. })
                && since.elapsed() >= Duration::from_secs(IDLE_STOP_SECS)
            {
                log::info!(
                    "translate: idle for {} s, stopping llama-server",
                    since.elapsed().as_secs()
                );
                cfg.slot.kill();
                // In tests there is a second kind of backend, so the pattern can fail.
                #[allow(irrefutable_let_patterns)]
                if let Backend::Local { port, .. } = backend {
                    *port = None;
                }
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
        let client = match backend {
            #[cfg(test)]
            Backend::Fixed(client) => client.clone(),
            Backend::Local { exe, plan, port } => {
                let port = match *port {
                    Some(p) if !cfg.slot.exited() => p,
                    _ => match start_llama(cfg, exe, *plan) {
                        Ok(p) => {
                            *port = Some(p);
                            phase(cfg, TPhase::Translating);
                            p
                        }
                        Err(outcome) => return outcome,
                    },
                };
                let transport: Arc<dyn HttpTransport> = Arc::new(LocalHttp);
                let mut client = ChatClient::new(
                    transport,
                    &format!("http://127.0.0.1:{port}"),
                    plan.model.id(),
                );
                client.timeout = Duration::from_secs(180);
                client
            }
        };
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
                    if let Backend::Local { port, .. } = backend
                        && cfg.slot.exited()
                    {
                        *port = None;
                    }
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
            // A translation is in the target language by definition: settled from the start.
            cache.lock_language(&cfg.target);
            cache.set_model(catalog::TranslationModel::Light.id());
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
            send(
                cfg,
                TranslateEvent::Progress {
                    session: cfg.session,
                    percent,
                },
            );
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
mod tests;
