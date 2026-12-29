//! The loop of one "generate subtitles" run, the same in every app: open and claim the cache entry,
//! plan the next chunk around the playback position, extract and transcribe it, commit it to the
//! cache, report progress, and stop on cancellation. When the part ahead of the playback is done the
//! run waits, and lets the recognition server go after a minute without work.
//!
//! What surrounds the loop comes in through [`GenerationRuntime`] (see [`super::worker`]): starting
//! the recognition server (engine, graphics card, retry rules), killing it, running ffmpeg and
//! calling the server. The run reports through the `emit` closure.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use super::SpeechError;
use super::cache::{SubtitleCache, cache_key_for_file};
use super::catalog::WhisperModel;
use super::coord::{Claim, Feed};
use super::planner::{self, PlanRequest};
use super::process::{ExtractError, IDLE_STOP_SECS};
use super::request::{Completed, OnComplete, Phrases};
use super::source::spoken_tag;
use super::whisper::{self, Transcript};

/// How long a chunk of audio may take to extract.
pub const EXTRACT_TIMEOUT: Duration = Duration::from_secs(120);
/// How long the server may take to recognize one chunk.
pub const TRANSCRIBE_TIMEOUT: Duration = Duration::from_secs(300);
/// How long a started server may take to load its model.
pub const SERVER_READY_TIMEOUT: Duration = Duration::from_secs(180);
/// How long the run waits before it looks at the playback position again, when nothing is left ahead.
pub const WAIT_STEP: Duration = Duration::from_millis(250);

/// Chunks in a row whose audio cannot be extracted (each tried twice) that end the run.
const MAX_EXTRACT_FAILURES: u32 = 3;

/// What a run needs; every value is decided by the app before the run starts.
pub struct GenerationConfig<'a> {
    /// The folder of the subtitle cache.
    pub subtitles_dir: &'a Path,
    pub media: &'a Path,
    pub duration: f64,
    /// Index among the file's own audio streams.
    pub audio_index: u32,
    /// ISO 639-1 code the user fixed, or `None` to detect.
    pub language: Option<&'a str>,
    /// The longest line wanted, in characters; `None` leaves it to the recognizer.
    pub max_line: Option<u32>,
    /// Shapes the lines of a text read on its own; `None` keeps those of a subtitle.
    pub phrases: Option<Phrases>,
    /// See [`entry_tag`].
    pub variant: Option<&'a str>,
    pub model: WhisperModel,
    /// The playback position, as `f64` bits, kept up to date by the window.
    pub position: &'a AtomicU64,
    pub stop: &'a AtomicBool,
    /// Tells the translations that follow the text when it grows; `feed_run` is this run's number in it.
    pub feed: &'a Feed,
    pub feed_run: u64,
    /// Told when the run completes with lines.
    pub on_complete: Option<&'a OnComplete>,
}

/// The two phases the loop itself reports (the app reports the ones before it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenerationPhase {
    Generating,
    /// The part ahead of the playback is done; the run waits for the position to move.
    Waiting,
}

/// What the run tells the app.
#[derive(Debug, Clone, PartialEq)]
pub enum GenerationEvent {
    Phase(GenerationPhase),
    Progress(u8),
    /// The SRT has (new) lines: add it as a track, or replace it.
    Track {
        srt: std::path::PathBuf,
        language: Option<String>,
    },
    /// Speed of the turbo model on this computer, in times real time.
    Measured(f64),
}

/// Why a run failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenerationFailure {
    /// The server did not start or kept failing.
    Engine,
    /// The subtitles cannot be written.
    Disk,
    Unknown,
}

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenerationOutcome {
    /// The whole file is covered.
    Complete,
    /// Stopped by the user, or the file changed.
    Cancelled,
    Failed(GenerationFailure),
}

/// Why the server could not be started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartFailure {
    Cancelled,
    Failed,
}

/// What the loop needs from the run around it.
pub trait GenerationRuntime {
    /// Starts the recognition server (and waits until its model is loaded) and returns its port. The
    /// app decides engine, placement and retries; the process stays in the app's slot.
    fn start_server(&mut self) -> Result<u16, StartFailure>;

    /// Kills the running server, if there is one.
    fn stop_server(&mut self);

    /// Called when the first recognition request failed and the server is about to be started again:
    /// the app must start every later server of this run on the processor (a graphics card that loads the
    /// model but dies on the first request will do it again). The default does nothing.
    fn fallback_to_cpu(&mut self) {}

    /// Extracts `length` seconds of audio from `start` as a WAV; ffmpeg must end as soon as `stop` is set.
    fn extract(
        &mut self,
        start: f64,
        length: f64,
        timeout: Duration,
    ) -> Result<Vec<u8>, ExtractError>;

