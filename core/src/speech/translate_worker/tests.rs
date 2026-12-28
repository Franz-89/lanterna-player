//! Whole runs over a fake application (see [`super::super::platform::fake`]), and the two steps that
//! delete a model.

use std::time::Instant;

use super::*;
use crate::common::download::FetchError;
use crate::common::test_folder::Last;
use crate::speech::catalog::{
    HY_MT3_ACCURATE, HY_MT3_LIGHT, LEGACY_TRANSLATION_FILES, LLAMA_SERVER, UNPINNED_SIZE,
};
use crate::speech::model_policy::{CpuReason, GIB, Gpu};
use crate::speech::platform::fake::{Behaviour, Fake, Reply, hardware};
use crate::speech::runtime::Resolution;
use crate::speech::source::TrackSource;
use crate::speech::translate::TranslateFail;
use crate::speech::{Cue, SubtitleCache, cache_key_for_file};
use crate::subtitles::caller;

const TWO_LINES: &str =
    "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n2\n00:00:40,000 --> 00:00:41,000\nBye\n\n";

fn chat(content: &str, finish: &str) -> Reply {
    let answer = serde_json::json!({
        "choices": [{"message": {"content": content}, "finish_reason": finish}]
    });
    Reply::Json(200, answer.to_string())
}

/// Translates the lines the tests use.
fn italian(request: &str) -> Reply {
    let known = [
        ("1. Hello", "1. Ciao"),
        ("1. Bye", "1. Addio"),
        ("1. Again", "1. Ancora"),
    ];
    match known.iter().find(|(line, _)| request.contains(line)) {
        Some((_, translated)) => chat(translated, "stop"),
        None => chat(&ten_lines(), "stop"),
    }
}

