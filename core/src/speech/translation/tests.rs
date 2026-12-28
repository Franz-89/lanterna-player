//! The loop is run against a fake chat service (a transport that answers the numbered lines of the
//! prompt) and a fake runtime that records what the loop asked of the app. The cache is a real one in a
//! temporary folder.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::Value;

use super::*;
use crate::speech::http::HttpResponse;
use crate::speech::request::OnComplete;
use crate::speech::translate::HttpTransport;

/// What the fake service answers to one request: the translated lines, nothing usable, or an error.
type Reply = Result<Option<Vec<String>>, SpeechError>;
type Handler = Box<dyn FnMut(usize, &[String]) -> Reply + Send>;

#[derive(Clone)]
struct FakeService {
    handler: Arc<Mutex<Handler>>,
    /// The prompt of every request.
    prompts: Arc<Mutex<Vec<String>>>,
    /// The lines of every request.
    asked: Arc<Mutex<Vec<Vec<String>>>>,
}

impl FakeService {
    fn new(handler: impl FnMut(usize, &[String]) -> Reply + Send + 'static) -> FakeService {
        FakeService {
            handler: Arc::new(Mutex::new(Box::new(handler))),
            prompts: Arc::default(),
            asked: Arc::default(),
        }
    }

    /// Prefixes every line with `T:`.
    fn echo() -> FakeService {
        FakeService::new(|_, lines| Ok(Some(lines.iter().map(|l| format!("T:{l}")).collect())))
    }

    fn client(&self) -> ChatClient {
        ChatClient::new(
            Arc::new(self.clone()),
            "http://127.0.0.1:1",
            "model",
            "subtitle lines",
        )
    }

    fn requests(&self) -> usize {
        self.asked.lock().unwrap().len()
    }

    fn all_lines(&self) -> Vec<String> {
        self.asked
            .lock()
            .unwrap()
            .iter()
            .flatten()
            .cloned()
            .collect()
    }
}

impl HttpTransport for FakeService {
    fn post_json(
        &self,
        _url: &str,
        _headers: &[(String, String)],
        body: &[u8],
        _timeout: Duration,
    ) -> Result<HttpResponse, SpeechError> {
        let json: Value = serde_json::from_slice(body).unwrap();
        let prompt = json
            .pointer("/messages/0/content")
            .and_then(Value::as_str)
            .unwrap()
            .to_string();
        let lines: Vec<String> = prompt
            .split("Lines to translate:\n")
            .nth(1)
            .unwrap()
            .lines()
            .map(|l| l.split_once(". ").unwrap().1.to_string())
            .collect();
        let call = {
            let mut asked = self.asked.lock().unwrap();
            asked.push(lines.clone());
            asked.len() - 1
        };
        self.prompts.lock().unwrap().push(prompt);
        let answer = (self.handler.lock().unwrap())(call, &lines)?;
        let content = match answer {
            Some(texts) => texts
                .iter()
                .enumerate()
                .map(|(i, t)| format!("{}. {t}", i + 1))
                .collect::<Vec<_>>()
                .join("\n"),
            // Nothing numbered and nothing plain: not a translation, not even of a single line.
            None => String::new(),
        };
        let body = serde_json::json!({"choices": [{"message": {"content": content}, "finish_reason": "stop"}]}).to_string().into_bytes();
        Ok(HttpResponse {
            status: 200,
            headers: Vec::new(),
            body,
        })
    }
}

struct FakeRuntime {
    stop: Arc<AtomicBool>,
    service: FakeService,
    /// Answers of `client()`: whether a server was started now. Empty means "start one if none runs".
    starts: VecDeque<Result<bool, StartFailure>>,
    running: bool,
    stopped_servers: usize,
    request_failures: usize,
    naps: Vec<Duration>,
    base: Instant,
    elapsed: Duration,
    /// How far each reading of the clock moves it.
    step: Duration,
    /// The run is stopped when the server is stopped for being idle.
    stop_when_idle_stops: bool,
}

impl FakeRuntime {
    fn new(setup: &Setup, service: &FakeService) -> FakeRuntime {
        FakeRuntime {
            stop: Arc::clone(&setup.stop),
            service: service.clone(),
            starts: VecDeque::new(),
            running: false,
            stopped_servers: 0,
            request_failures: 0,
            naps: Vec::new(),
            base: Instant::now(),
            elapsed: Duration::ZERO,
            step: Duration::ZERO,
            stop_when_idle_stops: false,
        }
    }
}

impl TranslationRuntime for FakeRuntime {
    fn client(&mut self) -> Result<(ChatClient, bool), StartFailure> {
        let started = match self.starts.pop_front() {
            Some(Err(failure)) => return Err(failure),
            Some(Ok(started)) => started,
            None => !self.running,
        };
        self.running = true;
        Ok((self.service.client(), started))
    }

    fn server_running(&self) -> bool {
        self.running
    }

    fn stop_server(&mut self) {
        self.running = false;
        self.stopped_servers += 1;
        if self.stop_when_idle_stops {
            self.stop.store(true, Ordering::SeqCst);
        }
    }

