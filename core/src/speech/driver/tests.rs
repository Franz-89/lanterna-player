//! The driver over a fake application: whatever is asked for is answered, whatever happens to it.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::*;
use crate::speech::CpuCheck;
use crate::speech::model_policy::{GIB, Gpu};
use crate::speech::platform::fake::{Behaviour, Fake, Reply, hardware};
use crate::speech::run::{Lookup, Source, TPhase};
use crate::speech::runtime::{Engine, Resolution};

fn driver(fake: Fake) -> (Driver<Fake>, Arc<Fake>) {
    let (dirs, fake) = (fake.dirs(), Arc::new(fake));
    (Driver::new(Arc::clone(&fake), dirs), fake)
}

fn heard(_: &str) -> Reply {
    let segment = r#"{"start":1.0,"end":2.0,"text":"Hello there, how are you?"}"#;
    Reply::Json(
        200,
        format!(r#"{{"language":"en","segments":[{segment}]}}"#),
    )
}

/// Waits for an event that `matches`.
fn wait(fake: &Fake, matches: impl Fn(&SpeechEvent) -> bool) -> SpeechEvent {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(event) = fake.events().into_iter().find(|e| matches(e)) {
            return event;
        }
        assert!(Instant::now() < deadline, "{:?}", fake.events());
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn generation(fake: &Fake, session: u64) -> Work {
    Work::Generate(GenerationRequest {
        session,
        media: fake.film(),
        duration: 60.0,
        audio_index: 0,
        choice: Default::default(),
        turbo_rtf: None,
        language: None,
        save_next_to_video: false,
    })
}

fn translation(fake: &Fake, session: u64) -> Work {
    Work::Translate(TranslationRequest {
        session,
        silent: true,
        setup_only: false,
        force_calibration: false,
        choice: Default::default(),
        verdicts: Verdicts::default(),
        media: fake.film(),
        duration: 60.0,
        source: Source::Generated { key: "k".into() },
        source_tag: "k".into(),
        target: "it".into(),
        target_name: "Italian".into(),
        save_next_to_video: false,
    })
}

fn finished(session: u64) -> impl Fn(&SpeechEvent) -> bool {
    move |e| matches!(e, SpeechEvent::Finished { session: s, .. } if *s == session)
}

#[test]
fn a_new_generation_ends_the_one_before_and_a_stop_ends_the_last() {
    let mut fake = Fake::new(heard);
    fake.server = Box::new(|_| Behaviour::Loads);
    let (mut driver, fake) = driver(fake);
    driver.work(generation(&fake, 1));
    wait(&fake, |e| {
        matches!(e, SpeechEvent::Phase { session: 1, .. })
    });
    driver.work(generation(&fake, 2));
    let outcome = Outcome::Cancelled;
    let ended = |session| SpeechEvent::Finished { session, outcome };
    assert_eq!(wait(&fake, finished(1)), ended(1));
    driver.work(Work::StopGeneration);
    assert_eq!(wait(&fake, finished(2)), ended(2));
    // With nothing at work a stop is nothing.
    driver.work(Work::StopGeneration);
    driver.work(Work::StopTranslation);
}

#[test]
fn a_translation_without_its_model_says_that_it_is_not_ready() {
    let (mut driver, fake) = driver(Fake::new(heard));
    driver.work(translation(&fake, 4));
    let end = wait(&fake, |e| {
        matches!(e, SpeechEvent::Translate(TranslateEvent::Finished { .. }))
    });
    let (session, outcome) = (4, TOutcome::NotReady);
    let finished = TranslateEvent::Finished { session, outcome };
    assert_eq!(end, SpeechEvent::Translate(finished));
    assert!(fake.questions().is_empty());
    let begun = SpeechEvent::Translate(TranslateEvent::Phase {
        session,
        phase: TPhase::Downloading,
    });
    assert!(!fake.events().contains(&begun));
}

#[test]
fn a_deletion_waits_for_the_server_that_has_the_model_open() {
    let mut fake = Fake::new(heard);
    fake.server = Box::new(|_| Behaviour::Loads);
    let (mut driver, fake) = driver(fake);
    driver.work(generation(&fake, 1));
    let deadline = Instant::now() + Duration::from_secs(30);
    while fake.launches().is_empty() {
        assert!(Instant::now() < deadline, "{:?}", fake.events());
        std::thread::sleep(Duration::from_millis(5));
    }
    let slot = driver.generation.as_ref().unwrap().slot.clone();
    assert!(driver.dirs().models.is_dir());
    driver.work(Work::DeleteModels);
    let deleted = wait(&fake, |e| matches!(e, SpeechEvent::ModelsDeleted(_)));
    assert_eq!(deleted, SpeechEvent::ModelsDeleted(true));
    assert!(!slot.is_running());
    assert_eq!(crate::speech::catalog::space_used(&driver.dirs().models), 0);
    wait(&fake, finished(1));
}

#[test]
fn lookups_answer_also_when_nothing_is_saved() {
    let (mut driver, fake) = driver(Fake::new(heard));
    let path = fake.film().to_string_lossy().into_owned();
    driver.work(Work::LookUp(Lookup {
        path: path.clone(),
        file: 3,
        audio_index: 1,
        spoken: None,
    }));
    let found = wait(&fake, |e| matches!(e, SpeechEvent::Cached { .. }));
    let nothing = SpeechEvent::Cached {
        srt: None,
        language: None,
        file: 3,
        audio_index: 1,
        spoken: None,
    };
    assert_eq!(found, nothing);
    driver.work(Work::LookUpTranslation(lookup(&path)));
    let found = wait(&fake, |e| matches!(e, SpeechEvent::Translate(_)));
    let nothing = TranslateEvent::Cached {
        request: 6,
        target: "it".into(),
        srt: None,
        complete: false,
    };
    assert_eq!(found, SpeechEvent::Translate(nothing));
}

fn lookup(path: &str) -> TranslationLookup {
    TranslationLookup {
        request: 6,
        path: path.into(),
        duration: 60.0,
        target: "it".into(),
        source_tag: "k".into(),
    }
}

#[test]
fn what_this_computer_can_do_comes_from_its_hardware_its_engine_and_its_files() {
    let models = PathBuf::from("/no/models");
    let look = |fake: &Fake, verdicts: &Verdicts| {
        local_engine(fake, &models, TranslationChoice::Auto, verdicts)
    };
    let fake = Fake::new(heard);
    let local = look(&fake, &Verdicts::default());
    assert!(!local.unavailable && !local.ready && !local.calibrates && local.definitive);

    // Without a card the processor has to prove itself first.
    let mut fake = Fake::new(heard);
    fake.hardware = hardware(Gpu::None, 0);
    let exe = PathBuf::from("/engine/server");
    fake.engine = Resolution::Found(Engine { exe, gpu: false });
    assert!(look(&fake, &Verdicts::default()).calibrates);
    // Little free memory may pass, a slow processor does not.
    fake.ram = 0;
    let local = look(&fake, &Verdicts::default());
    assert!(local.unavailable && local.passing);
    fake.ram = 8 * GIB;
    let slow = Verdicts {
        saved: Some(CpuCheck {
            cpu: "Test CPU".into(),
            model: crate::speech::TranslationModel::Light.id().into(),
            secs: 90.0,
            limit: 20.0,
        }),
        session: None,
    };
    let local = look(&fake, &slow);
    assert!(local.unavailable && !local.calibrates && !local.passing);
}

#[test]
fn a_command_the_player_drops_is_answered() {
    let (driver, fake) = driver(Fake::new(heard));
    let swap = |title| PlayerWork::Swap {
        file: 9,
        title,
        remove: Vec::new(),
        add: "/s/a.srt".into(),
        select: true,
        unless: None,
    };
    drop(driver.job(swap(TrackTitle::Generated(None))));
    drop(driver.job(swap(TrackTitle::Translated("it".into()))));
    drop(driver.job(PlayerWork::FindSource {
        file: 9,
        session: 2,
        path: "/films/a.mkv".into(),
        track: 1,
    }));
    drop(driver.job(PlayerWork::FindSaved {
        file: 9,
        track: 1,
        lookup: lookup("/films/a.mkv"),
    }));
    drop(driver.job(PlayerWork::ShowSubtitles(true)));
    let (file, id) = (9, None);
    let translate = SpeechEvent::Translate;
    assert_eq!(
        fake.events(),
        [
            SpeechEvent::TrackAdded { file, id },
            translate(TranslateEvent::TrackAdded { file, id }),
            translate(TranslateEvent::Source {
                session: 2,
                file,
                source: Err("the player dropped the command".into()),
            }),
            translate(TranslateEvent::LookupAbandoned { request: 6 }),
        ]
    );
}