/// The answer to the processor check.
fn ten_lines() -> String {
    (1..=10)
        .map(|i| format!("{i}. Riga {i}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn config(fake: &Fake, source: Source, duration: f64) -> Config<Fake> {
    Config {
        session: 5,
        silent: false,
        setup_only: false,
        choice: TranslationChoice::Auto,
        cpu_check: None,
        force_calibration: false,
        media: fake.film(),
        duration,
        ffmpeg: "no-ffmpeg".into(),
        dirs: fake.dirs(),
        source,
        source_tag: "t".into(),
        target: "it".into(),
        target_name: "Italian".into(),
        position: Arc::default(),
        handle: Handle::new(),
        feed: Arc::default(),
        caller: caller(false),
    }
}

/// A subtitle file with `text`.
fn track(fake: &Fake, text: &str) -> Source {
    let srt = fake.dir.path().join("a.srt");
    std::fs::write(&srt, text).unwrap();
    Source::Track(TrackSource::Srt(srt))
}

/// Runs to the end on this thread, checks that no server is left, and gives the outcome.
fn end_of(fake: &Fake, cfg: &Config<Fake>) -> TOutcome {
    let run = Run {
        platform: fake,
        cfg,
    };
    let outcome = run.to_end();
    assert!(!cfg.handle.slot.is_running(), "the server is stopped");
    outcome
}

/// A run of one minute that translates [`TWO_LINES`].
fn outcome_of(fake: &Fake) -> TOutcome {
    end_of(fake, &config(fake, track(fake, TWO_LINES), 60.0))
}

fn phases(fake: &Fake) -> Vec<TPhase> {
    fake.translate_events()
        .into_iter()
        .filter_map(|e| match e {
            TranslateEvent::Phase { phase, .. } => Some(phase),
            _ => None,
        })
        .collect()
}

fn changes(fake: &Fake) -> usize {
    fake.translate_events()
        .iter()
        .filter(|e| **e == TranslateEvent::ModelsChanged)
        .count()
}

fn saved(cfg: &Config<Fake>) -> SubtitleCache {
    let tag = crate::speech::cache::translation_cache_tag(&cfg.target, &cfg.source_tag);
    let key = cache_key_for_file(&cfg.media, 0, &tag).unwrap();
    SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media)
}

fn texts(cache: &SubtitleCache) -> Vec<String> {
    cache.cues().iter().map(|c| c.text.clone()).collect()
}

fn wait_for_the_end(fake: &Fake) -> TOutcome {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(TranslateEvent::Finished {
            session: 5,
            outcome,
        }) = fake.translate_events().last()
        {
            return *outcome;
        }
        assert!(Instant::now() < deadline, "{:?}", fake.events());
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_run_asks_downloads_translates_and_is_complete_the_next_time_without_an_engine() {
    let mut fake = Fake::new(italian);
    fake.engine = Resolution::Download(&LLAMA_SERVER);
    let platform = Last(Arc::new(fake));
    let source = track(&platform, TWO_LINES);
    let cfg = config(&platform, source.clone(), 60.0);
    let handle = cfg.handle.clone();
    spawn(Arc::clone(&platform), cfg).unwrap();
    assert_eq!(wait_for_the_end(&platform), TOutcome::Complete);
    assert!(!handle.slot.is_running());
    assert_eq!(
        phases(&platform),
        [
            TPhase::Preparing,
            TPhase::Downloading,
            TPhase::Translating,
            TPhase::Starting,
            TPhase::Translating,
        ]
    );
    // A good card takes the accurate model, and the entry says which model made it.
    assert_eq!(platform.fetched(), [LLAMA_SERVER.id, HY_MT3_ACCURATE.id]);
    assert_eq!(changes(&platform), 2, "one for each part, as it arrives");
    let questions = platform.questions();
    assert_eq!(questions.len(), 1);
    assert!(questions[0].translation && questions[0].kind == AskKind::Download);
    let launches = platform.launches();
    let [launch] = launches.as_slice() else {
        panic!("{launches:?}");
    };
    assert_eq!(launch.device.as_deref(), Some("2"));
    assert_eq!(launch.value("--api-key").map(str::len), Some(32));
    assert_eq!(launch.value("-ngl"), Some("99"));
    let cfg = config(&platform, source, 60.0);
    let cache = saved(&cfg);
    assert_eq!(texts(&cache), ["Ciao", "Addio"]);
    assert!(cache.is_complete(60.0));
    assert_eq!(cache.model(), TranslationModel::Accurate.id());

    // Everything is done: no engine, no model and no question are needed any more.
    let mut again = Fake::new(|_| Reply::Crash);
    again.engine = Resolution::Unavailable;
    again.hardware = hardware(Gpu::None, 0);
    assert_eq!(end_of(&again, &cfg), TOutcome::Complete);
    assert!(again.questions().is_empty() && again.launches().is_empty());
    let events = again.translate_events();
    let session = 5;
    assert_eq!(
        events[1..],
        [
            TranslateEvent::Progress {
                session,
                percent: 100
            },
            TranslateEvent::Covered {
                session,
                ranges: vec![(0.0, 60.0)]
            },
            TranslateEvent::Track {
                session,
                srt: cache.srt_path().to_path_buf()
            },
        ]
    );
}

#[test]
fn a_complete_saved_translation_is_copied_next_to_the_video_when_the_setting_asks() {
    let fake = Fake::new(italian);
    let mut cfg = config(&fake, track(&fake, TWO_LINES), 60.0);
    let copies = || {
        let found = std::fs::read_dir(fake.dir.path()).unwrap().flatten();
        found
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("film.") && name.ends_with(".srt"))
            .collect::<Vec<_>>()
    };
    assert_eq!(end_of(&fake, &cfg), TOutcome::Complete);
    assert!(copies().is_empty(), "the setting was off");
    // Served from the saved entry, more than once: one copy.
    cfg.caller = caller(true);
    for _ in 0..2 {
        assert_eq!(end_of(&fake, &cfg), TOutcome::Complete);
        assert_eq!(copies(), ["film.it.srt"]);
    }
    assert_eq!(fake.launches().len(), 1, "nothing was translated again");
    let copy = std::fs::read(fake.dir.path().join("film.it.srt")).unwrap();
    assert_eq!(copy, std::fs::read(saved(&cfg).srt_path()).unwrap());
}

#[test]
fn a_computer_that_cannot_translate_says_why_unless_the_run_is_silent() {
    let weak = || {
        let mut weak = (*hardware(Gpu::None, 0)).clone();
        weak.cpu.avx2 = false;
        Arc::new(weak)
    };
    for silent in [false, true] {
        let mut fake = Fake::new(italian);
        fake.hardware = weak();
        let mut cfg = config(&fake, track(&fake, TWO_LINES), 60.0);
        cfg.silent = silent;
        assert_eq!(end_of(&fake, &cfg), TOutcome::Declined);
        let mut fake = Fake::new(italian);
        fake.engine = Resolution::Unavailable;
        let mut cfg = config(&fake, track(&fake, TWO_LINES), 60.0);
        cfg.silent = silent;
        assert_eq!(end_of(&fake, &cfg), TOutcome::Declined);
        assert_eq!(fake.questions().len(), usize::from(!silent));
    }
    let mut fake = Fake::new(italian);
    fake.hardware = weak();
    assert_eq!(outcome_of(&fake), TOutcome::Declined);
    let questions = fake.questions();
    assert!(questions[0].kind == AskKind::Ok && questions[0].text.contains("NoAvx2"));
    // Little free memory right now is not a refusal of the user, and says so to nobody but them.
    let mut fake = Fake::new(italian);
    fake.hardware = hardware(Gpu::None, 0);
    fake.ram = GIB;
    assert_eq!(outcome_of(&fake), TOutcome::NotReady);
    for why in [
        Why::TooSlow,
        Why::NeedsGpu { gib_needed: 7.5 },
        Why::Cpu(CpuReason::NoAvx2),
    ] {
        assert_eq!(unavailable_outcome(why), TOutcome::Declined);
    }
}

#[test]
fn a_silent_run_that_finds_a_part_missing_is_not_ready_and_asks_nothing() {
    let fake = Fake::new(italian);
    let mut cfg = config(&fake, track(&fake, TWO_LINES), 60.0);
    cfg.silent = true;
    assert_eq!(end_of(&fake, &cfg), TOutcome::NotReady);
    assert!(fake.questions().is_empty() && fake.fetched().is_empty());
}

#[test]
fn an_engine_that_is_not_published_is_no_engine() {
    let unpublished: &'static Component = Box::leak(Box::new(Component {
        size: UNPINNED_SIZE,
        ..LLAMA_SERVER
    }));
    let mut fake = Fake::new(italian);
    fake.engine = Resolution::Download(unpublished);
    assert_eq!(outcome_of(&fake), TOutcome::Declined);
    assert!(fake.questions()[0].text.contains("NoTranslationEngine"));
}

