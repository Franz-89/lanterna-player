//! The loop is run against a fake runtime that records what it was asked and answers from a script,
//! with a clock that only moves when the loop sleeps or "recognizes". The cache is a real one in a
//! temporary folder.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::*;
use crate::speech::request::{OnComplete, Phrases};
use crate::speech::srt::Cue;
use crate::subtitles::caller;

type ExtractScript<'a> = Box<dyn FnMut(f64, f64) -> Result<Vec<u8>, ExtractError> + 'a>;
type TranscribeScript<'a> =
    Box<dyn FnMut(usize, Option<&str>) -> Result<Transcript, SpeechError> + 'a>;

struct Fake<'a> {
    stop: &'a AtomicBool,
    base: Instant,
    elapsed: Duration,
    /// What each recognition "takes" on the clock.
    recognition: Duration,
    starts: VecDeque<Result<u16, StartFailure>>,
    started: usize,
    killed: usize,
    naps: usize,
    /// The run is stopped by the nth nap (counting from 1).
    stop_at_nap: Option<usize>,
    extracted: Vec<(f64, f64)>,
    languages: Vec<Option<String>>,
    extract: ExtractScript<'a>,
    transcribe: TranscribeScript<'a>,
    calls: usize,
    /// How many times the run asked to go on the processor, and for each start whether it had.
    cpu_requests: usize,
    start_on_cpu: Vec<bool>,
}

fn speech(text: &str) -> Transcript {
    Transcript {
        language: None,
        language_probability: None,
        segments: vec![Cue::new(1.0, 2.0, text)],
    }
}

impl<'a> Fake<'a> {
    fn new(stop: &'a AtomicBool) -> Fake<'a> {
        Fake {
            stop,
            base: Instant::now(),
            elapsed: Duration::ZERO,
            recognition: Duration::from_secs(5),
            starts: VecDeque::new(),
            started: 0,
            killed: 0,
            naps: 0,
            stop_at_nap: None,
            extracted: Vec::new(),
            languages: Vec::new(),
            extract: Box::new(|_, _| Ok(b"wav".to_vec())),
            transcribe: Box::new(|_, _| Ok(speech("hello"))),
            calls: 0,
            cpu_requests: 0,
            start_on_cpu: Vec::new(),
        }
    }
}

impl GenerationRuntime for Fake<'_> {
    fn start_server(&mut self) -> Result<u16, StartFailure> {
        self.started += 1;
        self.start_on_cpu.push(self.cpu_requests > 0);
        self.starts.pop_front().unwrap_or(Ok(4000))
    }

    fn stop_server(&mut self) {
        self.killed += 1;
    }

    fn fallback_to_cpu(&mut self) {
        self.cpu_requests += 1;
    }

    fn extract(
        &mut self,
        start: f64,
        length: f64,
        timeout: Duration,
    ) -> Result<Vec<u8>, ExtractError> {
        assert_eq!(timeout, EXTRACT_TIMEOUT);
        self.extracted.push((start, start + length));
        (self.extract)(start, length)
    }

    fn transcribe(
        &mut self,
        port: u16,
        wav: &[u8],
        language: Option<&str>,
        max_line: Option<u32>,
        phrases: Option<(Phrases, f64)>,
        timeout: Duration,
    ) -> Result<Transcript, SpeechError> {
        assert_eq!(
            (port, wav, timeout),
            (4000, &b"wav"[..], TRANSCRIBE_TIMEOUT)
        );
        assert_eq!(max_line, None);
        assert_eq!(phrases, None);
        self.languages.push(language.map(str::to_string));
        self.elapsed += self.recognition;
        let index = self.calls;
        self.calls += 1;
        (self.transcribe)(index, language)
    }

    fn now(&mut self) -> Instant {
        self.base + self.elapsed
    }

    fn nap(&mut self, stop: &AtomicBool, total: Duration) {
        assert!(std::ptr::eq(stop, self.stop));
        assert_eq!(total, WAIT_STEP);
        self.naps += 1;
        self.elapsed += total;
        if self.stop_at_nap == Some(self.naps) {
            stop.store(true, Ordering::SeqCst);
        }
    }
}

