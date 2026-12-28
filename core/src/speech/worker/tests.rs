//! Whole runs over a fake application (see [`super::super::platform::fake`]).

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use super::*;
use crate::common::download::FetchError;
use crate::common::test_folder::Last;
use crate::speech::catalog::{
    Component, UNPINNED_SIZE, WHISPER_RUNTIME, WHISPER_SMALL, WHISPER_TURBO,
};
use crate::speech::install::Part;
use crate::speech::platform::fake::{Behaviour, Fake, Reply, hardware};
use crate::speech::request::{Completed, OnComplete};
use crate::speech::runtime::{Engine, Resolution};
use crate::speech::{Cue, SubtitleCache, cache_key_for_file};

fn heard(_: &str) -> Reply {
    let segment = r#"{"start":1.0,"end":2.0,"text":"Hello there, how are you?"}"#;
    Reply::Json(
        200,
        format!(r#"{{"language":"en","segments":[{segment}]}}"#),
    )
}

/// What the tests of the runs ask with: the words and the completion step of the film subtitles.
fn caller() -> Caller {
    crate::subtitles::caller(false)
}

/// What a caller is told: the entry, the video and the language.
type Told = (PathBuf, PathBuf, Option<String>);

fn config(fake: &Fake, handle: &Handle<<Fake as Platform>::Server>, duration: f64) -> Config<Fake> {
    let feed = Arc::new(Feed::default());
    Config {
        session: 5,
        media: fake.film(),
        duration,
        audio_index: 0,
        ffmpeg: fake.dir.path().join("ffmpeg"),
        dirs: fake.dirs(),
        choice: ModelChoice::Auto,
        turbo_rtf: None,
        language: None,
        max_line: None,
        variant: None,
        position: Arc::default(),
        handle: handle.clone(),
        feed_run: feed.started(),
        feed,
        caller: caller(),
    }
}

/// Runs to the end on this thread, checks what every end must leave behind (no server, the feed
/// told), and gives the outcome.
fn end_of(fake: &Fake, cfg: &Config<Fake>) -> Outcome {
    let outcome = run_to_end(fake, cfg);
    assert!(!cfg.handle.slot.is_running(), "the server is stopped");
    assert!(!cfg.feed.active_for("any"), "the feed knows it is over");
    outcome
}

/// A run of one minute with a new handle.
fn outcome_of(fake: &Fake) -> Outcome {
    end_of(fake, &config(fake, &Handle::new(), 60.0))
}

fn phases(fake: &Fake) -> Vec<Phase> {
    fake.events()
        .into_iter()
        .filter_map(|e| match e {
            SpeechEvent::Phase { phase, .. } => Some(phase),
            _ => None,
        })
        .collect()
}

/// The model's file with the pinned size, without its bytes.
#[cfg(unix)]
fn install(fake: &Fake, component: &Component) {
    let file = component.main_file(&fake.dirs().models);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::File::create(file)
        .unwrap()
        .set_len(component.size)
        .unwrap();
}

#[test]
fn a_run_asks_downloads_recognizes_and_covers_the_file() {
    let mut fake = Fake::new(heard);
    fake.engine = Resolution::Download(&WHISPER_RUNTIME);
    let platform = Last(Arc::new(fake));
    let cfg = config(&platform, &Handle::new(), 60.0);
    let (handle, feed) = (cfg.handle.clone(), Arc::clone(&cfg.feed));
    spawn(Arc::clone(&platform), cfg).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    let finished = |e: &SpeechEvent| matches!(e, SpeechEvent::Finished { .. });
    while !platform.events().iter().any(finished) {
        assert!(Instant::now() < deadline, "{:?}", platform.events());
        std::thread::sleep(Duration::from_millis(5));
    }
    let events = platform.events();
    let (session, outcome) = (5, Outcome::Complete);
    assert_eq!(
        events.last(),
        Some(&SpeechEvent::Finished { session, outcome })
    );
    assert_eq!(
        phases(&platform),
        [
            Phase::Preparing,
            Phase::Downloading(Part::Engine),
            Phase::Downloading(Part::Model),
            Phase::Generating,
        ]
    );
    let progress = |percent| SpeechEvent::Progress { session, percent };
    assert!(events.contains(&progress(100)));
    let tracks = events
        .iter()
        .filter(|e| matches!(e, SpeechEvent::Track { session: 5, .. }));
    assert_eq!(tracks.count(), 2, "one for each half minute");
    assert!(!handle.slot.is_running() && !feed.active_for("any"));
    // A discrete card takes the turbo model, on the card that was read.
    assert_eq!(platform.fetched(), [WHISPER_RUNTIME.id, WHISPER_TURBO.id]);
    let questions = platform.questions();
    assert_eq!(questions.len(), 1);
    assert!(!questions[0].translation && questions[0].kind == AskKind::Download);
    assert!(questions[0].text.contains("ConfirmRecognition"));
    let launches = platform.launches();
    let [launch] = launches.as_slice() else {
        panic!("{launches:?}");
    };
    let models = platform.dirs().models;
    assert_eq!(launch.exe, WHISPER_RUNTIME.main_file(&models));
    assert_eq!(launch.device.as_deref(), Some("2"));
    assert!(!launch.has("-ng"));
    assert_eq!(
        launch.value("-m"),
        WHISPER_TURBO.main_file(&models).to_str()
    );
}

#[test]
fn a_run_that_cannot_begin_says_why_and_asks_nothing() {
    let fake = Fake::new(heard);
    let mut cfg = config(&fake, &Handle::new(), 60.0);
    cfg.ffmpeg = fake.dir.path().join("none");
    assert_eq!(end_of(&fake, &cfg), Outcome::Failed(Fail::MissingFfmpeg));
    let unpublished: &'static Component = Box::leak(Box::new(Component {
        size: UNPINNED_SIZE,
        ..WHISPER_RUNTIME
    }));
    for engine in [Resolution::Unavailable, Resolution::Download(unpublished)] {
        let mut fake = Fake::new(heard);
        fake.engine = engine;
        assert_eq!(outcome_of(&fake), Outcome::Failed(Fail::Unavailable));
        assert!(fake.questions().is_empty() && fake.fetched().is_empty());
    }
}