#[test]
fn a_no_ends_the_run_without_a_byte_and_a_stop_wins_over_it() {
    let mut fake = Fake::new(italian);
    fake.answer = Some(false);
    assert_eq!(outcome_of(&fake), TOutcome::Declined);
    assert!(fake.fetched().is_empty());
    let mut fake = Fake::new(italian);
    fake.answer = None;
    let cfg = config(&fake, track(&fake, TWO_LINES), 60.0);
    let handle = cfg.handle.clone();
    let stopper = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        handle.cancel();
    });
    assert_eq!(end_of(&fake, &cfg), TOutcome::Cancelled);
    stopper.join().unwrap();
}

#[test]
fn a_stop_ends_the_run_in_every_phase() {
    for phase in [
        TPhase::Preparing,
        TPhase::Downloading,
        TPhase::Translating,
        TPhase::Starting,
    ] {
        let mut fake = Fake::new(italian);
        let cfg = config(&fake, track(&fake, TWO_LINES), 60.0);
        fake.stop_at(&cfg.handle, move |event| {
            matches!(event, SpeechEvent::Translate(TranslateEvent::Phase { phase: p, .. }) if *p == phase)
        });
        assert_eq!(end_of(&fake, &cfg), TOutcome::Cancelled, "{phase:?}");
        assert!(fake.launches().is_empty(), "{phase:?}");
        assert!(saved(&cfg).cues().is_empty(), "{phase:?}");
    }
    // While the text to translate is waited for.
    let mut fake = Fake::new(italian);
    let cfg = config(&fake, Source::Generated { key: "g".into() }, 100.0);
    generated(&cfg, "g");
    let run = cfg.feed.started();
    cfg.feed.entry(run, "g");
    fake.stop_at(&cfg.handle, |event| {
        let waiting = TranslateEvent::Phase {
            session: 5,
            phase: TPhase::Waiting,
        };
        *event == SpeechEvent::Translate(waiting)
    });
    assert_eq!(end_of(&fake, &cfg), TOutcome::Cancelled);
}

