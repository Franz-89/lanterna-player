//! The loop of one subtitle translation, the same in every app: read the text to translate (a track
//! once, or the generated text as it grows), plan the next stretch around the playback position,
//! translate it, retry the lines the model could not give back, commit to the cache, report progress,
//! and wait for more text or let the server go when idle.
//!
//! How the local server is started and found again (engine, placement, ports) comes in through
//! [`TranslationRuntime`] (see [`super::translate_worker`]). The loop reports through the `emit`
//! closure.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use super::SpeechError;
use super::cache::{SubtitleCache, cache_key_for_file, starts_in, subtract, translation_cache_tag};
use super::coord::{Claim, Feed};
use super::generation::StartFailure;
use super::model_policy::{CALIBRATION_LINES, CalibrationOutcome, classify};
use super::planner::{self, PlanRequest, done_ranges, gaps, merge_ranges};
use super::process::IDLE_STOP_SECS;
use super::request::{Completed, OnComplete};
use super::sentences::{MAX_LINES, Sentences};
use super::source::{CANCELLED, TrackSource, load_cues_cancellable};
use super::srt::Cue;
use super::translate::{
    CONTEXT_LINES, ChatClient, TranslateFail, describe_failure, is_final, translate_failure,
};

/// A line that could not be translated is tried this many times in one run, then left for a later one.
pub const MAX_LINE_TRIES: u32 = 2;
/// How long ffmpeg may take to read a subtitle track.
pub const SOURCE_TIMEOUT: Duration = Duration::from_secs(120);
/// How long the loop waits for the generated text to grow before it looks again.
pub const FEED_WAIT: Duration = Duration::from_millis(250);
/// How long the loop waits after a failed request before it asks again.
pub const RETRY_PAUSE: Duration = Duration::from_secs(2);
/// Failed requests in a row that end the run.
pub const MAX_FAILURES: u32 = 3;

/// Where the lines to translate come from.
#[derive(Debug, Clone, Copy)]
pub enum TranslationSource<'a> {
    /// The generated subtitles of this cache entry: they grow while the translation follows them.
    Generated { key: &'a str },
    /// A subtitle track, read once.
    Track(&'a TrackSource),
}

/// What a run needs; every value is decided by the app before the run starts.
pub struct TranslationConfig<'a> {
    pub subtitles_dir: &'a Path,
    pub media: &'a Path,
    pub duration: f64,
    /// For tracks inside the video.
    pub ffmpeg: &'a Path,
    pub source: TranslationSource<'a>,
    /// Tells translations of different subtitle tracks of one file apart.
    pub source_tag: &'a str,
    /// Target language code and its English name for the prompt.
    pub target: &'a str,
    pub target_name: &'a str,
    /// The playback position, as `f64` bits, kept up to date by the window.
    pub position: &'a AtomicU64,
    pub stop: &'a AtomicBool,
    /// Says when the generated text grows and whether it still can.
    pub feed: &'a Feed,
    /// The id of the model to write into the entry together with the target language (a translation is in
    /// its target language by definition); `None` leaves both unwritten.
    pub stamp_model: Option<&'a str>,
    /// Whether the covered ranges are sent after every progress report, even when the entry has no
    /// lines yet, instead of only together with a track.
    pub covered_after_progress: bool,
    /// Told when the run completes with lines.
    pub on_complete: Option<&'a OnComplete>,
}

/// The phases the loop itself reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranslationPhase {
    Translating,
    /// Everything available is translated; the run waits for the generated text to grow.
    Waiting,
}

/// What the run tells the app.
#[derive(Debug, Clone, PartialEq)]
pub enum TranslationEvent {
    Phase(TranslationPhase),
    Progress(u8),
    /// The stretches of the file the translation covers.
    Covered(Vec<(f64, f64)>),
    /// The SRT has (new) lines: add it as a track, or replace it.
    Track(PathBuf),
}