    /// Asks the server on `port` to recognize `wav`.
    fn transcribe(
        &mut self,
        port: u16,
        wav: &[u8],
        language: Option<&str>,
        max_line: Option<u32>,
        phrases: Option<(Phrases, f64)>,
        timeout: Duration,
    ) -> Result<Transcript, SpeechError> {
        whisper::transcribe(port, wav, language, max_line, phrases, timeout)
    }

    /// The clock the loop measures idle time and recognition speed with.
    fn now(&mut self) -> Instant {
        Instant::now()
    }

    /// Sleeps `total`, waking early when `stop` is set.
    fn nap(&mut self, stop: &AtomicBool, total: Duration) {
        nap(stop, total);
    }
}

/// Sleeps `total`, waking early when `stop` is set.
pub fn nap(stop: &AtomicBool, total: Duration) {
    let until = Instant::now() + total;
    while Instant::now() < until && !stop.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Waits until a server that was just started answers on `port`. `probe` asks it once (waiting at
/// most half a second); `exited` tells whether the process is gone. The error `Failed(exited)` says
/// whether the program quit before it was ready, which may be answered with another start.
pub fn await_ready(
    server: &str,
    stop: &AtomicBool,
    timeout: Duration,
    mut probe: impl FnMut() -> bool,
    mut exited: impl FnMut() -> bool,
) -> Result<(), (StartFailure, bool)> {
    let deadline = Instant::now() + timeout;
    loop {
        if stop.load(Ordering::SeqCst) {
            return Err((StartFailure::Cancelled, false));
        }
        if probe() {
            return Ok(());
        }
        let quit = exited();
        if quit || Instant::now() >= deadline {
            log::warn!("speech: {server} did not become ready");
            return Err(if stop.load(Ordering::SeqCst) {
                (StartFailure::Cancelled, false)
            } else {
                (StartFailure::Failed, quit)
            });
        }
    }
}

/// The tag that tells apart the cache entries of one audio stream: the spoken language, and the
/// `variant` when the lines have another shape. Without one it is [`spoken_tag`].
pub fn entry_tag(language: Option<&str>, variant: Option<&str>) -> String {
    let spoken = spoken_tag(language);
    match variant {
        Some(variant) => format!("{spoken}+{variant}"),
        None => spoken,
    }
}

/// Runs the loop on the calling thread until the file is covered, the run is stopped or it fails.
pub fn run_generation(
    config: &GenerationConfig,
    runtime: &mut impl GenerationRuntime,
    mut emit: impl FnMut(GenerationEvent),
) -> GenerationOutcome {
    let stopped = || config.stop.load(Ordering::SeqCst);
    let tag = entry_tag(config.language, config.variant);
    let key = match cache_key_for_file(config.media, i64::from(config.audio_index), &tag) {
        Ok(key) => key,
        Err(e) => {
            log::warn!("speech: no cache key for {}: {e}", config.media.display());
            return GenerationOutcome::Failed(GenerationFailure::Unknown);
        }
    };
    if let Err(e) = std::fs::create_dir_all(config.subtitles_dir) {
        log::warn!(
            "speech: cannot create {}: {e}",
            config.subtitles_dir.display()
        );
        return GenerationOutcome::Failed(GenerationFailure::Disk);
    }
    // From here on this run is the only writer of the entry (a run that was stopped can no longer write).
    let claim = Claim::new(&key);
    config.feed.entry(config.feed_run, &key);
    let mut cache = SubtitleCache::open(config.subtitles_dir, &key, config.media);
    let duration = config.duration;
    emit(GenerationEvent::Phase(GenerationPhase::Generating));
    emit(GenerationEvent::Progress(planner::coverage_percent(
        cache.covered(),
        duration,
    )));
    if !cache.cues().is_empty() {
        emit(GenerationEvent::Track {
            srt: cache.srt_path().to_path_buf(),
            language: cache.language().map(str::to_string),
        });
    }
    let model_name = config.model.component().id;
    let mut port: Option<u16> = None;
    let mut idle_since: Option<Instant> = None;
    let mut failures = 0u32;
    let mut chunks = 0u32;
    // Chunks whose audio could not be extracted even after a retry: planned around, and written as done
    // only once a later chunk succeeded, so that a run that ends because ffmpeg is broken leaves them open.
    let mut skipped: Vec<(f64, f64)> = Vec::new();
    let mut extract_failures = 0u32;
    let mut last_percent = planner::coverage_percent(cache.covered(), duration);
    loop {
        if stopped() {
            return GenerationOutcome::Cancelled;
        }
        let position = f64::from_bits(config.position.load(Ordering::SeqCst));
        // Ahead of the playback first; once that is covered, the rest of the file, so the cache ends complete.
        let blocked = if skipped.is_empty() {
            cache.covered().to_vec()
        } else {
            let mut all = cache.covered().to_vec();
            all.extend(skipped.iter().copied());
            planner::merge_ranges(all, planner::GAP_EPS)
        };
        let request = PlanRequest::new(position, duration, &blocked);
        let Some((start, end)) = planner::next_chunk(&request) else {
            if !skipped.is_empty() {
                // Nothing is left but the chunks that failed: they count as done (without lines).
                match claim.write(config.stop, || cache.add_chunk_ranges(&skipped, Vec::new())) {
                    None => return GenerationOutcome::Cancelled,
                    Some(Err(e)) => {
                        log::warn!("speech: cannot save the subtitles: {e}");
                        return GenerationOutcome::Failed(GenerationFailure::Disk);
                    }
                    Some(Ok(())) => config.feed.grew(),
                }
                skipped.clear();
                continue;
            }
            if cache.is_complete(duration) {
                match claim.write(config.stop, || cache.mark_complete()) {
                    None => return GenerationOutcome::Cancelled,
                    Some(Err(e)) => log::warn!("speech: cannot mark the subtitles complete: {e}"),
                    Some(Ok(())) => config.feed.grew(),
                }
                emit(GenerationEvent::Progress(100));
                if !cache.cues().is_empty()
                    && let Some(told) = config.on_complete
                {
                    told(Completed {
                        srt: cache.srt_path(),
                        media: config.media,
                        language: cache.language().or(config.language),
                    });
                }
                return GenerationOutcome::Complete;
            }
            // The window ahead is done: wait for the position to move, and let the server go after a minute.
            if idle_since.is_none() {
                emit(GenerationEvent::Phase(GenerationPhase::Waiting));
            }
            let now = runtime.now();
            let since = *idle_since.get_or_insert(now);
            if port.is_some()
                && now.saturating_duration_since(since) >= Duration::from_secs(IDLE_STOP_SECS)
            {
                log::info!("speech: idle, stopping whisper-server");
                runtime.stop_server();
                port = None;
            }
            runtime.nap(config.stop, WAIT_STEP);
            continue;
        };
        if idle_since.take().is_some() {
            emit(GenerationEvent::Phase(GenerationPhase::Generating));
        }
        let server_port = match port {
            Some(p) => p,
            None => match runtime.start_server() {
                Ok(p) => *port.insert(p),
                Err(StartFailure::Cancelled) => return GenerationOutcome::Cancelled,
                Err(StartFailure::Failed) => {
                    return GenerationOutcome::Failed(GenerationFailure::Engine);
                }
            },
        };
        let mut extracted = runtime.extract(start, end - start, EXTRACT_TIMEOUT);
        if let Err(ExtractError::Failed(why)) = &extracted {
            // A damaged stretch or a slow disk: once more before giving up on this chunk.
            log::warn!("speech: {start:.0}-{end:.0} s: {why}; trying once more");
            extracted = runtime.extract(start, end - start, EXTRACT_TIMEOUT);
        }
        let wav = match extracted {
            Ok(wav) => {
                extract_failures = 0;
                wav
            }
            Err(ExtractError::Stopped) => return GenerationOutcome::Cancelled,
            Err(ExtractError::Failed(why)) => {
                log::warn!("speech: {start:.0}-{end:.0} s cannot be read: {why}");
                extract_failures += 1;
                // Several in a row: the audio or ffmpeg is broken, not one spot.
                if extract_failures >= MAX_EXTRACT_FAILURES {
                    return GenerationOutcome::Failed(GenerationFailure::Unknown);
                }
                skipped.push((start, end));
                continue;
            }
            // Nothing to hear here: it counts as done, so that the planner moves on.
            Err(ExtractError::Empty) => {
                extract_failures = 0;
                let done: Vec<(f64, f64)> = std::iter::once((start, end))
                    .chain(skipped.iter().copied())
                    .collect();
                match claim.write(config.stop, || cache.add_chunk_ranges(&done, Vec::new())) {
                    None => return GenerationOutcome::Cancelled,
                    Some(Err(e)) => {
                        log::warn!("speech: cannot save the subtitles: {e}");
                        return GenerationOutcome::Failed(GenerationFailure::Disk);
                    }
                    Some(Ok(())) => config.feed.grew(),
                }
                skipped.clear();
                continue;
            }
        };
        // Whisper detects the language until the user chose one or enough chunks agreed on it.
        let language = config
            .language
            .or(cache.locked_language())
            .map(str::to_string);
        let began = runtime.now();
        let transcript = match runtime.transcribe(
            server_port,
            &wav,
            language.as_deref(),
            config.max_line,
            config.phrases.map(|limits| (limits, end - start)),
            TRANSCRIBE_TIMEOUT,
        ) {
            Ok(t) => t,
            Err(_) if stopped() => return GenerationOutcome::Cancelled,
            Err(e) => {
                failures += 1;
                log::warn!("speech: recognition failed ({failures}): {e}");
                if failures >= 2 {
                    return GenerationOutcome::Failed(GenerationFailure::Engine);
                }
                // Start the server again for the second try, on the processor.
                runtime.stop_server();
                runtime.fallback_to_cpu();
                port = None;
                continue;
            }
        };
        failures = 0;
        chunks += 1;
        let took = runtime.now().saturating_duration_since(began).as_secs_f64();
        if chunks == 2
            && config.model == WhisperModel::Turbo
            && let Some(rtf) = planner::realtime_factor(end - start, took)
        {
            emit(GenerationEvent::Measured(rtf));
        }
        log::debug!(
            "speech: {start:.1}-{end:.1} s in {took:.2} s, {} lines, language {} (p {})",
            transcript.segments.len(),
            transcript.language.as_deref().unwrap_or("-"),
            transcript
                .language_probability
                .map_or_else(|| "-".to_string(), |p| format!("{p:.2}")),
        );
        // A language counts only when whisper was sure and there was speech to judge it by, and it is fixed
        // only when several chunks agree: one chunk of a name and noise must not decide the whole film.
        let detected = transcript.confident_language().map(str::to_string);
        let cues = planner::clip_to_chunk(transcript.segments, start, end);
        let had_lines = !cues.is_empty();
        let mut redone: Vec<(f64, f64)> = Vec::new();
        cache.set_model(model_name);
        match (config.language, language) {
            (Some(chosen), _) => cache.lock_language(chosen),
            (None, None) => {
                let redo = cache.note_heard((start, end), detected.as_deref(), had_lines);
                if let Some(settled) = cache.locked_language() {
                    log::info!(
                        "speech: language settled as {settled}; {} chunk(s) heard otherwise are done again",
                        redo.len()
                    );
                }
                redone = redo;
            }
            (None, Some(_)) => {}
        }
        let done: Vec<(f64, f64)> = std::iter::once((start, end))
            .chain(skipped.iter().copied())
            .collect();
        match claim.write(config.stop, || cache.add_chunk_ranges(&done, cues)) {
            None => return GenerationOutcome::Cancelled,
            Some(Err(e)) => {
                log::warn!("speech: cannot save the subtitles: {e}");
                return GenerationOutcome::Failed(GenerationFailure::Disk);
            }
            Some(Ok(())) => {
                // After the write: a translation that read the old text must drop its lines for these
                // stretches and translate the corrected ones.
                config.feed.redone(&key, &redone);
                config.feed.grew();
                skipped.clear();
            }
        }
        let percent = planner::coverage_percent(cache.covered(), duration);
        if percent != last_percent {
            last_percent = percent;
            emit(GenerationEvent::Progress(percent));
        }
        if had_lines {
            emit(GenerationEvent::Track {
                srt: cache.srt_path().to_path_buf(),
                language: cache.language().map(str::to_string),
            });
        }
    }
}

/// A generated subtitle of a file, found in the cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedGeneration {
    /// `None` when the entry has no lines: nothing was said in what it covers.
    pub srt: Option<std::path::PathBuf>,
    pub language: Option<String>,
    /// See [`SubtitleCache::percent`] and [`SubtitleCache::is_complete`].
    pub percent: u8,
    pub complete: bool,
}

/// Looks in the cache for the subtitles generated before for the audio stream `audio_index` of `media`
/// in the spoken `language` (`None` is detection), of the given `variant` (see [`entry_tag`]). `None` when the folder does not exist yet (the
/// feature was never used), when the file has no cache key, or when the entry covers nothing. An
/// entry without lines has no SRT and, until it is complete, no language.
pub fn lookup_generation_cache(
    subtitles_dir: &Path,
    media: &Path,
    audio_index: u32,
    language: Option<&str>,
    variant: Option<&str>,
    duration: f64,
) -> Option<CachedGeneration> {
    subtitles_dir
        .is_dir()
        .then(|| {
            let tag = entry_tag(language, variant);
            cache_key_for_file(media, i64::from(audio_index), &tag)
        })
        .and_then(Result::ok)
        .map(|key| SubtitleCache::open(subtitles_dir, &key, media))
        .and_then(|cache| {
            let complete = cache.is_complete(duration);
            let percent = cache.percent(duration);
            let lines = !cache.cues().is_empty();
            (lines || complete || percent > 0).then(|| CachedGeneration {
                srt: lines.then(|| cache.srt_path().to_path_buf()),
                language: cache
                    .language()
                    .filter(|_| lines || complete)
                    .map(str::to_string),
                percent,
                complete,
            })
        })
}

#[cfg(test)]
mod tests;