#[test]
fn a_stop_ends_a_run_that_waits_for_its_server() {
    for loads in [true, false] {
        let mut fake = Fake::new(|_| Reply::Hang);
        if loads {
            fake.server = Box::new(|_| Behaviour::Loads);
        }
        let cfg = config(&fake, track(&fake, TWO_LINES), 60.0);
        let handle = cfg.handle.clone();
        let stopper = std::thread::spawn(move || {
            while !handle.slot.is_running() {
                std::thread::sleep(Duration::from_millis(5));
            }
            std::thread::sleep(Duration::from_millis(600));
            handle.cancel();
            Instant::now()
        });
        assert_eq!(end_of(&fake, &cfg), TOutcome::Cancelled, "loads {loads}");
        let took = stopper.join().unwrap().elapsed();
        assert!(took < Duration::from_secs(10), "{took:?}");
        assert_eq!(fake.launches().len(), 1);
    }
}

#[test]
fn a_failed_download_ends_the_run_with_its_reason() {
    for (error, fail) in [
        (FetchError::Network("gone".into()), Fail::Network),
        (FetchError::Disk("full".into()), Fail::Disk),
        (FetchError::Corrupt, Fail::Corrupt),
    ] {
        let mut fake = Fake::new(italian);
        fake.fetch_result = Box::new(move |_| Err(error.clone()));
        let failed = TOutcome::Failed(TFail::Download(fail));
        assert_eq!(outcome_of(&fake), failed);
        assert!(fake.launches().is_empty() && changes(&fake) == 0);
    }
    // The engine arrived, the model did not: the window hears about the engine.
    let mut fake = Fake::new(italian);
    fake.engine = Resolution::Download(&LLAMA_SERVER);
    fake.fetch_result = Box::new(|c| match c.id == LLAMA_SERVER.id {
        true => Ok(()),
        false => Err(FetchError::Network("gone".into())),
    });
    let failed = TOutcome::Failed(TFail::Download(Fail::Network));
    assert_eq!((outcome_of(&fake), changes(&fake)), (failed, 1));
    let mut fake = Fake::new(italian);
    fake.engine = Resolution::Download(&LLAMA_SERVER);
    fake.unpack_result = Err("tar failed".into());
    let failed = TOutcome::Failed(TFail::Download(Fail::Extract));
    assert_eq!((outcome_of(&fake), changes(&fake)), (failed, 0));
}

#[test]
fn a_server_that_does_not_start_ends_the_run() {
    for quits in [true, false] {
        let mut fake = Fake::new(italian);
        fake.server = Box::new(move |_| match quits {
            true => Behaviour::Quits,
            false => Behaviour::CannotStart,
        });
        let failed = TOutcome::Failed(TFail::Engine);
        assert_eq!(outcome_of(&fake), failed, "quits {quits}");
        assert_eq!(fake.launches().len(), 1, "quits {quits}");
    }
}