struct Setup {
    dir: tempfile::TempDir,
    media: PathBuf,
    subtitles: PathBuf,
    position: AtomicU64,
    stop: AtomicBool,
    feed: Feed,
    /// Saves the finished text next to the video, as the film subtitles do.
    save: OnComplete,
}

impl Setup {
    fn new() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("film.mkv");
        std::fs::write(&media, b"x").unwrap();
        let subtitles = dir.path().join("subtitles");
        Setup {
            dir,
            media,
            subtitles,
            position: AtomicU64::new(0f64.to_bits()),
            stop: AtomicBool::new(false),
            feed: Feed::default(),
            save: caller(true).on_complete.unwrap(),
        }
    }

    fn config<'a>(
        &'a self,
        duration: f64,
        language: Option<&'a str>,
        model: WhisperModel,
        feed_run: u64,
    ) -> GenerationConfig<'a> {
        GenerationConfig {
            subtitles_dir: &self.subtitles,
            media: &self.media,
            duration,
            audio_index: 0,
            language,
            max_line: None,
            phrases: None,
            variant: None,
            model,
            position: &self.position,
            stop: &self.stop,
            feed: &self.feed,
            feed_run,
            on_complete: Some(&self.save),
        }
    }

    fn at(&self, seconds: f64) {
        self.position.store(seconds.to_bits(), Ordering::SeqCst);
    }

    fn key(&self, language: Option<&str>) -> String {
        cache_key_for_file(&self.media, 0, &spoken_tag(language)).unwrap()
    }

    fn cache(&self, language: Option<&str>) -> SubtitleCache {
        SubtitleCache::open(&self.subtitles, &self.key(language), &self.media)
    }

    fn run(
        &self,
        config: &GenerationConfig,
        fake: &mut Fake,
    ) -> (GenerationOutcome, Vec<GenerationEvent>) {
        let mut events = Vec::new();
        let outcome = run_generation(config, fake, |e| events.push(e));
        (outcome, events)
    }
}

#[test]
fn a_file_is_recognized_chunk_by_chunk_in_order_and_ends_complete() {
    let setup = Setup::new();
    let config = setup.config(75.0, None, WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    let (outcome, events) = setup.run(&config, &mut fake);
    assert_eq!(outcome, GenerationOutcome::Complete);
    assert_eq!(fake.extracted, [(0.0, 30.0), (30.0, 60.0), (60.0, 75.0)]);
    assert_eq!(
        (fake.started, fake.killed),
        (1, 0),
        "one server serves the whole run"
    );
    let progress: Vec<u8> = events
        .iter()
        .filter_map(|e| {
            if let GenerationEvent::Progress(p) = e {
                Some(*p)
            } else {
                None
            }
        })
        .collect();
    // The last chunk reaches 100 and the completion mark repeats it.
    assert_eq!(progress, [0, 40, 80, 100, 100]);
    assert_eq!(
        events[0],
        GenerationEvent::Phase(GenerationPhase::Generating)
    );
    assert_eq!(
        events[1],
        GenerationEvent::Progress(0),
        "the first progress is what the cache already covers"
    );
    assert!(matches!(
        events.last(),
        Some(GenerationEvent::Progress(100))
    ));
    // Progress, then the track, after every chunk that had lines.
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, GenerationEvent::Track { .. }))
            .count(),
        3
    );
    assert!(
        matches!(events[2], GenerationEvent::Progress(40))
            && matches!(events[3], GenerationEvent::Track { .. })
    );
    // The cache holds what was committed, and says it is complete.
    let cache = setup.cache(None);
    assert!(cache.is_complete(75.0) && cache.cues().len() == 3);
    assert_eq!(cache.model(), WhisperModel::Small.component().id);
    assert_eq!(cache.covered(), [(0.0, 75.0)]);
}