/// Why a run failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranslationFailure {
    /// `ffmpeg` is missing: a track inside the video cannot be read.
    MissingFfmpeg,
    /// The source subtitles cannot be read.
    Source,
    Unknown,
    /// The server did not start.
    Engine,
    /// The service refused or kept failing.
    Service(TranslateFail),
}

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranslationOutcome {
    /// The whole file is translated.
    Complete,
    /// Everything that could be translated is; the rest is for a later run.
    UpTo,
    Cancelled,
    Failed(TranslationFailure),
}

/// What the loop needs from the run around it.
pub trait TranslationRuntime {
    /// A client for the running server, starting the server first when there is none (or it died). The
    /// flag says that a server was started now.
    fn client(&mut self) -> Result<(ChatClient, bool), StartFailure>;

    /// A server is running.
    fn server_running(&self) -> bool;

    /// Kills the running server and forgets it.
    fn stop_server(&mut self);

    /// A request failed: forget the server when its process is gone, so that the next request starts it.
    fn request_failed(&mut self);

    /// The clock the loop measures idle time and speed with.
    fn now(&mut self) -> Instant {
        Instant::now()
    }

    /// Sleeps `total`, waking early when `stop` is set.
    fn nap(&mut self, stop: &AtomicBool, total: Duration) {
        super::generation::nap(stop, total);
    }
}

/// The lines to translate and the stretches of time they cover.
struct Text {
    cues: Vec<Cue>,
    covered: Vec<(f64, f64)>,
    /// No more lines will come.
    finished: bool,
}

impl Text {
    /// The sentences cut off where the text ends for now: their rest is still being generated.
    fn unfinished(&self, sentences: &Sentences, duration: f64) -> Vec<(f64, f64)> {
        let covered = merge_ranges(self.covered.clone(), planner::GAP_EPS);
        sentences.unfinished(&self.cues, &covered, duration)
    }
}

fn read_source(config: &TranslationConfig, fixed: Option<&Vec<Cue>>) -> Text {
    match (config.source, fixed) {
        (TranslationSource::Generated { key }, _) => {
            let cache = SubtitleCache::open(config.subtitles_dir, key, config.media);
            Text {
                cues: cache.cues().to_vec(),
                covered: cache.covered().to_vec(),
                finished: cache.is_complete(config.duration),
            }
        }
        (TranslationSource::Track(_), Some(cues)) => Text {
            cues: cues.clone(),
            covered: vec![(0.0, config.duration)],
            finished: true,
        },
        (TranslationSource::Track(_), None) => Text {
            cues: Vec::new(),
            covered: vec![(0.0, config.duration)],
            finished: true,
        },
    }
}