#[test]
fn the_model_follows_what_the_card_and_the_engine_can_do() {
    let pick = |hardware_of: Arc<Hardware>, choice, gpu| {
        let mut fake = Fake::new(heard);
        fake.hardware = hardware_of;
        let exe = fake.dir.path().join("server");
        fake.engine = Resolution::Found(Engine { exe, gpu });
        let mut cfg = config(&fake, &Handle::new(), 30.0);
        cfg.choice = choice;
        assert_eq!(end_of(&fake, &cfg), Outcome::Complete);
        let launch = fake.launches().remove(0);
        (fake.fetched().remove(0), launch.has("-ng"), launch.device)
    };
    // A saved "Accurate" that does not fit acts as "Automatic".
    assert_eq!(
        pick(hardware(Gpu::Integrated, 1), ModelChoice::Accurate, true),
        (WHISPER_SMALL.id, false, Some("2".into()))
    );
    assert_eq!(
        pick(hardware(Gpu::Integrated, 4), ModelChoice::Accurate, true),
        (WHISPER_TURBO.id, false, Some("2".into()))
    );
    // An engine built for the processor makes the card count for nothing.
    assert_eq!(
        pick(hardware(Gpu::Discrete, 12), ModelChoice::Accurate, false),
        (WHISPER_SMALL.id, true, None)
    );
}

#[test]
fn a_no_ends_the_run_without_a_byte_and_a_stop_wins_over_it() {
    let mut fake = Fake::new(heard);
    fake.answer = Some(false);
    assert_eq!(outcome_of(&fake), Outcome::Declined);
    assert!(fake.fetched().is_empty() && fake.launches().is_empty());
    // Nobody answers and the run is stopped.
    let mut fake = Fake::new(heard);
    fake.answer = None;
    let cfg = config(&fake, &Handle::new(), 60.0);
    let handle = cfg.handle.clone();
    let stopper = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        handle.cancel();
    });
    assert_eq!(end_of(&fake, &cfg), Outcome::Cancelled);
    assert!(fake.fetched().is_empty());
    stopper.join().unwrap();
}

