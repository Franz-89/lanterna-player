//! The runner over a fake application; what it starts is covered through the drivers of the features.

use std::sync::mpsc::Receiver;
use std::thread::ThreadId;
use std::time::Duration;

use super::*;
use crate::common::test_folder::Last;
use crate::speech::catalog::ModelChoice;
use crate::speech::model_policy::{GIB, Gpu};
use crate::speech::platform::fake::{Fake, Reply, hardware};
use crate::speech::runtime::{Engine, Resolution};
use crate::speech::{CpuCheck, Cue, SubtitleCache, cache_key_for_file};

/// Nothing is recognized here.
fn silent(_: &str) -> Reply {
    Reply::Crash
}

#[test]
fn what_this_computer_can_do_comes_from_its_hardware_its_engine_and_its_files() {
    let models = PathBuf::from("/no/models");
    let look = |fake: &Fake, verdicts: &Verdicts| {
        local_engine(fake, &models, TranslationChoice::Auto, verdicts)
    };
    let fake = Fake::new(silent);
    let local = look(&fake, &Verdicts::default());
    assert!(!local.unavailable && !local.ready && !local.calibrates && local.definitive);

    // Without a card the processor has to prove itself first.
    let mut fake = Fake::new(silent);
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
fn the_line_length_of_a_request_reaches_the_recognizer() {
    let (heard, requests) = std::sync::mpsc::channel();
    let fake = Fake::new(move |request| {
        heard.send(request.to_string()).unwrap();
        Reply::Json(200, r#"{"language":"en","segments":[]}"#.into())
    });
    let dirs = fake.dirs();
    let media = fake.film();
    // The run goes on for a moment after its request.
    let fake = Last(Arc::new(fake));
    let mut runner = Runner::new(Arc::clone(&fake), dirs);
    let request = RecognitionRequest {
        session: 1,
        media,
        duration: 20.0,
        audio_index: 0,
        choice: ModelChoice::Auto,
        turbo_rtf: None,
        language: None,
        max_line: Some(400),
        variant: None,
    };
    runner.recognise(request, crate::subtitles::caller(false));
    let sent = requests.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(sent.contains("name=\"max_len\"\r\n\r\n400\r\n"), "{sent}");
}

#[test]
fn a_partial_entry_is_found_with_its_percent() {
    let fake = Fake::new(silent);
    let (media, subtitles) = (fake.film(), fake.dirs().subtitles);
    std::fs::create_dir_all(&subtitles).unwrap();
    let key = cache_key_for_file(&media, 0, "auto").unwrap();
    let mut cache = SubtitleCache::open(&subtitles, &key, &media);
    cache
        .add_chunk((0.0, 100.0), vec![Cue::new(1.0, 2.0, "Hi")])
        .unwrap();
    let look = |duration| {
        let lookup = Lookup {
            path: media.to_string_lossy().into_owned(),
            duration,
            file: 1,
            audio_index: 0,
            spoken: None,
            variant: None,
        };
        match worker::look_up(&subtitles, lookup) {
            SpeechEvent::Cached {
                srt,
                percent,
                complete,
                ..
            } => (srt.is_some(), percent, complete),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(look(400.0), (true, 25, false));
    assert_eq!(look(0.0), (true, 0, false), "unknown duration");
    cache.mark_complete().unwrap();
    assert_eq!(look(400.0), (true, 100, true));
}

/// A runner whose events come out of the channel, each with the thread that sent it. That thread
/// ends a moment later: the [`Last`] waits for it.
fn heard_runner() -> (Last<Fake>, Runner<Fake>, Receiver<(ThreadId, SpeechEvent)>) {
    let (sent, events) = std::sync::mpsc::channel();
    let mut fake = Fake::new(silent);
    fake.on_event = Box::new(move |event| {
        sent.send((std::thread::current().id(), event.clone()))
            .unwrap();
    });
    let dirs = fake.dirs();
    let fake = Last(Arc::new(fake));
    let runner = Runner::new(Arc::clone(&fake), dirs);
    (fake, runner, events)
}

#[test]
fn cues_are_read_off_the_calling_thread() {
    let (fake, runner, events) = heard_runner();
    let dir = fake.dir.path();
    let srt = dir.join("saved.srt");
    std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:02,500\n- Hi\n\n").unwrap();
    runner.read_cues(7, srt.clone());
    let (thread, event) = events.recv_timeout(Duration::from_secs(30)).unwrap();
    assert_ne!(thread, std::thread::current().id());
    let cues = vec![Cue::new(1.0, 2.5, "- Hi")];
    assert_eq!(
        event,
        SpeechEvent::Cues {
            request: 7,
            srt,
            cues
        }
    );
}

#[test]
fn an_unreadable_file_gives_no_cues() {
    let (fake, runner, events) = heard_runner();
    let dir = fake.dir.path();
    let broken = dir.join("broken.srt");
    std::fs::write(&broken, [0xff, 0x00, b'-', b'-', b'>', 0x80]).unwrap();
    // A file that is not there, a folder and a file that is no SRT.
    let paths = [dir.join("gone.srt"), dir.to_path_buf(), broken];
    for (request, srt) in (0..).zip(paths) {
        runner.read_cues(request, srt.clone());
        let (_, event) = events.recv_timeout(Duration::from_secs(30)).unwrap();
        let cues = Vec::new();
        assert_eq!(event, SpeechEvent::Cues { request, srt, cues });
    }
}