#[test]
fn a_server_that_dies_is_started_again_with_a_new_key() {
    let mut requests = 0;
    let fake = Fake::new(move |request| {
        requests += 1;
        match requests {
            1 => Reply::Crash,
            _ => italian(request),
        }
    });
    let cfg = config(&fake, track(&fake, TWO_LINES), 60.0);
    assert_eq!(end_of(&fake, &cfg), TOutcome::Complete);
    assert_eq!(texts(&saved(&cfg)), ["Ciao", "Addio"]);
    let launches = fake.launches();
    assert_eq!(launches.len(), 2);
    assert_ne!(
        launches[0].value("--api-key"),
        launches[1].value("--api-key")
    );
}

#[test]
fn a_refusal_of_the_server_ends_the_run_at_the_first_answer() {
    for code in [401, 404] {
        let requests = Arc::new(AtomicU64::new(0));
        let counted = Arc::clone(&requests);
        let fake = Fake::new(move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
            Reply::Json(code, "{}".into())
        });
        let failed = TOutcome::Failed(TFail::Service(TranslateFail::Server(code)));
        assert_eq!(outcome_of(&fake), failed);
        assert_eq!(requests.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn a_panic_ends_the_run_like_a_failure() {
    let mut fake = Fake::new(italian);
    fake.on_event = Box::new(|event| {
        if matches!(event, SpeechEvent::Translate(TranslateEvent::Track { .. })) {
            panic!("a fault while the server runs");
        }
    });
    let platform = Last(Arc::new(fake));
    let cfg = config(&platform, track(&platform, TWO_LINES), 60.0);
    let handle = cfg.handle.clone();
    spawn(Arc::clone(&platform), cfg).unwrap();
    let failed = TOutcome::Failed(TFail::Unknown);
    assert_eq!(wait_for_the_end(&platform), failed);
    assert!(!handle.slot.is_running());
}

#[test]
fn a_run_stopped_because_the_file_changed_writes_nothing_more() {
    let fake = Fake::new(italian);
    let cfg = config(&fake, track(&fake, TWO_LINES), 60.0);
    // The answer arrives after the file changed.
    let stop = cfg.handle.clone();
    *fake.on_request.lock().unwrap() = Box::new(move |request| {
        stop.cancel();
        italian(request)
    });
    assert_eq!(end_of(&fake, &cfg), TOutcome::Cancelled);
    assert!(saved(&cfg).cues().is_empty());
    // The subtitle that is gone, and the film that is gone.
    let fake = Fake::new(italian);
    let gone = Source::Track(TrackSource::Srt(fake.dir.path().join("gone.srt")));
    let failed = TOutcome::Failed(TFail::Source);
    assert_eq!(end_of(&fake, &config(&fake, gone, 60.0)), failed);
    let mut cfg = config(&fake, track(&fake, TWO_LINES), 60.0);
    cfg.media = fake.dir.path().join("gone.mkv");
    let failed = TOutcome::Failed(TFail::Unknown);
    assert_eq!(end_of(&fake, &cfg), failed);
}

/// A generated entry with the lines of `0..60` s of a 100 s file.
fn generated(cfg: &Config<Fake>, key: &str) {
    std::fs::create_dir_all(&cfg.dirs.subtitles).unwrap();
    let mut entry = SubtitleCache::open(&cfg.dirs.subtitles, key, &cfg.media);
    let lines = vec![Cue::new(1.0, 2.0, "Hello"), Cue::new(50.0, 51.0, "Bye")];
    entry.add_chunk((0.0, 60.0), lines).unwrap();
}

#[test]
fn a_translation_that_caught_up_with_a_stopped_generation_ends() {
    let fake = Fake::new(italian);
    let cfg = config(&fake, Source::Generated { key: "g".into() }, 100.0);
    generated(&cfg, "g");
    assert_eq!(end_of(&fake, &cfg), TOutcome::UpTo);
    let cache = saved(&cfg);
    assert_eq!(texts(&cache), ["Ciao", "Addio"]);
    assert_eq!(cache.covered(), [(0.0, 60.0)]);
    assert!(!cache.is_complete(100.0), "more text may come");
}

#[test]
fn a_translation_follows_a_running_generation_and_goes_on_when_it_grows() {
    let fake = Fake::new(italian);
    let cfg = config(&fake, Source::Generated { key: "g".into() }, 100.0);
    generated(&cfg, "g");
    let run = cfg.feed.started();
    cfg.feed.entry(run, "g");
    let (feed, subtitles, media) = (
        Arc::clone(&cfg.feed),
        cfg.dirs.subtitles.clone(),
        cfg.media.clone(),
    );
    let more = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(600));
        let mut entry = SubtitleCache::open(&subtitles, "g", &media);
        let lines = vec![Cue::new(70.0, 71.0, "Again")];
        entry.add_chunk((60.0, 100.0), lines).unwrap();
        entry.mark_complete().unwrap();
        feed.grew();
        feed.ended(run);
    });
    assert_eq!(end_of(&fake, &cfg), TOutcome::Complete);
    more.join().unwrap();
    assert_eq!(texts(&saved(&cfg)), ["Ciao", "Addio", "Ancora"]);
}