    fn request_failed(&mut self) {
        self.request_failures += 1;
    }

    fn now(&mut self) -> Instant {
        self.elapsed += self.step;
        self.base + self.elapsed
    }

    fn nap(&mut self, _stop: &AtomicBool, total: Duration) {
        self.naps.push(total);
    }
}

struct Setup {
    dir: tempfile::TempDir,
    media: PathBuf,
    subtitles: PathBuf,
    ffmpeg: PathBuf,
    position: AtomicU64,
    stop: Arc<AtomicBool>,
    feed: Feed,
    /// Saves the finished text next to the video, as the film subtitles do.
    save: OnComplete,
}

impl Setup {
    fn new() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("film.mkv");
        std::fs::write(&media, b"x").unwrap();
        let ffmpeg = dir.path().join("no-ffmpeg");
        let subtitles = dir.path().join("subtitles");
        Setup {
            dir,
            media,
            subtitles,
            ffmpeg,
            position: AtomicU64::new(0f64.to_bits()),
            stop: Arc::new(AtomicBool::new(false)),
            feed: Feed::default(),
            save: crate::subtitles::caller(true).on_complete.unwrap(),
        }
    }

    /// An SRT file with `count` lines, one every `every` seconds, each named `line N`.
    fn srt(&self, count: usize, every: f64) -> TrackSource {
        let cues: Vec<Cue> = (0..count)
            .map(|i| {
                Cue::new(
                    i as f64 * every + 0.5,
                    i as f64 * every + 2.0,
                    format!("line {i}"),
                )
            })
            .collect();
        self.track(&cues)
    }

    fn track(&self, cues: &[Cue]) -> TrackSource {
        let path = self.dir.path().join("source.srt");
        std::fs::write(&path, crate::speech::srt::write(cues)).unwrap();
        TrackSource::Srt(path)
    }

    fn config<'a>(&'a self, source: TranslationSource<'a>, duration: f64) -> TranslationConfig<'a> {
        TranslationConfig {
            subtitles_dir: &self.subtitles,
            media: &self.media,
            duration,
            ffmpeg: &self.ffmpeg,
            source,
            source_tag: "ext:track",
            target: "it",
            target_name: "Italian",
            position: &self.position,
            stop: &self.stop,
            feed: &self.feed,
            stamp_model: Some("llama-model"),
            covered_after_progress: false,
            on_complete: Some(&self.save),
        }
    }

    fn cache(&self) -> SubtitleCache {
        let key =
            cache_key_for_file(&self.media, 0, &translation_cache_tag("it", "ext:track")).unwrap();
        SubtitleCache::open(&self.subtitles, &key, &self.media)
    }

    fn run(
        &self,
        config: &TranslationConfig,
        runtime: &mut FakeRuntime,
    ) -> (TranslationOutcome, Vec<TranslationEvent>) {
        let mut events = Vec::new();
        let outcome = run_translation(config, runtime, |e| events.push(e));
        (outcome, events)
    }
}