#[test]
fn a_stop_ends_the_run_in_every_phase() {
    type At = fn(&SpeechEvent) -> bool;
    let cases: [(&str, At, usize); 4] = [
        (
            "preparing",
            |e| {
                matches!(
                    e,
                    SpeechEvent::Phase {
                        phase: Phase::Preparing,
                        ..
                    }
                )
            },
            0,
        ),
        (
            "downloading",
            |e| {
                matches!(
                    e,
                    SpeechEvent::Phase {
                        phase: Phase::Downloading(_),
                        ..
                    }
                )
            },
            0,
        ),
        (
            "generating",
            |e| {
                matches!(
                    e,
                    SpeechEvent::Phase {
                        phase: Phase::Generating,
                        ..
                    }
                )
            },
            0,
        ),
        ("first text", |e| matches!(e, SpeechEvent::Track { .. }), 1),
    ];
    for (name, at, servers) in cases {
        let mut fake = Fake::new(heard);
        let handle = Handle::new();
        fake.stop_at(&handle, at);
        let cfg = config(&fake, &handle, 60.0);
        assert_eq!(end_of(&fake, &cfg), Outcome::Cancelled, "{name}");
        assert_eq!(fake.launches().len(), servers, "{name}");
    }
}

#[test]
fn a_stop_ends_a_run_that_waits_for_its_server() {
    // While the model loads, and while the server works on a chunk: killing it ends the request.
    for loads in [true, false] {
        let mut fake = Fake::new(|_| Reply::Hang);
        if loads {
            fake.server = Box::new(|_| Behaviour::Loads);
        }
        let cfg = config(&fake, &Handle::new(), 60.0);
        let handle = cfg.handle.clone();
        let stopper = std::thread::spawn(move || {
            while !handle.slot.is_running() {
                std::thread::sleep(Duration::from_millis(5));
            }
            std::thread::sleep(Duration::from_millis(600));
            handle.cancel();
            Instant::now()
        });
        assert_eq!(end_of(&fake, &cfg), Outcome::Cancelled, "loads {loads}");
        let took = stopper.join().unwrap().elapsed();
        assert!(took < Duration::from_secs(10), "{took:?}");
        assert_eq!(fake.launches().len(), 1, "no other server is started");
    }
}

#[test]
fn a_run_with_nothing_to_recognize_waits_and_can_be_stopped() {
    let mut fake = Fake::new(heard);
    let handle = Handle::new();
    fake.stop_at(&handle, |e| {
        matches!(
            e,
            SpeechEvent::Phase {
                phase: Phase::Waiting,
                ..
            }
        )
    });
    // A file of unknown length has no chunk to plan and is never complete.
    let cfg = config(&fake, &handle, 0.0);
    assert_eq!(end_of(&fake, &cfg), Outcome::Cancelled);
    assert!(fake.launches().is_empty(), "no work, no server");
}

#[test]
fn a_failed_download_ends_the_run_with_its_reason() {
    for (error, fail) in [
        (FetchError::Network("gone".into()), Fail::Network),
        (FetchError::Disk("full".into()), Fail::Disk),
        (FetchError::Corrupt, Fail::Corrupt),
    ] {
        let mut fake = Fake::new(heard);
        fake.fetch_result = Box::new(move |_| Err(error.clone()));
        assert_eq!(outcome_of(&fake), Outcome::Failed(fail));
        assert!(fake.launches().is_empty());
    }
    let mut fake = Fake::new(heard);
    fake.engine = Resolution::Download(&WHISPER_RUNTIME);
    fake.unpack_result = Err("tar failed".into());
    assert_eq!(outcome_of(&fake), Outcome::Failed(Fail::Extract));
    assert_eq!(
        fake.fetched(),
        [WHISPER_RUNTIME.id],
        "the model is not fetched"
    );
}