#[test]
fn a_complete_generation_is_saved_next_to_the_video_and_a_partial_one_is_not() {
    let setup = Setup::new();
    let config = setup.config(75.0, Some("it"), WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    let (outcome, _) = setup.run(&config, &mut fake);
    assert_eq!(outcome, GenerationOutcome::Complete);
    let saved = setup.dir.path().join("film.it.srt");
    assert_eq!(
        std::fs::read(&saved).unwrap(),
        std::fs::read(setup.cache(Some("it")).srt_path()).unwrap()
    );
    // With the setting off nothing is written.
    let setup = Setup::new();
    let mut config = setup.config(75.0, Some("it"), WhisperModel::Small, 0);
    let keep = caller(false).on_complete;
    config.on_complete = keep.as_ref();
    let mut fake = Fake::new(&setup.stop);
    let (outcome, _) = setup.run(&config, &mut fake);
    assert_eq!(outcome, GenerationOutcome::Complete);
    assert!(!setup.dir.path().join("film.it.srt").exists());
    // A run that stops before the end leaves only the cache copy.
    let setup = Setup::new();
    let config = setup.config(75.0, Some("it"), WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    fake.transcribe = Box::new(|index, _| {
        if index == 1 {
            setup.stop.store(true, Ordering::SeqCst);
        }
        Ok(speech("hello"))
    });
    let (outcome, _) = setup.run(&config, &mut fake);
    assert_eq!(outcome, GenerationOutcome::Cancelled);
    assert!(setup.cache(Some("it")).cues().len() == 1);
    assert!(!setup.dir.path().join("film.it.srt").exists());
}

#[test]
fn the_part_after_the_playback_position_comes_first_then_the_start_of_the_file() {
    let setup = Setup::new();
    setup.at(100.0);
    let config = setup.config(120.0, None, WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    let (outcome, _) = setup.run(&config, &mut fake);
    assert_eq!(outcome, GenerationOutcome::Complete);
    // It starts two seconds before the position, and the last chunk of the file is not left as a scrap.
    assert_eq!(
        fake.extracted,
        [
            (98.0, 120.0),
            (0.0, 30.0),
            (30.0, 60.0),
            (60.0, 90.0),
            (90.0, 98.0)
        ]
    );
}

#[test]
fn a_moved_position_changes_the_next_chunk() {
    let setup = Setup::new();
    let config = setup.config(600.0, None, WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    fake.transcribe = Box::new(|index, _| {
        // The user seeks far ahead after the first chunk; the stop ends the test after the second.
        if index == 0 {
            setup.at(400.0);
        } else {
            setup.stop.store(true, Ordering::SeqCst);
        }
        Ok(speech("hello"))
    });
    let (outcome, _) = setup.run(&config, &mut fake);
    assert_eq!(outcome, GenerationOutcome::Cancelled);
    assert_eq!(fake.extracted[0], (0.0, 30.0));
    assert_eq!(fake.extracted[1], (398.0, 428.0));
}

#[test]
fn a_run_resumes_from_what_the_cache_already_covers() {
    let setup = Setup::new();
    std::fs::create_dir_all(&setup.subtitles).unwrap();
    let mut cache = setup.cache(None);
    cache.set_model("small");
    cache
        .add_chunk((0.0, 60.0), vec![Cue::new(1.0, 2.0, "before")])
        .unwrap();
    let config = setup.config(90.0, None, WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    let (outcome, events) = setup.run(&config, &mut fake);
    assert_eq!(outcome, GenerationOutcome::Complete);
    assert_eq!(fake.extracted, [(60.0, 90.0)]);
    assert_eq!(events[1], GenerationEvent::Progress(66));
    assert!(
        matches!(events[2], GenerationEvent::Track { .. }),
        "an existing track is announced at once: {events:?}"
    );
    assert_eq!(setup.cache(None).cues().len(), 2);
}

#[test]
fn a_run_that_finds_everything_done_marks_it_complete_without_a_server() {
    let setup = Setup::new();
    std::fs::create_dir_all(&setup.subtitles).unwrap();
    let mut cache = setup.cache(None);
    cache
        .add_chunk((0.0, 60.0), vec![Cue::new(1.0, 2.0, "x")])
        .unwrap();
    let config = setup.config(60.0, None, WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    let (outcome, events) = setup.run(&config, &mut fake);
    assert_eq!(outcome, GenerationOutcome::Complete);
    assert_eq!((fake.started, fake.extracted.len()), (0, 0));
    assert!(matches!(
        events.last(),
        Some(GenerationEvent::Progress(100))
    ));
}

#[test]
fn stopping_while_the_audio_is_extracted_ends_the_run_and_commits_nothing() {
    let setup = Setup::new();
    let config = setup.config(75.0, None, WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    fake.extract = Box::new(|_, _| {
        setup.stop.store(true, Ordering::SeqCst);
        Err(ExtractError::Stopped)
    });
    let (outcome, events) = setup.run(&config, &mut fake);
    assert_eq!(outcome, GenerationOutcome::Cancelled);
    assert_eq!(fake.calls, 0);
    assert!(setup.cache(None).covered().is_empty());
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, GenerationEvent::Track { .. }))
    );
}

#[test]
fn a_stop_before_the_first_chunk_does_not_even_start_the_server() {
    let setup = Setup::new();
    setup.stop.store(true, Ordering::SeqCst);
    let config = setup.config(75.0, None, WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    let (outcome, events) = setup.run(&config, &mut fake);
    assert_eq!(outcome, GenerationOutcome::Cancelled);
    assert_eq!(fake.started, 0);
    assert_eq!(
        events.len(),
        2,
        "only the opening phase and progress: {events:?}"
    );
}

#[test]
fn stopping_while_the_server_recognizes_ends_the_run_even_when_the_request_failed() {
    let setup = Setup::new();
    let config = setup.config(75.0, None, WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    fake.transcribe = Box::new(|_, _| {
        // Cancelling kills the server, so the request fails.
        setup.stop.store(true, Ordering::SeqCst);
        Err(SpeechError::Io("connection reset".into()))
    });
    let (outcome, _) = setup.run(&config, &mut fake);
    assert_eq!(outcome, GenerationOutcome::Cancelled);
    assert_eq!(
        fake.killed, 0,
        "a cancelled run does not count as a failure to start over"
    );
    assert!(setup.cache(None).covered().is_empty());
}

#[test]
fn a_chunk_recognized_after_the_stop_is_not_written() {
    let setup = Setup::new();
    let config = setup.config(75.0, None, WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    fake.transcribe = Box::new(|_, _| {
        setup.stop.store(true, Ordering::SeqCst);
        Ok(speech("late"))
    });
    let (outcome, _) = setup.run(&config, &mut fake);
    assert_eq!(outcome, GenerationOutcome::Cancelled);
    assert!(setup.cache(None).covered().is_empty() && setup.cache(None).cues().is_empty());
}

#[test]
fn a_newer_run_of_the_same_entry_takes_the_right_to_write() {
    let setup = Setup::new();
    let config = setup.config(75.0, None, WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    let key = setup.key(None);
    fake.transcribe = Box::new(move |_, _| {
        let _newer = Claim::new(&key);
        Ok(speech("old run"))
    });
    let (outcome, _) = setup.run(&config, &mut fake);
    assert_eq!(outcome, GenerationOutcome::Cancelled);
    assert!(setup.cache(None).covered().is_empty());
}

#[test]
fn one_failed_recognition_restarts_the_server_and_two_in_a_row_fail_the_run() {
    let setup = Setup::new();
    let config = setup.config(75.0, None, WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    fake.transcribe = Box::new(|_, _| Err(SpeechError::Timeout));
    let (outcome, _) = setup.run(&config, &mut fake);
    assert_eq!(
        outcome,
        GenerationOutcome::Failed(GenerationFailure::Engine)
    );
    assert_eq!((fake.started, fake.killed, fake.calls), (2, 1, 2));
    assert_eq!(
        fake.extracted,
        [(0.0, 30.0), (0.0, 30.0)],
        "the same chunk is tried again"
    );
}

#[test]
fn the_server_restarted_after_a_failed_request_starts_on_the_processor() {
    let setup = Setup::new();
    let config = setup.config(75.0, None, WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    fake.transcribe = Box::new(|index, _| {
        if index == 0 {
            Err(SpeechError::Timeout)
        } else {
            Ok(speech("hello"))
        }
    });
    let (outcome, _) = setup.run(&config, &mut fake);
    assert_eq!(outcome, GenerationOutcome::Complete);
    assert_eq!(fake.start_on_cpu, [false, true]);
}

#[test]
fn a_success_resets_the_count_of_failures() {
    let setup = Setup::new();
    let config = setup.config(75.0, None, WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    fake.transcribe = Box::new(|index, _| {
        if index % 2 == 0 {
            Err(SpeechError::Timeout)
        } else {
            Ok(speech("hello"))
        }
    });
    let (outcome, _) = setup.run(&config, &mut fake);
    assert_eq!(outcome, GenerationOutcome::Complete);
    assert_eq!(
        (fake.started, fake.killed),
        (4, 3),
        "every failure starts the server again"
    );
    assert_eq!(setup.cache(None).covered(), [(0.0, 75.0)]);
}

#[test]
fn a_server_that_does_not_start_fails_or_cancels_the_run_before_any_audio_is_read() {
    let setup = Setup::new();
    let config = setup.config(75.0, None, WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    fake.starts.push_back(Err(StartFailure::Failed));
    let (outcome, _) = setup.run(&config, &mut fake);
    assert_eq!(
        outcome,
        GenerationOutcome::Failed(GenerationFailure::Engine)
    );
    assert!(fake.extracted.is_empty());

    let mut fake = Fake::new(&setup.stop);
    fake.starts.push_back(Err(StartFailure::Cancelled));
    let (outcome, _) = setup.run(&config, &mut fake);
    assert_eq!(outcome, GenerationOutcome::Cancelled);
    assert!(fake.extracted.is_empty());
}

#[test]
fn an_extraction_that_fails_fails_the_run() {
    let setup = Setup::new();
    let config = setup.config(75.0, None, WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    fake.extract = Box::new(|_, _| Err(ExtractError::Failed("no audio".into())));
    let (outcome, _) = setup.run(&config, &mut fake);
    assert_eq!(
        outcome,
        GenerationOutcome::Failed(GenerationFailure::Unknown)
    );
    assert_eq!(fake.calls, 0);
}

#[test]
fn a_silent_chunk_counts_as_done_without_calling_the_server_or_adding_a_track() {
    let setup = Setup::new();
    let config = setup.config(60.0, None, WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    fake.extract = Box::new(|_, _| Err(ExtractError::Empty));
    let (outcome, events) = setup.run(&config, &mut fake);
    assert_eq!(outcome, GenerationOutcome::Complete);
    assert_eq!((fake.extracted.len(), fake.calls), (2, 0));
    assert!(!events.iter().any(|e| matches!(
        e,
        GenerationEvent::Track { .. } | GenerationEvent::Measured(_)
    )));
    assert!(setup.cache(None).cues().is_empty());
    assert!(setup.cache(None).is_complete(60.0));
}

#[test]
fn the_speed_of_the_accurate_model_is_measured_on_the_second_chunk_only() {
    let setup = Setup::new();
    let config = setup.config(120.0, None, WhisperModel::Turbo, 0);
    let mut fake = Fake::new(&setup.stop);
    let (_, events) = setup.run(&config, &mut fake);
    let measured: Vec<f64> = events
        .iter()
        .filter_map(|e| {
            if let GenerationEvent::Measured(r) = e {
                Some(*r)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(measured, [6.0], "30 s of audio in 5 s of recognition");
    assert_eq!(
        setup.cache(None).model(),
        WhisperModel::Turbo.component().id
    );

    let setup = Setup::new();
    let config = setup.config(120.0, None, WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    let (_, events) = setup.run(&config, &mut fake);
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, GenerationEvent::Measured(_)))
    );
}

#[test]
fn silent_chunks_and_failures_do_not_count_toward_the_measurement() {
    let setup = Setup::new();
    let config = setup.config(120.0, None, WhisperModel::Turbo, 0);
    let mut fake = Fake::new(&setup.stop);
    fake.extract = Box::new(|start, _| {
        if start == 0.0 {
            Err(ExtractError::Empty)
        } else {
            Ok(b"wav".to_vec())
        }
    });
    let (_, events) = setup.run(&config, &mut fake);
    let measured = events
        .iter()
        .filter(|e| matches!(e, GenerationEvent::Measured(_)))
        .count();
    assert_eq!(
        measured, 1,
        "the second recognized chunk is the third one extracted"
    );
    assert_eq!(fake.calls, 3);
}

#[test]
fn a_language_the_user_fixed_is_used_and_locked_from_the_first_chunk() {
    let setup = Setup::new();
    let config = setup.config(60.0, Some("it"), WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    let (outcome, _) = setup.run(&config, &mut fake);
    assert_eq!(outcome, GenerationOutcome::Complete);
    assert_eq!(
        fake.languages,
        [Some("it".to_string()), Some("it".to_string())]
    );
    assert_eq!(setup.cache(Some("it")).locked_language(), Some("it"));
    assert!(
        setup.cache(None).cues().is_empty(),
        "the entry of a fixed language is another entry"
    );
}

#[test]
fn a_detected_language_is_used_only_once_enough_chunks_agree() {
    let setup = Setup::new();
    let config = setup.config(150.0, None, WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    fake.transcribe = Box::new(|_, _| {
        Ok(Transcript {
            language: Some("fr".into()),
            language_probability: Some(0.95),
            segments: vec![Cue::new(1.0, 2.0, "une phrase assez longue pour compter")],
        })
    });
    let (outcome, _) = setup.run(&config, &mut fake);
    assert_eq!(outcome, GenerationOutcome::Complete);
    let asked: Vec<Option<&str>> = fake.languages.iter().map(Option::as_deref).collect();
    assert_eq!(
        &asked[..3],
        [None, None, None],
        "detection until the votes agree"
    );
    assert!(asked[3..].iter().all(|l| *l == Some("fr")), "{asked:?}");
    assert_eq!(setup.cache(None).locked_language(), Some("fr"));
}

#[test]
fn an_unsure_language_never_settles() {
    let setup = Setup::new();
    let config = setup.config(150.0, None, WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    fake.transcribe = Box::new(|_, _| {
        Ok(Transcript {
            language: Some("fr".into()),
            language_probability: Some(0.2),
            segments: vec![Cue::new(1.0, 2.0, "une phrase assez longue pour compter")],
        })
    });
    let (_, _) = setup.run(&config, &mut fake);
    assert!(fake.languages.iter().all(Option::is_none));
    assert_eq!(setup.cache(None).locked_language(), None);
}

#[test]
fn every_committed_chunk_tells_the_feed() {
    let setup = Setup::new();
    let run = setup.feed.started();
    let before = setup.feed.version();
    let config = setup.config(75.0, None, WhisperModel::Small, run);
    let mut fake = Fake::new(&setup.stop);
    let _ = setup.run(&config, &mut fake);
    // Three chunks and the completion mark each grow the feed; the entry call is one more change.
    assert!(
        setup.feed.version() >= before + 4,
        "{} vs {before}",
        setup.feed.version()
    );
    assert!(setup.feed.active_for(&setup.key(None)));
}

#[test]
fn with_nothing_to_plan_the_run_waits_and_naps_until_it_is_stopped() {
    let setup = Setup::new();
    // A file of unknown length has no chunk to plan and is never complete.
    let config = setup.config(0.0, None, WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    fake.stop_at_nap = Some(4);
    let (outcome, events) = setup.run(&config, &mut fake);
    assert_eq!(outcome, GenerationOutcome::Cancelled);
    assert_eq!(fake.naps, 4);
    let waiting = events
        .iter()
        .filter(|e| **e == GenerationEvent::Phase(GenerationPhase::Waiting))
        .count();
    assert_eq!(
        waiting, 1,
        "the waiting phase is announced once: {events:?}"
    );
    assert_eq!(
        (fake.started, fake.killed),
        (0, 0),
        "no server was running, so none is stopped"
    );
}

#[test]
fn a_cache_key_that_cannot_be_made_fails_the_run_as_unknown() {
    let setup = Setup::new();
    std::fs::remove_file(&setup.media).unwrap();
    let config = setup.config(75.0, None, WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    let (outcome, events) = setup.run(&config, &mut fake);
    assert_eq!(
        outcome,
        GenerationOutcome::Failed(GenerationFailure::Unknown)
    );
    assert!(events.is_empty());
}

#[test]
fn a_cache_folder_that_cannot_be_made_fails_the_run_as_disk() {
    let setup = Setup::new();
    std::fs::write(&setup.subtitles, b"a file where the folder should be").unwrap();
    let config = setup.config(75.0, None, WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    let (outcome, events) = setup.run(&config, &mut fake);
    assert_eq!(outcome, GenerationOutcome::Failed(GenerationFailure::Disk));
    assert!(events.is_empty());
}

#[test]
fn the_cache_files_keep_their_names_and_keys() {
    let setup = Setup::new();
    let config = setup.config(30.0, None, WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    let _ = setup.run(&config, &mut fake);
    let key = cache_key_for_file(&setup.media, 0, "auto").unwrap();
    assert!(
        setup.subtitles.join(format!("{key}.srt")).is_file(),
        "{:?}",
        std::fs::read_dir(&setup.subtitles)
            .unwrap()
            .collect::<Vec<_>>()
    );
    assert!(setup.subtitles.join(format!("{key}.json")).is_file());
}

#[test]
fn no_variant_keeps_the_key() {
    let setup = Setup::new();
    let config = setup.config(30.0, Some("it"), WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    let _ = setup.run(&config, &mut fake);
    let key = cache_key_for_file(&setup.media, 0, &spoken_tag(Some("it"))).unwrap();
    assert!(setup.subtitles.join(format!("{key}.srt")).is_file());
    assert_eq!(entry_tag(Some("it"), None), spoken_tag(Some("it")));
    assert_eq!(entry_tag(None, None), spoken_tag(None));
}

#[test]
fn a_variant_has_an_entry_of_its_own() {
    let setup = Setup::new();
    for variant in [None, Some("phrases")] {
        let config = GenerationConfig {
            variant,
            ..setup.config(30.0, None, WhisperModel::Small, 0)
        };
        let mut fake = Fake::new(&setup.stop);
        let (outcome, _) = setup.run(&config, &mut fake);
        assert_eq!(outcome, GenerationOutcome::Complete);
    }
    assert_eq!(entry_tag(None, Some("phrases")), "auto+phrases");
    let texts = std::fs::read_dir(&setup.subtitles)
        .unwrap()
        .filter(|e| e.as_ref().unwrap().path().extension() == Some("srt".as_ref()))
        .count();
    assert_eq!(texts, 2);
    let found = |variant| {
        lookup_generation_cache(&setup.subtitles, &setup.media, 0, None, variant, 30.0)
            .unwrap()
            .srt
            .unwrap()
    };
    assert_ne!(found(None), found(Some("phrases")));
    assert_eq!(
        lookup_generation_cache(
            &setup.subtitles,
            &setup.media,
            0,
            None,
            Some("subtitles"),
            30.0
        ),
        None
    );
}

#[test]
fn waiting_for_a_server_ends_when_it_answers() {
    let stop = AtomicBool::new(false);
    let mut asked = 0;
    let ready = await_ready(
        "server",
        &stop,
        Duration::from_secs(5),
        || {
            asked += 1;
            asked == 3
        },
        || false,
    );
    assert_eq!((ready, asked), (Ok(()), 3));
}

#[test]
fn waiting_for_a_server_that_quit_says_so_and_a_stop_wins_over_it() {
    let stop = AtomicBool::new(false);
    assert_eq!(
        await_ready("server", &stop, Duration::from_secs(5), || false, || true),
        Err((StartFailure::Failed, true))
    );
    assert_eq!(
        await_ready("server", &stop, Duration::ZERO, || false, || false),
        Err((StartFailure::Failed, false)),
        "timed out, not quit"
    );
    stop.store(true, Ordering::SeqCst);
    assert_eq!(
        await_ready("server", &stop, Duration::from_secs(5), || true, || false),
        Err((StartFailure::Cancelled, false))
    );
    let stop = AtomicBool::new(false);
    let result = await_ready(
        "server",
        &stop,
        Duration::from_secs(5),
        || false,
        || {
            stop.store(true, Ordering::SeqCst);
            true
        },
    );
    assert_eq!(
        result,
        Err((StartFailure::Cancelled, false)),
        "a server that quit because it was stopped is a cancel"
    );
}

#[test]
fn the_cache_lookup_finds_a_saved_entry_of_the_same_track_and_language() {
    let setup = Setup::new();
    assert_eq!(
        lookup_generation_cache(&setup.subtitles, &setup.media, 0, None, None, 60.0),
        None,
        "no folder yet"
    );
    std::fs::create_dir_all(&setup.subtitles).unwrap();
    assert_eq!(
        lookup_generation_cache(&setup.subtitles, &setup.media, 0, None, None, 60.0),
        None,
        "no entry yet"
    );
    let mut cache = setup.cache(None);
    cache.set_model("m");
    cache.add_chunk((0.0, 30.0), Vec::new()).unwrap();
    assert_eq!(
        lookup_generation_cache(&setup.subtitles, &setup.media, 0, None, None, 60.0),
        Some(CachedGeneration {
            srt: None,
            language: None,
            percent: 50,
            complete: false,
        }),
        "an entry without lines"
    );
    cache.lock_language("it");
    cache
        .add_chunk((30.0, 60.0), vec![Cue::new(1.0, 2.0, "Ciao")])
        .unwrap();
    let found =
        lookup_generation_cache(&setup.subtitles, &setup.media, 0, None, None, 60.0).unwrap();
    assert_eq!(found.language.as_deref(), Some("it"));
    assert_eq!(found.srt.as_deref(), Some(cache.srt_path()));
    assert_eq!(
        lookup_generation_cache(&setup.subtitles, &setup.media, 1, None, None, 60.0),
        None,
        "another audio track"
    );
    assert_eq!(
        lookup_generation_cache(&setup.subtitles, &setup.media, 0, Some("en"), None, 60.0),
        None,
        "another spoken language"
    );
    assert_eq!(
        lookup_generation_cache(
            &setup.subtitles,
            &setup.dir.path().join("none.mkv"),
            0,
            None,
            None,
            60.0
        ),
        None,
        "a file that is gone"
    );
}

#[test]
fn one_damaged_chunk_is_skipped_after_a_retry_and_the_rest_is_still_done() {
    let setup = Setup::new();
    let config = setup.config(150.0, None, WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    fake.extract = Box::new(|start, _| {
        if start == 30.0 {
            Err(ExtractError::Failed("Invalid data".into()))
        } else {
            Ok(b"wav".to_vec())
        }
    });
    let (outcome, _) = setup.run(&config, &mut fake);
    assert_eq!(outcome, GenerationOutcome::Complete);
    assert_eq!(
        fake.extracted.iter().filter(|r| r.0 == 30.0).count(),
        2,
        "the damaged chunk is tried twice"
    );
    assert!(setup.cache(None).is_complete(150.0));
}

#[test]
fn chunks_that_keep_failing_end_the_run_and_are_not_written_as_done() {
    let setup = Setup::new();
    let config = setup.config(300.0, None, WhisperModel::Small, 0);
    let mut fake = Fake::new(&setup.stop);
    fake.extract = Box::new(|_, _| Err(ExtractError::Failed("no audio".into())));
    let (outcome, _) = setup.run(&config, &mut fake);
    assert_eq!(
        outcome,
        GenerationOutcome::Failed(GenerationFailure::Unknown)
    );
    assert!(
        setup.cache(None).covered().is_empty(),
        "a later run tries them again"
    );
}

#[test]
fn text_thrown_away_when_the_language_settles_is_reported_to_the_feed() {
    let setup = Setup::new();
    let run = setup.feed.started();
    let config = setup.config(150.0, None, WhisperModel::Small, run);
    let mut fake = Fake::new(&setup.stop);
    // The first chunk is heard as English, the next ones as French: French wins and chunk 0 is redone.
    fake.transcribe = Box::new(|call, _| {
        let language = if call == 0 { "en" } else { "fr" };
        Ok(Transcript {
            language: Some(language.into()),
            language_probability: Some(0.95),
            segments: vec![Cue::new(1.0, 2.0, "une phrase assez longue pour compter")],
        })
    });
    let _ = setup.run(&config, &mut fake);
    let (ranges, _) = setup.feed.redone_since(0, &setup.key(None));
    assert_eq!(ranges, vec![(0.0, 30.0)]);
}