fn progress(events: &[TranslationEvent]) -> Vec<u8> {
    events
        .iter()
        .filter_map(|e| {
            if let TranslationEvent::Progress(p) = e {
                Some(*p)
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn a_track_is_translated_in_batches_in_order_and_the_entry_ends_complete() {
    let setup = Setup::new();
    let track = setup.srt(25, 4.0);
    let config = setup.config(TranslationSource::Track(&track), 100.0);
    let service = FakeService::echo();
    let mut runtime = FakeRuntime::new(&setup, &service);
    let (outcome, events) = setup.run(&config, &mut runtime);
    assert_eq!(outcome, TranslationOutcome::Complete);
    // The stretches are 30 s of text: the lines that start in each.
    let sizes: Vec<usize> = service.asked.lock().unwrap().iter().map(Vec::len).collect();
    assert_eq!(sizes, [8, 7, 8, 2]);
    assert_eq!(service.all_lines()[0], "line 0");
    let cache = setup.cache();
    assert!(cache.is_complete(100.0));
    assert_eq!(cache.cues().len(), 25);
    assert!(cache.cues().iter().all(|c| c.text.starts_with("T:line ")));
    assert_eq!(
        (cache.locked_language(), cache.model()),
        (Some("it"), "llama-model")
    );
    // Phase first, then in every chunk the progress (when it moved), the covered ranges and the track.
    assert_eq!(events[0], TranslationEvent::Progress(0));
    assert_eq!(
        events[1],
        TranslationEvent::Phase(TranslationPhase::Translating)
    );
    // The server is started for the first request, and the app says "starting" meanwhile, so the phase is repeated.
    assert_eq!(
        events[2],
        TranslationEvent::Phase(TranslationPhase::Translating)
    );
    assert!(matches!(events[3], TranslationEvent::Progress(_)));
    assert!(
        matches!(events[4], TranslationEvent::Covered(_))
            && matches!(events[5], TranslationEvent::Track(_))
    );
    assert_eq!(progress(&events).last(), Some(&100));
    assert_eq!(
        events.last(),
        Some(&TranslationEvent::Progress(100)),
        "without the covered ranges after it"
    );
    assert!(runtime.running && runtime.stopped_servers == 0);
}

#[test]
fn a_complete_translation_is_saved_next_to_the_video_under_the_target_language() {
    let setup = Setup::new();
    let track = setup.srt(25, 4.0);
    let config = setup.config(TranslationSource::Track(&track), 100.0);
    let service = FakeService::echo();
    let mut runtime = FakeRuntime::new(&setup, &service);
    let (outcome, _) = setup.run(&config, &mut runtime);
    assert_eq!(outcome, TranslationOutcome::Complete);
    let saved = setup.media.with_file_name(format!(
        "{}.it.srt",
        setup.media.file_stem().unwrap().to_string_lossy()
    ));
    assert_eq!(
        std::fs::read(saved).unwrap(),
        std::fs::read(setup.cache().srt_path()).unwrap()
    );
}

#[test]
fn an_app_that_wants_the_covered_ranges_after_every_progress_gets_them() {
    let setup = Setup::new();
    let track = setup.srt(5, 4.0);
    let mut config = setup.config(TranslationSource::Track(&track), 30.0);
    config.covered_after_progress = true;
    let service = FakeService::echo();
    let mut runtime = FakeRuntime::new(&setup, &service);
    let (outcome, events) = setup.run(&config, &mut runtime);
    assert_eq!(outcome, TranslationOutcome::Complete);
    assert_eq!(events[0], TranslationEvent::Progress(0));
    assert_eq!(
        events[1],
        TranslationEvent::Covered(Vec::new()),
        "even before there is a line"
    );
    assert_eq!(
        events[2],
        TranslationEvent::Phase(TranslationPhase::Translating)
    );
    let n = events.len();
    assert_eq!(events[n - 2], TranslationEvent::Progress(100));
    assert_eq!(events[n - 1], TranslationEvent::Covered(vec![(0.0, 30.0)]));
}

#[test]
fn an_entry_with_lines_announces_its_ranges_and_track_before_the_first_phase() {
    for flag in [false, true] {
        let setup = Setup::new();
        let track_path = setup.srt(10, 4.0);
        std::fs::create_dir_all(&setup.subtitles).unwrap();
        let mut cache = setup.cache();
        cache
            .add_chunk((0.0, 30.0), vec![Cue::new(1.0, 2.0, "T:line 0")])
            .unwrap();
        let mut config = setup.config(TranslationSource::Track(&track_path), 40.0);
        config.covered_after_progress = flag;
        let service = FakeService::echo();
        let mut runtime = FakeRuntime::new(&setup, &service);
        let (_, events) = setup.run(&config, &mut runtime);
        assert_eq!(events[0], TranslationEvent::Progress(75));
        assert_eq!(events[1], TranslationEvent::Covered(vec![(0.0, 30.0)]));
        assert!(
            matches!(events[2], TranslationEvent::Track(_)),
            "{flag}: {events:?}"
        );
        assert_eq!(
            events[3],
            TranslationEvent::Phase(TranslationPhase::Translating)
        );
        assert_eq!(
            service.all_lines()[0],
            "line 8",
            "the rest of the file only: {flag}"
        );
    }
}

#[test]
fn the_translation_starts_at_the_playback_position() {
    let setup = Setup::new();
    let track = setup.srt(40, 4.0);
    setup.position.store(100.0f64.to_bits(), Ordering::SeqCst);
    let config = setup.config(TranslationSource::Track(&track), 160.0);
    let service = FakeService::echo();
    let mut runtime = FakeRuntime::new(&setup, &service);
    let (outcome, _) = setup.run(&config, &mut runtime);
    assert_eq!(outcome, TranslationOutcome::Complete);
    // The first stretch begins two seconds before the position: line 25 starts at 100.5.
    assert_eq!(service.all_lines()[0], "line 25");
    assert!(
        service.all_lines().iter().any(|l| l == "line 0"),
        "the start of the file follows"
    );
}

#[test]
fn a_stretch_without_lines_is_marked_done_without_a_request() {
    let setup = Setup::new();
    // Lines only after 70 s.
    let cues: Vec<Cue> = (0..4)
        .map(|i| {
            Cue::new(
                70.0 + f64::from(i) * 4.0,
                72.0 + f64::from(i) * 4.0,
                format!("late {i}"),
            )
        })
        .collect();
    let path = setup.dir.path().join("late.srt");
    std::fs::write(&path, crate::speech::srt::write(&cues)).unwrap();
    let track = TrackSource::Srt(path);
    let config = setup.config(TranslationSource::Track(&track), 100.0);
    let service = FakeService::echo();
    let mut runtime = FakeRuntime::new(&setup, &service);
    let (outcome, _) = setup.run(&config, &mut runtime);
    assert_eq!(outcome, TranslationOutcome::Complete);
    assert_eq!(service.requests(), 1);
    assert_eq!(setup.cache().cues().len(), 4);
}

#[test]
fn the_two_lines_before_a_stretch_go_along_as_context() {
    let setup = Setup::new();
    let track = setup.srt(16, 4.0);
    let config = setup.config(TranslationSource::Track(&track), 64.0);
    let service = FakeService::echo();
    let mut runtime = FakeRuntime::new(&setup, &service);
    let _ = setup.run(&config, &mut runtime);
    let prompts = service.prompts.lock().unwrap();
    assert!(!prompts[0].contains("Context (do not translate)"));
    // Lines 0 to 7 are the first stretch; the second has the two before it.
    assert!(
        prompts[1].contains("> line 6\n> line 7\n"),
        "{}",
        prompts[1]
    );
    assert!(!prompts[1].contains("> line 5"));
}

#[test]
fn a_request_that_fails_is_tried_again_after_a_pause_and_the_third_in_a_row_ends_the_run() {
    let setup = Setup::new();
    let track = setup.srt(5, 4.0);
    let config = setup.config(TranslationSource::Track(&track), 30.0);
    let service = FakeService::new(|_, _| Err(SpeechError::Timeout));
    let mut runtime = FakeRuntime::new(&setup, &service);
    let (outcome, _) = setup.run(&config, &mut runtime);
    assert_eq!(
        outcome,
        TranslationOutcome::Failed(TranslationFailure::Service(TranslateFail::Timeout))
    );
    assert_eq!(service.requests(), 3);
    assert_eq!(
        runtime.naps,
        [RETRY_PAUSE, RETRY_PAUSE],
        "no pause after the last try"
    );
    assert_eq!(runtime.request_failures, 2);
    assert!(setup.cache().covered().is_empty());
}

#[test]
fn a_success_resets_the_count_of_failures() {
    let setup = Setup::new();
    let track = setup.srt(25, 4.0);
    let config = setup.config(TranslationSource::Track(&track), 100.0);
    // Two failures, a success, two failures, a success, and so on: never three in a row.
    let service = FakeService::new(|call, lines| {
        if call % 3 < 2 && call < 9 {
            Err(SpeechError::Timeout)
        } else {
            Ok(Some(lines.iter().map(|l| format!("T:{l}")).collect()))
        }
    });
    let mut runtime = FakeRuntime::new(&setup, &service);
    let (outcome, _) = setup.run(&config, &mut runtime);
    assert_eq!(outcome, TranslationOutcome::Complete);
    assert_eq!(runtime.naps.len(), runtime.request_failures);
    assert!(runtime.request_failures >= 4);
}

#[test]
fn a_final_failure_ends_the_run_at_the_first_request() {
    let setup = Setup::new();
    let track = setup.srt(5, 4.0);
    let config = setup.config(TranslationSource::Track(&track), 30.0);
    let service = FakeService::new(|_, _| Err(SpeechError::Parse("nonsense".into())));
    let mut runtime = FakeRuntime::new(&setup, &service);
    let (outcome, _) = setup.run(&config, &mut runtime);
    assert_eq!(
        outcome,
        TranslationOutcome::Failed(TranslationFailure::Service(TranslateFail::Other))
    );
    assert_eq!((service.requests(), runtime.naps.len()), (1, 0));

    // So does a server that does not know the model.
    let service = FakeService::new(|_, _| {
        Err(SpeechError::Status {
            code: 404,
            body: String::new(),
        })
    });
    let mut runtime = FakeRuntime::new(&setup, &service);
    let (outcome, _) = setup.run(&config, &mut runtime);
    assert_eq!(
        outcome,
        TranslationOutcome::Failed(TranslationFailure::Service(TranslateFail::Server(404)))
    );
    assert_eq!(service.requests(), 1);
}

#[test]
fn a_request_that_fails_because_the_run_was_stopped_is_a_cancel_not_a_failure() {
    let setup = Setup::new();
    let track = setup.srt(5, 4.0);
    let config = setup.config(TranslationSource::Track(&track), 30.0);
    // Cancelling kills the server, so the request that was under way fails.
    let stop = Arc::clone(&setup.stop);
    let service = FakeService::new(move |_, _| {
        stop.store(true, Ordering::SeqCst);
        Err(SpeechError::Io("reset".into()))
    });
    let mut runtime = FakeRuntime::new(&setup, &service);
    let (outcome, _) = setup.run(&config, &mut runtime);
    assert_eq!(outcome, TranslationOutcome::Cancelled);
    assert_eq!((runtime.request_failures, runtime.naps.len()), (0, 0));
}

#[test]
fn a_translation_that_lost_the_right_to_write_leaves_the_cache_alone() {
    let setup = Setup::new();
    let track = setup.srt(5, 4.0);
    let config = setup.config(TranslationSource::Track(&track), 30.0);
    // A newer run of the same entry takes the right to write while the service is answering.
    let key =
        cache_key_for_file(&setup.media, 0, &translation_cache_tag("it", "ext:track")).unwrap();
    let service = FakeService::new(move |_, lines| {
        let _newer = Claim::new(&key);
        Ok(Some(lines.to_vec()))
    });
    let mut runtime = FakeRuntime::new(&setup, &service);
    let (outcome, _) = setup.run(&config, &mut runtime);
    assert_eq!(outcome, TranslationOutcome::Cancelled);
    assert!(setup.cache().covered().is_empty());
}

#[test]
fn a_run_stopped_after_the_answer_does_not_write_it() {
    let setup = Setup::new();
    let track = setup.srt(5, 4.0);
    let config = setup.config(TranslationSource::Track(&track), 30.0);
    let stop = Arc::clone(&setup.stop);
    let service = FakeService::new(move |_, lines| {
        stop.store(true, Ordering::SeqCst);
        Ok(Some(lines.to_vec()))
    });
    let mut runtime = FakeRuntime::new(&setup, &service);
    let (outcome, _) = setup.run(&config, &mut runtime);
    assert_eq!(outcome, TranslationOutcome::Cancelled);
    assert!(setup.cache().covered().is_empty() && setup.cache().cues().is_empty());
}

#[test]
fn a_run_stopped_at_the_start_does_nothing() {
    let setup = Setup::new();
    let track = setup.srt(5, 4.0);
    setup.stop.store(true, Ordering::SeqCst);
    let config = setup.config(TranslationSource::Track(&track), 30.0);
    let service = FakeService::echo();
    let mut runtime = FakeRuntime::new(&setup, &service);
    let (outcome, events) = setup.run(&config, &mut runtime);
    assert_eq!(outcome, TranslationOutcome::Cancelled);
    assert_eq!(service.requests(), 0);
    assert_eq!(
        events.last(),
        Some(&TranslationEvent::Phase(TranslationPhase::Translating))
    );
}

#[test]
fn a_line_the_model_cannot_give_back_is_tried_a_couple_of_times_then_left_for_a_later_run() {
    let setup = Setup::new();
    let track = setup.srt(6, 4.0);
    let config = setup.config(TranslationSource::Track(&track), 30.0);
    // The model fails a whole batch that has the bad line in it, and the bad line on its own.
    let service = FakeService::new(|_, lines| {
        if lines.iter().any(|l| l == "line 2") {
            Ok(None)
        } else {
            Ok(Some(lines.iter().map(|l| format!("T:{l}")).collect()))
        }
    });
    let mut runtime = FakeRuntime::new(&setup, &service);
    let (outcome, events) = setup.run(&config, &mut runtime);
    assert_eq!(outcome, TranslationOutcome::UpTo);
    let cache = setup.cache();
    assert!(!cache.is_complete(30.0));
    let texts: Vec<&str> = cache.cues().iter().map(|c| c.text.as_str()).collect();
    assert!(
        texts.contains(&"line 2"),
        "the bad line keeps its text: {texts:?}"
    );
    assert!(
        texts.contains(&"T:line 1") && texts.contains(&"T:line 3"),
        "{texts:?}"
    );
    // The line is asked alone in the batch that held it, then in each of the retries (a batch of one, and the
    // line on its own after it): a run tries it MAX_LINE_TRIES times and not again.
    let alone = service
        .asked
        .lock()
        .unwrap()
        .iter()
        .filter(|l| l.as_slice() == ["line 2"])
        .count();
    assert_eq!(alone, 1 + 2 * (MAX_LINE_TRIES as usize - 1));
    assert!(
        cache
            .covered()
            .iter()
            .all(|&(s, e)| !(s <= 8.6 && e >= 9.9)),
        "{:?}",
        cache.covered()
    );
    assert!(
        matches!(events.last(), Some(TranslationEvent::Progress(_))),
        "UpTo ends with the progress it had"
    );

    // A later run tries the line again, and with a service that can do it the entry ends complete.
    let service = FakeService::echo();
    let mut runtime = FakeRuntime::new(&setup, &service);
    let (outcome, _) = setup.run(&config, &mut runtime);
    assert_eq!(outcome, TranslationOutcome::Complete);
    assert_eq!(service.all_lines(), ["line 2"]);
    assert!(setup.cache().is_complete(30.0));
}

#[test]
fn a_complete_entry_needs_no_request() {
    let setup = Setup::new();
    let track = setup.srt(5, 4.0);
    let config = setup.config(TranslationSource::Track(&track), 30.0);
    let service = FakeService::echo();
    let mut runtime = FakeRuntime::new(&setup, &service);
    let _ = setup.run(&config, &mut runtime);
    assert_eq!(service.requests(), 1);
    let service = FakeService::echo();
    let mut runtime = FakeRuntime::new(&setup, &service);
    let (outcome, events) = setup.run(&config, &mut runtime);
    assert_eq!(
        (outcome, service.requests()),
        (TranslationOutcome::Complete, 0)
    );
    assert_eq!(events.last(), Some(&TranslationEvent::Progress(100)));
}

#[test]
fn the_entry_is_stamped_with_the_model_only_when_the_app_says_so() {
    let setup = Setup::new();
    let track = setup.srt(5, 4.0);
    let mut config = setup.config(TranslationSource::Track(&track), 30.0);
    config.stamp_model = None;
    let service = FakeService::echo();
    let mut runtime = FakeRuntime::new(&setup, &service);
    let _ = setup.run(&config, &mut runtime);
    let cache = setup.cache();
    assert_eq!((cache.locked_language(), cache.model()), (None, ""));
    assert_eq!(cache.cues().len(), 5);
}

#[test]
fn a_track_that_cannot_be_read_fails_the_run_before_any_request() {
    let setup = Setup::new();
    let missing = TrackSource::Srt(setup.dir.path().join("none.srt"));
    let service = FakeService::echo();
    let mut runtime = FakeRuntime::new(&setup, &service);
    let (outcome, _) = setup.run(
        &setup.config(TranslationSource::Track(&missing), 30.0),
        &mut runtime,
    );
    assert_eq!(
        outcome,
        TranslationOutcome::Failed(TranslationFailure::Source)
    );

    // A track inside the video needs ffmpeg.
    let embedded = TrackSource::Embedded { ff_index: 2 };
    let (outcome, _) = setup.run(
        &setup.config(TranslationSource::Track(&embedded), 30.0),
        &mut runtime,
    );
    assert_eq!(
        outcome,
        TranslationOutcome::Failed(TranslationFailure::MissingFfmpeg)
    );
    assert_eq!(service.requests(), 0);
}

#[test]
fn a_cache_key_or_folder_that_cannot_be_made_fails_the_run_as_unknown() {
    let setup = Setup::new();
    let track = setup.srt(5, 4.0);
    let service = FakeService::echo();
    let mut runtime = FakeRuntime::new(&setup, &service);
    std::fs::write(&setup.subtitles, b"a file").unwrap();
    let (outcome, events) = setup.run(
        &setup.config(TranslationSource::Track(&track), 30.0),
        &mut runtime,
    );
    assert_eq!(
        outcome,
        TranslationOutcome::Failed(TranslationFailure::Unknown)
    );
    assert!(events.is_empty());
    std::fs::remove_file(&setup.media).unwrap();
    let (outcome, _) = setup.run(
        &setup.config(TranslationSource::Track(&track), 30.0),
        &mut runtime,
    );
    assert_eq!(
        outcome,
        TranslationOutcome::Failed(TranslationFailure::Unknown)
    );
}

#[test]
fn a_server_that_does_not_start_fails_or_cancels_the_run_and_a_new_start_is_announced() {
    let setup = Setup::new();
    let track = setup.srt(5, 4.0);
    let config = setup.config(TranslationSource::Track(&track), 30.0);
    let service = FakeService::echo();
    let mut runtime = FakeRuntime::new(&setup, &service);
    runtime.starts.push_back(Err(StartFailure::Failed));
    let (outcome, _) = setup.run(&config, &mut runtime);
    assert_eq!(
        outcome,
        TranslationOutcome::Failed(TranslationFailure::Engine)
    );
    let mut runtime = FakeRuntime::new(&setup, &service);
    runtime.starts.push_back(Err(StartFailure::Cancelled));
    assert_eq!(
        setup.run(&config, &mut runtime).0,
        TranslationOutcome::Cancelled
    );
    assert_eq!(service.requests(), 0);

    // A start in the middle of the run says "translating" again (the app said "starting" meanwhile).
    let mut runtime = FakeRuntime::new(&setup, &service);
    runtime.starts.push_back(Ok(true));
    let (_, events) = setup.run(&config, &mut runtime);
    let phases = events
        .iter()
        .filter(|e| **e == TranslationEvent::Phase(TranslationPhase::Translating))
        .count();
    assert_eq!(phases, 2);
}

fn generated_entry(setup: &Setup, key: &str, upto: f64, complete: bool) {
    std::fs::create_dir_all(&setup.subtitles).unwrap();
    let mut cache = SubtitleCache::open(&setup.subtitles, key, &setup.media);
    let cues: Vec<Cue> = (0..(upto / 4.0) as usize)
        .map(|i| {
            Cue::new(
                i as f64 * 4.0 + 0.5,
                i as f64 * 4.0 + 2.0,
                format!("gen {i}"),
            )
        })
        .collect();
    cache.add_chunk((0.0, upto), cues).unwrap();
    if complete {
        cache.mark_complete().unwrap();
    }
}

#[test]
fn a_translation_that_caught_up_with_generation_that_stopped_ends_up_to() {
    let setup = Setup::new();
    generated_entry(&setup, "gen-key", 30.0, false);
    let config = setup.config(TranslationSource::Generated { key: "gen-key" }, 100.0);
    let service = FakeService::echo();
    let mut runtime = FakeRuntime::new(&setup, &service);
    let (outcome, events) = setup.run(&config, &mut runtime);
    assert_eq!(outcome, TranslationOutcome::UpTo);
    assert_eq!(service.requests(), 1);
    assert!(
        !events.contains(&TranslationEvent::Phase(TranslationPhase::Waiting)),
        "it did not wait for text that will not come"
    );
    assert!(!setup.cache().is_complete(100.0));
}

#[test]
fn a_translation_follows_running_generation_waits_and_lets_the_idle_server_go() {
    let setup = Setup::new();
    generated_entry(&setup, "gen-key", 30.0, false);
    let run = setup.feed.started();
    setup.feed.entry(run, "gen-key");
    let config = setup.config(TranslationSource::Generated { key: "gen-key" }, 100.0);
    let service = FakeService::echo();
    let mut runtime = FakeRuntime::new(&setup, &service);
    runtime.step = Duration::from_secs(40);
    runtime.stop_when_idle_stops = true;
    let (outcome, events) = setup.run(&config, &mut runtime);
    assert_eq!(
        outcome,
        TranslationOutcome::Cancelled,
        "the fake stops the run when the idle server is stopped"
    );
    assert_eq!(
        runtime.stopped_servers, 1,
        "the server went after a minute of waiting"
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| **e == TranslationEvent::Phase(TranslationPhase::Waiting))
            .count(),
        1
    );
    assert_eq!(service.requests(), 1);
}

#[test]
fn a_generation_that_finished_lets_the_translation_complete() {
    let setup = Setup::new();
    generated_entry(&setup, "gen-key", 40.0, true);
    let config = setup.config(TranslationSource::Generated { key: "gen-key" }, 40.0);
    let service = FakeService::echo();
    let mut runtime = FakeRuntime::new(&setup, &service);
    let (outcome, _) = setup.run(&config, &mut runtime);
    assert_eq!(outcome, TranslationOutcome::Complete);
    assert_eq!(setup.cache().cues().len(), 10);
}

#[test]
fn the_processor_check_times_ten_lines_against_the_limit() {
    let stop = AtomicBool::new(false);
    let slow = FakeService::new(|_, lines| {
        std::thread::sleep(Duration::from_millis(30));
        Ok(Some(lines.iter().map(|l| format!("T:{l}")).collect()))
    });
    assert!(matches!(
        run_cpu_calibration(&slow.client(), "Italian", 20.0, &stop),
        CalibrationRun::Measured(CalibrationOutcome::Passed(_))
    ));
    assert!(matches!(
        run_cpu_calibration(&slow.client(), "Italian", 0.001, &stop),
        CalibrationRun::Measured(CalibrationOutcome::TooSlow(_))
    ));
    assert_eq!(slow.asked.lock().unwrap()[0].len(), 10);
    let broken = FakeService::new(|_, _| Err(SpeechError::Timeout));
    assert_eq!(
        run_cpu_calibration(&broken.client(), "Italian", 20.0, &stop),
        CalibrationRun::Failed(SpeechError::Timeout)
    );
    stop.store(true, Ordering::SeqCst);
    assert_eq!(
        run_cpu_calibration(&broken.client(), "Italian", 20.0, &stop),
        CalibrationRun::Cancelled,
        "a stop wins over the failure it caused"
    );
}

#[test]
fn text_the_generation_redid_is_translated_again() {
    let setup = Setup::new();
    generated_entry(&setup, "gen-key", 30.0, false);
    let config = setup.config(TranslationSource::Generated { key: "gen-key" }, 100.0);
    // First, everything the generation has so far is translated.
    let service = FakeService::echo();
    let mut runtime = FakeRuntime::new(&setup, &service);
    assert_eq!(setup.run(&config, &mut runtime).0, TranslationOutcome::UpTo);
    assert!(
        setup
            .cache()
            .cues()
            .iter()
            .all(|c| c.text.starts_with("T:gen"))
    );
    // Then a generation settles the language: the first 12 s are transcribed again, differently.
    let run = setup.feed.started();
    setup.feed.entry(run, "gen-key");
    let again = FakeService::echo();
    let mut runtime = FakeRuntime::new(&setup, &again);
    let (began, started) = std::sync::mpsc::channel::<()>();
    let shared = &setup;
    let outcome = std::thread::scope(|scope| {
        scope.spawn(move || {
            // Only a translation that is already running can see the generation redo text.
            started.recv().unwrap();
            let setup = shared;
            let mut cache = SubtitleCache::open(&setup.subtitles, "gen-key", &setup.media);
            cache.remove_cues_in((0.0, 12.0));
            let fixed = vec![Cue::new(1.0, 2.0, "fixed".to_string())];
            cache.add_chunk((0.0, 12.0), fixed).unwrap();
            setup.feed.redone("gen-key", &[(0.0, 12.0)]);
            setup.feed.ended(run);
        });
        run_translation(&config, &mut runtime, |event| {
            if event == TranslationEvent::Phase(TranslationPhase::Translating) {
                let _ = began.send(());
            }
        })
    });
    assert_eq!(outcome, TranslationOutcome::UpTo);
    assert_eq!(again.all_lines(), vec!["fixed".to_string()]);
    let texts: Vec<String> = setup
        .cache()
        .cues()
        .iter()
        .map(|c| c.text.clone())
        .collect();
    assert!(texts.contains(&"T:fixed".to_string()));
    assert!(
        !texts.contains(&"T:gen 0".to_string()),
        "the stale line of the wrong recognition is gone"
    );
}

#[test]
fn a_line_a_rounded_time_puts_on_a_stretch_border_is_translated_once() {
    let setup = Setup::new();
    // The playback was mid-millisecond when the run began; the SRT keeps the time of a line to the
    // millisecond, so the line at the next border reads as starting just before it.
    let border = 62.250_4;
    std::fs::create_dir_all(&setup.subtitles).unwrap();
    let mut source = SubtitleCache::open(&setup.subtitles, "gen-key", &setup.media);
    let cues = vec![
        Cue::new(61.0, border, "before"),
        Cue::new(border, 65.0, "after"),
    ];
    source.add_chunk((0.0, 92.0), cues).unwrap();
    source.mark_complete().unwrap();
    // The first stretch of the translation ends at that border.
    setup
        .position
        .store((border - 30.0 + 2.0).to_bits(), Ordering::SeqCst);
    let config = setup.config(TranslationSource::Generated { key: "gen-key" }, 92.0);
    let service = FakeService::echo();
    let mut runtime = FakeRuntime::new(&setup, &service);
    assert_eq!(
        setup.run(&config, &mut runtime).0,
        TranslationOutcome::Complete
    );
    assert_eq!(
        service.all_lines(),
        vec!["before".to_string(), "after".to_string()]
    );
    let texts: Vec<String> = setup
        .cache()
        .cues()
        .iter()
        .map(|c| c.text.clone())
        .collect();
    assert_eq!(texts, vec!["T:before".to_string(), "T:after".to_string()]);
}

#[test]
fn a_sentence_that_crosses_two_stretches_is_whole_in_both() {
    let setup = Setup::new();
    let track = setup.track(&[
        Cue::new(1.0, 3.0, "One."),
        Cue::new(27.0, 29.5, "He had the sea"),
        Cue::new(30.5, 33.0, "and the birds."),
        Cue::new(34.0, 36.0, "Two."),
    ]);
    let config = setup.config(TranslationSource::Track(&track), 60.0);
    let service = FakeService::echo();
    let mut runtime = FakeRuntime::new(&setup, &service);
    let (outcome, _) = setup.run(&config, &mut runtime);
    assert_eq!(outcome, TranslationOutcome::Complete);
    assert_eq!(
        service.all_lines(),
        [
            "One.",
            "He had the sea and the birds.",
            "He had the sea and the birds.",
            "Two."
        ]
    );
    let texts: Vec<String> = setup
        .cache()
        .cues()
        .iter()
        .map(|c| c.text.clone())
        .collect();
    assert_eq!(
        texts,
        ["T:One.", "T:He had the sea", "and the birds.", "T:Two."]
    );
}

#[test]
fn a_sentence_still_being_generated_waits_for_its_rest() {
    let setup = Setup::new();
    std::fs::create_dir_all(&setup.subtitles).unwrap();
    let add = |range: (f64, f64), cues: Vec<Cue>| {
        SubtitleCache::open(&setup.subtitles, "gen-key", &setup.media)
            .add_chunk(range, cues)
            .unwrap();
    };
    add(
        (0.0, 30.0),
        vec![
            Cue::new(1.0, 3.0, "One."),
            Cue::new(27.0, 30.0, "He had the sea"),
        ],
    );
    let run = setup.feed.started();
    setup.feed.entry(run, "gen-key");
    let config = setup.config(TranslationSource::Generated { key: "gen-key" }, 60.0);
    let service = FakeService::echo();
    let mut runtime = FakeRuntime::new(&setup, &service);
    let mut told = false;
    let outcome = run_translation(&config, &mut runtime, |e| {
        if e == TranslationEvent::Phase(TranslationPhase::Waiting) && !told {
            told = true;
            add(
                (30.0, 60.0),
                vec![
                    Cue::new(30.0, 33.0, "and the birds."),
                    // Open where the generation stops: nothing more will come for it.
                    Cue::new(57.0, 60.0, "Then"),
                ],
            );
            setup.feed.grew();
            setup.feed.ended(run);
        }
    });
    assert!(told, "it waited");
    assert_eq!(outcome, TranslationOutcome::Complete);
    assert_eq!(
        service.all_lines(),
        ["One.", "He had the sea and the birds.", "Then"]
    );
}

#[test]
fn a_sentence_left_open_is_translated_as_it_is_when_the_generation_stops() {
    let setup = Setup::new();
    std::fs::create_dir_all(&setup.subtitles).unwrap();
    SubtitleCache::open(&setup.subtitles, "gen-key", &setup.media)
        .add_chunk(
            (0.0, 30.0),
            vec![
                Cue::new(1.0, 3.0, "One."),
                Cue::new(27.0, 30.0, "He had the sea"),
            ],
        )
        .unwrap();
    let run = setup.feed.started();
    setup.feed.entry(run, "gen-key");
    let config = setup.config(TranslationSource::Generated { key: "gen-key" }, 60.0);
    let service = FakeService::echo();
    let mut runtime = FakeRuntime::new(&setup, &service);
    let outcome = run_translation(&config, &mut runtime, |e| {
        if e == TranslationEvent::Phase(TranslationPhase::Waiting) {
            assert_eq!(service.all_lines(), ["One."]);
            setup.feed.ended(run);
        }
    });
    assert_eq!(outcome, TranslationOutcome::UpTo);
    assert_eq!(service.all_lines(), ["One.", "He had the sea"]);
}