#[test]
fn a_line_the_model_cannot_give_back_stays_open_for_a_later_run() {
    let fake = Fake::new(|_| chat("5. wrong number", "stop"));
    let one_line = "1\n00:00:01,000 --> 00:00:03,000\nHello\n\n";
    let cfg = config(&fake, track(&fake, one_line), 30.0);
    assert_eq!(end_of(&fake, &cfg), TOutcome::UpTo);
    let cache = saved(&cfg);
    assert_eq!(texts(&cache), ["Hello"], "shown untranslated");
    assert_eq!(cache.covered(), [(0.0, 1.0), (3.0, 30.0)]);
    *fake.on_request.lock().unwrap() = Box::new(italian);
    assert_eq!(end_of(&fake, &cfg), TOutcome::Complete);
    let cache = saved(&cfg);
    assert!(texts(&cache) == ["Ciao"] && cache.is_complete(30.0));
}

// The processor check.

/// A computer that translates on its processor, with the model on the disk.
fn on_the_processor(reply: impl FnMut(&str) -> Reply + Send + 'static) -> Fake {
    let mut fake = Fake::new(reply);
    fake.hardware = hardware(Gpu::Integrated, 4);
    fake
}

/// Goes on from the point where everything is installed, with a processor check of `limit`.
fn finish(fake: &Fake, cfg: &Config<Fake>, limit: Limit) -> TOutcome {
    let run = Run {
        platform: fake,
        cfg,
    };
    let mut server = Server {
        run: &run,
        exe: Path::new("llama-server"),
        hardware: &fake.hardware,
        plan: Plan {
            model: TranslationModel::Light,
            placement: Placement::Cpu,
        },
        running: None,
    };
    run.finish(&mut server, CpuState::Untested, limit)
}

const REAL: Limit = Limit {
    secs: 20.0,
    faked: false,
};

fn verdicts(fake: &Fake) -> Vec<(Option<CpuCheck>, bool)> {
    fake.translate_events()
        .into_iter()
        .filter_map(|e| match e {
            TranslateEvent::Calibrated { check, persist, .. } => Some((check, persist)),
            _ => None,
        })
        .collect()
}

#[test]
fn an_unknown_processor_is_checked_first_and_the_translation_keeps_its_server() {
    let fake = on_the_processor(italian);
    let cfg = config(&fake, track(&fake, TWO_LINES), 60.0);
    assert_eq!(end_of(&fake, &cfg), TOutcome::Complete);
    assert_eq!(fake.fetched(), [HY_MT3_LIGHT.id]);
    let launches = fake.launches();
    let [launch] = launches.as_slice() else {
        panic!("{launches:?}");
    };
    assert_eq!(launch.value("-ngl"), Some("0"));
    assert_eq!((launch.value("-t"), &launch.device), (Some("4"), &None));
    let found = verdicts(&fake);
    let [(Some(check), true)] = found.as_slice() else {
        panic!("{found:?}");
    };
    assert_eq!((check.cpu.as_str(), check.limit), ("Test CPU", 20.0));
    assert_eq!(check.model, TranslationModel::Light.id());
    assert_eq!(saved(&cfg).model(), TranslationModel::Light.id());
    // A verdict that was saved is not measured again, unless that is what is asked.
    for (force, checks) in [(false, 0), (true, 1)] {
        let again = on_the_processor(italian);
        let mut cfg = config(&again, track(&again, TWO_LINES), 60.0);
        cfg.cpu_check = Some(check.clone());
        cfg.force_calibration = force;
        assert_eq!(end_of(&again, &cfg), TOutcome::Complete);
        assert_eq!(verdicts(&again).len(), checks);
    }
}