/// Runs the loop on the calling thread until the text is translated, the run is stopped or it fails.
pub fn run_translation(
    config: &TranslationConfig,
    runtime: &mut impl TranslationRuntime,
    mut emit: impl FnMut(TranslationEvent),
) -> TranslationOutcome {
    let stopped = || config.stop.load(Ordering::SeqCst);
    // The lines of a subtitle track are read once; ffmpeg is needed for tracks inside the video.
    let fixed = match config.source {
        TranslationSource::Track(track) => {
            if !matches!(track, TrackSource::Srt(_)) && !config.ffmpeg.is_file() {
                return TranslationOutcome::Failed(TranslationFailure::MissingFfmpeg);
            }
            match load_cues_cancellable(
                config.ffmpeg,
                config.media,
                track,
                SOURCE_TIMEOUT,
                config.stop,
            ) {
                Ok(cues) => Some(cues),
                Err(why) if why == CANCELLED || stopped() => return TranslationOutcome::Cancelled,
                Err(why) => {
                    log::warn!("translate: cannot read the subtitles: {why}");
                    return TranslationOutcome::Failed(TranslationFailure::Source);
                }
            }
        }
        TranslationSource::Generated { .. } => None,
    };
    // The translation does not depend on the audio track: the generated source carries its own in its key.
    let key = match cache_key_for_file(
        config.media,
        0,
        &translation_cache_tag(config.target, config.source_tag),
    ) {
        Ok(key) => key,
        Err(e) => {
            log::warn!(
                "translate: no cache key for {}: {e}",
                config.media.display()
            );
            return TranslationOutcome::Failed(TranslationFailure::Unknown);
        }
    };
    if let Err(e) = std::fs::create_dir_all(config.subtitles_dir) {
        log::warn!(
            "translate: cannot create {}: {e}",
            config.subtitles_dir.display()
        );
        return TranslationOutcome::Failed(TranslationFailure::Unknown);
    }
    // From here on this run is the only writer of the entry (a run that was stopped can no longer write).
    let claim = Claim::new(&key);
    let mut cache = SubtitleCache::open(config.subtitles_dir, &key, config.media);
    let duration = config.duration;
    let covered_event = |cache: &SubtitleCache| TranslationEvent::Covered(cache.covered().to_vec());
    let track_event =
        |cache: &SubtitleCache| TranslationEvent::Track(cache.srt_path().to_path_buf());
    // A progress report that an app wants followed by the covered ranges.
    let report = |emit: &mut dyn FnMut(TranslationEvent), cache: &SubtitleCache, percent: u8| {
        emit(TranslationEvent::Progress(percent));
        if config.covered_after_progress {
            emit(covered_event(cache));
        }
    };
    let mut last_percent = planner::coverage_percent(cache.covered(), duration);
    report(&mut emit, &cache, last_percent);
    if !cache.cues().is_empty() {
        if !config.covered_after_progress {
            emit(covered_event(&cache));
        }
        emit(track_event(&cache));
    }
    let mut idle_since: Option<Instant> = None;
    let mut failures = 0u32;
    let mut lines = 0usize;
    let mut began_translating: Option<Instant> = None;
    // Lines the model could not give back: how often each was tried, and what this run has given up on.
    let mut tries: HashMap<i64, u32> = HashMap::new();
    let mut given_up: Vec<(f64, f64)> = Vec::new();
    let generated_key = match config.source {
        TranslationSource::Generated { key } => Some(key),
        TranslationSource::Track(_) => None,
    };
    // The generated text is read again only when the generation says it grew.
    let mut text_version = u64::MAX;
    let mut text = Text {
        cues: Vec::new(),
        covered: Vec::new(),
        finished: false,
    };
    let mut sentences = Sentences::read(&text.cues);
    // How many redone stretches of the generated text this run has already dealt with.
    let mut redone_seen = config.feed.redone_len();
    emit(TranslationEvent::Phase(TranslationPhase::Translating));
    loop {
        if stopped() {
            return TranslationOutcome::Cancelled;
        }
        // The generation threw some text away to transcribe it again: what was translated of it is stale.
        if let Some(key) = generated_key {
            let (redone, seen) = config.feed.redone_since(redone_seen, key);
            redone_seen = seen;
            if !redone.is_empty() {
                match claim.write(config.stop, || cache.forget_ranges(&redone)) {
                    None => return TranslationOutcome::Cancelled,
                    Some(Err(e)) => {
                        log::warn!("translate: cannot save the translation: {e}");
                        return TranslationOutcome::Failed(TranslationFailure::Unknown);
                    }
                    Some(Ok(())) => {}
                }
                for &r in &redone {
                    given_up = subtract(&given_up, r);
                }
                // The track and the done ranges the app shows have changed.
                emit(covered_event(&cache));
                emit(track_event(&cache));
            }
        }
        let version = config.feed.version();
        if version != text_version {
            text_version = version;
            text = read_source(config, fixed.as_ref());
            sentences = Sentences::read(&text.cues);
        }
        // Asked before the text is looked at: a generation that ends in between leaves the loop one more
        // round, with nothing held back.
        let growing = generated_key.is_some_and(|key| config.feed.active_for(key));
        let mut blocked = cache.covered().to_vec();
        blocked.extend(gaps(
            &merge_ranges(text.covered.clone(), planner::GAP_EPS),
            duration,
        ));
        blocked.extend(given_up.iter().copied());
        if growing && !text.finished {
            blocked.extend(text.unfinished(&sentences, duration));
        }
        let blocked = merge_ranges(blocked, planner::GAP_EPS);
        let position = f64::from_bits(config.position.load(Ordering::SeqCst));
        let request = PlanRequest::new(position, duration, &blocked);
        let Some((start, end)) = planner::next_chunk(&request) else {
            // Finished text that was translated in full. A line given up on keeps the entry open, so that a
            // later run tries it again.
            if cache.is_complete(duration) || (text.finished && given_up.is_empty()) {
                return match claim.write(config.stop, || cache.mark_complete()) {
                    None => TranslationOutcome::Cancelled,
                    Some(result) => {
                        match result {
                            Err(e) => {
                                log::warn!("translate: cannot mark the translation complete: {e}");
                            }
                            Ok(()) if !cache.cues().is_empty() => {
                                if let Some(told) = config.on_complete {
                                    told(Completed {
                                        srt: cache.srt_path(),
                                        media: config.media,
                                        language: Some(config.target),
                                    });
                                }
                            }
                            Ok(()) => {}
                        }
                        report(&mut emit, &cache, 100);
                        TranslationOutcome::Complete
                    }
                };
            }
            // Something is left that the model could not do: this run is done with it.
            if text.finished || generated_key.is_none() {
                report(&mut emit, &cache, last_percent);
                return TranslationOutcome::UpTo;
            }
            // The generated text is ahead of the translation. While the generation goes on, wait for
            // more (the feed wakes this up when a chunk is added); when it has stopped and nothing new
            // came, everything there is has been translated.
            if !growing && config.feed.version() == text_version {
                log::info!(
                    "translate: caught up with the generated subtitles, which are not being generated now"
                );
                return TranslationOutcome::UpTo;
            }
            if idle_since.is_none() {
                emit(TranslationEvent::Phase(TranslationPhase::Waiting));
            }
            let now = runtime.now();
            let since = *idle_since.get_or_insert(now);
            let idle = now.saturating_duration_since(since);
            if runtime.server_running() && idle >= Duration::from_secs(IDLE_STOP_SECS) {
                log::info!(
                    "translate: idle for {} s, stopping llama-server",
                    idle.as_secs()
                );
                runtime.stop_server();
            }
            config.feed.wait_change(text_version, FEED_WAIT);
            continue;
        };
        if idle_since.take().is_some() {
            emit(TranslationEvent::Phase(TranslationPhase::Translating));
        }
        let inside: Vec<Cue> = text
            .cues
            .iter()
            .filter(|c| starts_in(c.start, (start, end)))
            .cloned()
            .collect();
        if inside.is_empty() {
            match claim.write(config.stop, || cache.add_chunk((start, end), Vec::new())) {
                None => return TranslationOutcome::Cancelled,
                Some(Err(e)) => {
                    log::warn!("translate: cannot save the translation: {e}");
                    return TranslationOutcome::Failed(TranslationFailure::Unknown);
                }
                Some(Ok(())) => {}
            }
            continue;
        }
        // The context, and the rest of a sentence that crosses a border of the stretch.
        let (before, after) = {
            let (first, last) = (inside[0].start, inside[inside.len() - 1].start);
            let from = text.cues.iter().position(|c| c.start == first).unwrap_or(0);
            let last = text.cues.iter().rposition(|c| c.start == last);
            let to = last.map_or(text.cues.len(), |at| at + 1);
            (
                &text.cues[from.saturating_sub(MAX_LINES + CONTEXT_LINES)..from],
                &text.cues[to..(to + MAX_LINES).min(text.cues.len())],
            )
        };
        let client = match runtime.client() {
            Ok((client, started_new)) => {
                if started_new {
                    emit(TranslationEvent::Phase(TranslationPhase::Translating));
                }
                client
            }
            Err(StartFailure::Cancelled) => return TranslationOutcome::Cancelled,
            Err(StartFailure::Failed) => {
                return TranslationOutcome::Failed(TranslationFailure::Engine);
            }
        };
        began_translating.get_or_insert_with(|| runtime.now());
        let took = runtime.now();
        let translated = match client.translate_cues_detailed(
            &sentences,
            before,
            &inside,
            after,
            config.target_name,
            |_| {},
        ) {
            Ok(cues) => cues,
            Err(_) if stopped() => return TranslationOutcome::Cancelled,
            Err(e) => {
                let fail = translate_failure(&e);
                failures += 1;
                // The text of the error, never the answer of the service: it may repeat what was sent.
                log::warn!(
                    "translate: request failed ({failures}): {}",
                    describe_failure(&e)
                );
                if is_final(fail) || failures >= MAX_FAILURES {
                    return TranslationOutcome::Failed(TranslationFailure::Service(fail));
                }
                runtime.request_failed();
                runtime.nap(config.stop, RETRY_PAUSE);
                continue;
            }
        };
        failures = 0;
        lines += translated.len();
        log::debug!(
            "translate: {start:.1}-{end:.1} s, {} lines in {:.2} s",
            translated.len(),
            runtime.now().saturating_duration_since(took).as_secs_f64()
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
        let done = done_ranges((start, end), &failed);
        let cues: Vec<Cue> = translated.into_iter().map(|t| t.cue).collect();
        let saved = claim.write(config.stop, || {
            if let Some(model) = config.stamp_model {
                // A translation is in the target language by definition: settled from the start.
                cache.lock_language(config.target);
                cache.set_model(model);
            }
            cache.remove_cues_in((start, end));
            cache.add_chunk_ranges(&done, cues)
        });
        match saved {
            None => return TranslationOutcome::Cancelled,
            Some(Err(e)) => {
                log::warn!("translate: cannot save the translation: {e}");
                return TranslationOutcome::Failed(TranslationFailure::Unknown);
            }
            Some(Ok(())) => {}
        }
        let percent = planner::coverage_percent(cache.covered(), duration);
        if percent != last_percent {
            last_percent = percent;
            emit(TranslationEvent::Progress(percent));
        }
        // A small range can change coverage without changing the rounded percentage.
        emit(covered_event(&cache));
        emit(track_event(&cache));
        if let Some(t) = began_translating {
            let secs = runtime.now().saturating_duration_since(t).as_secs_f64();
            if secs > 0.0 {
                log::debug!(
                    "translate: {lines} lines so far, {:.2} lines/s",
                    lines as f64 / secs
                );
            }
        }
    }
}

/// How the processor check of the translation model went.
#[derive(Debug, Clone, PartialEq)]
pub enum CalibrationRun {
    /// The run was stopped meanwhile.
    Cancelled,
    /// The request failed.
    Failed(SpeechError),
    Measured(CalibrationOutcome),
}

/// Translates the ten fixed lines of the processor check with `client` and times it against `limit`
/// seconds.
pub fn run_cpu_calibration(
    client: &ChatClient,
    target_name: &str,
    limit: f64,
    stop: &AtomicBool,
) -> CalibrationRun {
    let lines: Vec<String> = CALIBRATION_LINES.iter().map(|s| (*s).to_string()).collect();
    let began = Instant::now();
    let result = client.translate_batch(&[], &lines, target_name);
    let elapsed = began.elapsed();
    if stop.load(Ordering::SeqCst) {
        return CalibrationRun::Cancelled;
    }
    match result {
        Err(e) => CalibrationRun::Failed(e),
        Ok(_) => CalibrationRun::Measured(classify(elapsed, limit)),
    }
}

#[cfg(test)]
mod tests;