#[test]
fn a_server_that_quits_on_the_card_is_started_once_more_for_the_processor() {
    let mut fake = Fake::new(heard);
    fake.server = Box::new(|nth| match nth {
        0 => Behaviour::Quits,
        _ => Behaviour::Serves,
    });
    assert_eq!(outcome_of(&fake), Outcome::Complete);
    let on_cpu: Vec<bool> = fake.launches().iter().map(|l| l.has("-ng")).collect();
    assert_eq!(on_cpu, [false, true]);
    assert_eq!(fake.launches()[1].device, None, "and it sees no card");
    // It quits there too: two starts, no third.
    let mut fake = Fake::new(heard);
    fake.server = Box::new(|_| Behaviour::Quits);
    assert_eq!(outcome_of(&fake), Outcome::Failed(Fail::Engine));
    assert_eq!(fake.launches().len(), 2);
    // Without a card there is nothing to fall back from.
    let mut fake = Fake::new(heard);
    fake.hardware = hardware(Gpu::None, 0);
    fake.server = Box::new(|_| Behaviour::Quits);
    assert_eq!(outcome_of(&fake), Outcome::Failed(Fail::Engine));
    assert_eq!(fake.launches().len(), 1);
    // A program that cannot be started will not start on the processor either.
    let mut fake = Fake::new(heard);
    fake.server = Box::new(|_| Behaviour::CannotStart);
    assert_eq!(outcome_of(&fake), Outcome::Failed(Fail::Engine));
    assert_eq!(fake.launches().len(), 1);
}

#[test]
fn a_server_that_dies_on_the_first_chunk_is_replaced_by_one_on_the_processor() {
    let mut requests = 0;
    let fake = Fake::new(move |request| {
        requests += 1;
        match requests {
            1 => Reply::Crash,
            _ => heard(request),
        }
    });
    assert_eq!(outcome_of(&fake), Outcome::Complete);
    let on_cpu: Vec<bool> = fake.launches().iter().map(|l| l.has("-ng")).collect();
    assert_eq!(on_cpu, [false, true]);
    // It dies there too.
    let fake = Fake::new(|_| Reply::Crash);
    assert_eq!(outcome_of(&fake), Outcome::Failed(Fail::Engine));
    assert_eq!(fake.launches().len(), 2);
}