#[test]
fn a_setup_ends_before_reading_any_subtitle() {
    let fake = Fake::new(italian);
    let mut cfg = config(&fake, Source::Generated { key: String::new() }, 0.0);
    cfg.setup_only = true;
    cfg.media = PathBuf::new();
    assert_eq!(end_of(&fake, &cfg), TOutcome::Complete);
    assert_eq!(fake.fetched(), [HY_MT3_ACCURATE.id]);
    assert!(fake.launches().is_empty());
}

#[test]
fn a_verdict_needs_ten_lines_from_a_complete_answer() {
    // The server stopped at its token limit; an empty line that prose would fill in.
    let filled = ten_lines().replace("5. Riga 5", "5.\nsome prose");
    for (content, finish_reason) in [(ten_lines(), "length"), (filled, "stop")] {
        let fake = on_the_processor(move |_| chat(&content, finish_reason));
        let cfg = config(&fake, track(&fake, TWO_LINES), 60.0);
        let outcome = finish(&fake, &cfg, REAL);
        assert!(
            matches!(outcome, TOutcome::Failed(TFail::Service(_))),
            "{outcome:?}"
        );
        assert!(verdicts(&fake).is_empty());
        cfg.handle.cancel();
    }
    // Stopped during the check, or a server that does not start for it: no verdict either.
    let fake = on_the_processor(|_| Reply::Hang);
    let cfg = config(&fake, track(&fake, TWO_LINES), 60.0);
    let stop = cfg.handle.clone();
    *fake.on_request.lock().unwrap() = Box::new(move |request| {
        stop.cancel();
        italian(request)
    });
    assert_eq!(finish(&fake, &cfg, REAL), TOutcome::Cancelled);
    let mut fake = on_the_processor(italian);
    fake.server = Box::new(|_| Behaviour::Quits);
    let cfg = config(&fake, track(&fake, TWO_LINES), 60.0);
    let failed = TOutcome::Failed(TFail::Engine);
    assert_eq!(finish(&fake, &cfg, REAL), failed);
    assert!(verdicts(&fake).is_empty());
}

#[test]
fn a_verdict_under_a_faked_limit_is_not_for_the_settings() {
    let fake = on_the_processor(italian);
    let mut cfg = config(&fake, track(&fake, TWO_LINES), 60.0);
    cfg.setup_only = true;
    let limit = Limit {
        faked: true,
        ..REAL
    };
    assert_eq!(finish(&fake, &cfg, limit), TOutcome::Complete);
    assert!(matches!(verdicts(&fake).as_slice(), [(Some(_), false)]));
    cfg.handle.cancel();
}

#[test]
fn a_too_slow_processor_ends_the_run_and_only_a_yes_deletes_the_model() {
    // A limit nobody can meet.
    let limit = Limit { secs: 1e-9, ..REAL };
    for (answer, silent, kept) in [
        (true, false, false),
        (false, false, true),
        (true, true, true),
    ] {
        let mut fake = on_the_processor(italian);
        fake.answer = Some(answer);
        let mut cfg = config(&fake, track(&fake, TWO_LINES), 60.0);
        cfg.silent = silent;
        let model = HY_MT3_LIGHT.main_file(&cfg.dirs.models);
        std::fs::create_dir_all(model.parent().unwrap()).unwrap();
        std::fs::write(&model, b"model").unwrap();
        assert_eq!(finish(&fake, &cfg, limit), TOutcome::TooSlow);
        assert_eq!(model.exists(), kept, "answer {answer}, silent {silent}");
        assert_eq!(changes(&fake), usize::from(!kept));
        assert_eq!(fake.questions().len(), usize::from(!silent));
        let found = verdicts(&fake);
        assert!(matches!(found.as_slice(), [(Some(c), true)] if c.secs > c.limit));
        cfg.handle.cancel();
    }
}