#[test]
fn a_panic_ends_the_run_like_a_failure() {
    let count = Arc::new(AtomicUsize::new(0));
    let mut fake = Fake::new(heard);
    let counted = Arc::clone(&count);
    fake.on_event = Box::new(move |event| {
        if matches!(event, SpeechEvent::Track { .. }) {
            counted.fetch_add(1, Ordering::SeqCst);
            panic!("a fault while the server runs");
        }
    });
    let platform = Last(Arc::new(fake));
    let cfg = config(&platform, &Handle::new(), 60.0);
    let (handle, feed) = (cfg.handle.clone(), Arc::clone(&cfg.feed));
    spawn(Arc::clone(&platform), cfg).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    let end = SpeechEvent::Finished {
        session: 5,
        outcome: Outcome::Failed(Fail::Unknown),
    };
    while platform.events().last() != Some(&end) {
        assert!(Instant::now() < deadline, "{:?}", platform.events());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert!(!handle.slot.is_running() && !feed.active_for("any"));
}

#[test]
fn when_the_file_changes_the_old_run_ends_and_writes_nothing_more() {
    let handle = Handle::new();
    let stop = handle.clone();
    // The answer arrives after the file changed.
    let fake = Fake::new(move |request| {
        stop.cancel();
        heard(request)
    });
    let cfg = config(&fake, &handle, 60.0);
    assert_eq!(end_of(&fake, &cfg), Outcome::Cancelled);
    let look = |film: &Path| {
        let lookup = Lookup {
            path: film.to_string_lossy().into_owned(),
            duration: 60.0,
            file: 1,
            audio_index: 0,
            spoken: None,
            variant: None,
        };
        match look_up(&cfg.dirs.subtitles, lookup) {
            SpeechEvent::Cached { srt, .. } => srt,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(look(&cfg.media), None);
    // The run of the new file has its own flag, its own server and its own entry.
    *fake.on_request.lock().unwrap() = Box::new(heard);
    let mut next = config(&fake, &Handle::new(), 60.0);
    next.session = 6;
    next.media = fake.dir.path().join("next.mkv");
    std::fs::write(&next.media, b"another").unwrap();
    assert_eq!(end_of(&fake, &next), Outcome::Complete);
    assert!(look(&next.media).is_some() && look(&cfg.media).is_none());
    // A file that is gone ends the run too.
    next.media = fake.dir.path().join("gone.mkv");
    next.handle = Handle::new();
    assert_eq!(end_of(&fake, &next), Outcome::Failed(Fail::Unknown));
}

#[cfg(unix)]
#[test]
fn what_is_installed_is_used_without_a_question() {
    let mut fake = Fake::new(heard);
    fake.answer = None;
    install(&fake, &WHISPER_TURBO);
    assert_eq!(outcome_of(&fake), Outcome::Complete);
    assert!(fake.questions().is_empty() && fake.fetched().is_empty());
}

#[test]
fn every_lookup_answers_and_only_a_saved_entry_is_found() {
    let dir = tempfile::tempdir().unwrap();
    let (media, subtitles) = (dir.path().join("film.mkv"), dir.path().join("subtitles"));
    std::fs::write(&media, b"x").unwrap();
    let look = |audio_index, spoken: Option<&str>| {
        let lookup = Lookup {
            path: media.to_string_lossy().into_owned(),
            duration: 60.0,
            file: 7,
            audio_index,
            spoken: spoken.map(str::to_string),
            variant: None,
        };
        match look_up(&subtitles, lookup) {
            SpeechEvent::Cached {
                srt,
                language,
                file: 7,
                audio_index: index,
                spoken: s,
                percent,
                complete,
            } => {
                assert_eq!(index, audio_index);
                assert_eq!(s.as_deref(), spoken);
                (srt.is_some(), language, percent, complete)
            }
            other => panic!("{other:?}"),
        }
    };
    let nothing = (false, None, 0, false);
    assert_eq!(look(0, None), nothing, "no folder yet");
    let key = cache_key_for_file(&media, 0, "auto").unwrap();
    std::fs::create_dir_all(&subtitles).unwrap();
    let mut cache = SubtitleCache::open(&subtitles, &key, &media);
    cache.lock_language("it");
    cache
        .add_chunk((0.0, 30.0), vec![Cue::new(1.0, 2.0, "Ciao")])
        .unwrap();
    assert_eq!(look(0, None), (true, Some("it".into()), 50, false));
    // Another audio track or a fixed language is another entry.
    assert_eq!(look(1, None), nothing);
    assert_eq!(look(0, Some("en")), nothing);
    // A file without speech: done in part it is not found, done whole there is nothing left to do.
    let key = cache_key_for_file(&media, 1, "auto").unwrap();
    let mut cache = SubtitleCache::open(&subtitles, &key, &media);
    cache.lock_language("it");
    cache.add_chunk((0.0, 30.0), Vec::new()).unwrap();
    assert_eq!(look(1, None), (false, None, 50, false));
    cache.add_chunk((30.0, 60.0), Vec::new()).unwrap();
    assert_eq!(look(1, None), (false, Some("it".into()), 100, true));
}

/// A caller that keeps what it is told.
fn telling() -> (Caller, Arc<Mutex<Vec<Told>>>) {
    let told: Arc<Mutex<Vec<Told>>> = Arc::default();
    let kept = Arc::clone(&told);
    let on_complete: OnComplete = Arc::new(move |done: Completed<'_>| {
        kept.lock().unwrap().push((
            done.srt.to_path_buf(),
            done.media.to_path_buf(),
            done.language.map(str::to_string),
        ));
    });
    let caller = Caller {
        on_complete: Some(on_complete),
        ..caller()
    };
    (caller, told)
}

#[test]
fn a_complete_run_tells_its_caller_once() {
    let mut fake = Fake::new(heard);
    fake.engine = Resolution::Download(&WHISPER_RUNTIME);
    let mut cfg = config(&fake, &Handle::new(), 60.0);
    let (caller, told) = telling();
    cfg.caller = caller;
    assert_eq!(end_of(&fake, &cfg), Outcome::Complete);
    let found = fake.events().into_iter().find_map(|e| match e {
        SpeechEvent::Track { srt, .. } => Some(srt),
        _ => None,
    });
    let expected = (found.unwrap(), fake.film(), Some("en".to_string()));
    assert_eq!(*told.lock().unwrap(), [expected]);
}

#[test]
fn a_stopped_run_does_not_tell_its_caller() {
    let mut fake = Fake::new(heard);
    fake.engine = Resolution::Download(&WHISPER_RUNTIME);
    let handle = Handle::new();
    // Stopped with the first half recognized and lines already saved.
    fake.stop_at(&handle, |e| matches!(e, SpeechEvent::Track { .. }));
    let mut cfg = config(&fake, &handle, 60.0);
    let (caller, told) = telling();
    cfg.caller = caller;
    assert_eq!(end_of(&fake, &cfg), Outcome::Cancelled);
    assert!(told.lock().unwrap().is_empty());
}