// The two steps that delete a model.

#[test]
fn a_model_is_deleted_only_after_the_server_has_stopped_and_never_by_a_stopped_run() {
    use std::sync::atomic::AtomicBool;

    /// Notes whether the model was still there when the server went.
    struct Watching(PathBuf, Arc<AtomicBool>);
    impl ManagedChild for Watching {
        const WAITS_FOR_EXIT: bool = false;
        fn exited(&mut self) -> bool {
            false
        }
        fn kill(self) {}
    }
    impl Drop for Watching {
        fn drop(&mut self) {
            self.1.store(self.0.exists(), Ordering::SeqCst);
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("m.gguf");
    std::fs::write(&file, b"x").unwrap();
    let (stop, seen) = (AtomicBool::new(false), Arc::new(AtomicBool::new(false)));
    let slot = ServerSlot::default();
    slot.set(Watching(file.clone(), Arc::clone(&seen)));
    assert!(delete_model_after_stopping_server(&slot, &stop, &file));
    assert!(!file.exists() && !slot.is_running());
    assert!(seen.load(Ordering::SeqCst), "the server went first");
    assert!(
        delete_model_after_stopping_server(&slot, &stop, &file),
        "a file that is gone is gone"
    );
    std::fs::write(&file, b"x").unwrap();
    stop.store(true, Ordering::SeqCst);
    assert!(!delete_model_after_stopping_server(&slot, &stop, &file));
    assert!(file.exists());
}

fn old_model(root: &Path) -> PathBuf {
    let old = root.join("translation").join(LEGACY_TRANSLATION_FILES[0]);
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::write(&old, b"old").unwrap();
    old
}

#[test]
fn the_old_model_goes_only_after_the_new_one_is_verified() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let old = old_model(root);
    let new = HY_MT3_LIGHT.main_file(root);
    let stop = AtomicBool::new(false);
    let clean = |downloaded| cleanup_legacy_if_verified(root, &HY_MT3_LIGHT, downloaded, &stop);
    assert_eq!(clean(true), 0, "the new model is not there");
    // A file that is there but is not the pinned one never counts as verified.
    std::fs::create_dir_all(new.parent().unwrap()).unwrap();
    std::fs::write(&new, b"not the model").unwrap();
    assert_eq!(clean(false), 0);
    // Just downloaded (and so verified by the download), but the run was stopped meanwhile.
    stop.store(true, Ordering::SeqCst);
    assert_eq!(clean(true), 0);
    assert!(old.exists());
    stop.store(false, Ordering::SeqCst);
    assert_eq!(clean(true), 3);
    assert!(!old.exists() && new.exists());
}

#[test]
fn a_run_deletes_the_old_model_after_its_download_and_keeps_it_when_that_fails() {
    for (result, kept) in [(Err(FetchError::Corrupt), true), (Ok(()), false)] {
        let mut fake = Fake::new(italian);
        fake.fetch_result = Box::new(move |_| result.clone());
        let old = old_model(&fake.dirs().models);
        outcome_of(&fake);
        assert_eq!(old.exists(), kept);
        assert_eq!(changes(&fake), if kept { 0 } else { 2 });
    }
}

#[test]
fn a_card_that_cannot_be_listed_at_first_is_waited_for() {
    let mut fake = Fake::new(italian);
    // Without the card there is nothing to translate with here.
    fake.ram = 0;
    fake.unlisted = 4.into();
    assert_eq!(outcome_of(&fake), TOutcome::Complete);
}
