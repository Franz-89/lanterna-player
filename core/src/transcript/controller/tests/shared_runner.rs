//! The film controller and this one over one runner, as a window has them: real worker threads on a
//! fake application, each answer given to its owner.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use super::*;
use crate::common::test_folder::Last;
use crate::speech::platform::fake::{Behaviour, Fake, Reply};
use crate::speech::{SubtitleCache, cache_key_for_file};
use crate::subtitles::controller as film;
use crate::subtitles::driver::Driver;
use crate::{Track, TrackKind};

/// Both controllers of a window and the runner they share.
struct Window {
    events: Receiver<SpeechEvent>,
    driver: Driver<Fake>,
    /// Dropped after the driver, once the threads that it started have ended.
    fake: Last<Fake>,
    film: film::Controller,
    song: Controller,
    settings: Settings,
    /// What the film controller said on the screen.
    notices: Vec<film::Notice>,
    file: u64,
}

impl Window {
    fn new(mut fake: Fake) -> Window {
        let (sent, events) = channel();
        fake.on_event = Box::new(move |event| {
            let _ = sent.send(event.clone());
        });
        let dirs = fake.dirs();
        let fake = Last(Arc::new(fake));
        let settings = Settings {
            subtitle_languages: vec!["it".into()],
            translate_never_ask: true,
            ..Settings::default()
        };
        let mut window = Window {
            driver: Driver::new(Arc::clone(&fake), dirs),
            fake,
            events,
            film: film::Controller::new(film::Abilities {
                recognition: true,
                measuring: false,
            }),
            song: Controller::new(true),
            settings,
            notices: Vec::new(),
            file: 0,
        };
        window.surroundings();
        window
    }

    /// Each controller learns what the other does with the models.
    fn surroundings(&mut self) {
        let settings = self.settings.clone();
        let actions = self.film.on(film::Input::Surroundings(film::Surroundings {
            settings: &settings,
            interface: "en",
            casting: false,
            panel_open: false,
            models_in_use: self.song.busy(),
        }));
        self.film_does(actions);
        let settings = self.settings.clone();
        let actions = self.song.on(Input::Surroundings {
            settings: &settings,
            interface: "en",
            casting: false,
            models_deleting: self.film.deleting(),
        });
        self.song_does(actions);
    }

    fn tell_film(&mut self, input: film::Input) {
        let actions = self.film.on(input);
        self.film_does(actions);
        self.surroundings();
    }

    fn tell_song(&mut self, input: Input<'_>) {
        let actions = self.song.on(input);
        self.song_does(actions);
        self.surroundings();
    }

    fn film_does(&mut self, actions: Vec<film::Action>) {
        for action in actions {
            match action {
                film::Action::Work(work) => self.driver.work(work),
                film::Action::Notice(notice) => self.notices.push(notice),
                film::Action::Save(change) => change.apply(&mut self.settings),
                _ => {}
            }
        }
    }

    fn song_does(&mut self, actions: Vec<Action>) {
        let caller = crate::transcript::caller;
        for action in actions {
            let runner = self.driver.runner();
            match action {
                Action::Recognise(request) => runner.recognise(request, caller()),
                Action::Translate(request) => runner.translate(request, caller()),
                Action::StopRecognition => runner.stop_recognition(),
                Action::StopTranslation => runner.stop_translation(),
                Action::LookUp(lookup) => runner.look_up(lookup),
                Action::LookUpTranslation(lookup) => runner.look_up_translation(lookup),
                Action::ReadCues { request, srt } => runner.read_cues(request, srt),
                _ => {}
            }
        }
    }

    /// Gives each answer of the threads to whoever it is for, until `done`. A question shows only in
    /// the fake, so `done` is also looked at while nothing arrives.
    fn until(&mut self, done: impl Fn(&Window) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !done(self) {
            assert!(Instant::now() < deadline, "what was waited for never came");
            let Ok(event) = self.events.recv_timeout(Duration::from_millis(10)) else {
                continue;
            };
            match owner(&event) {
                Owner::Subtitles => self.tell_film(film::Input::Event(event)),
                Owner::Transcript => self.tell_song(Input::Event(event)),
                Owner::Both => {
                    self.tell_film(film::Input::Event(event.clone()));
                    self.tell_song(Input::Event(event));
                }
            }
        }
    }

    /// The film plays, with its one audio stream.
    fn play_film(&mut self) {
        self.file += 1;
        let path = self.fake.film().to_string_lossy().into_owned();
        self.tell_film(film::Input::Loaded {
            file: self.file,
            media: film::Media {
                path: path.clone(),
                duration: 20.0,
                local: true,
                speech: true,
                tracks: vec![audio_track()],
            },
            loading: false,
        });
        self.tell_film(film::Input::Playback(film::Playback {
            path: Some(&path),
            audio: Some(1),
            subtitle: None,
            position: 0.0,
        }));
    }

    fn song_path(&self) -> PathBuf {
        let path = self.fake.dir.path().join("a.mp3");
        // Written once: the saved text is found by the size and the time of the file.
        if !path.exists() {
            std::fs::write(&path, b"x").unwrap();
        }
        path
    }

    /// The song takes the place of whatever played: the film controller, whose runs end with its
    /// file, is told first.
    fn play_song(&mut self) {
        self.file += 1;
        let file = self.file;
        let path = self.song_path().to_string_lossy().into_owned();
        self.tell_film(film::Input::Opening { file });
        self.tell_song(Input::Opening { file });
        self.tell_film(film::Input::Loaded {
            file,
            media: film::Media {
                path: path.clone(),
                duration: 20.0,
                local: true,
                speech: false,
                tracks: vec![audio_track()],
            },
            loading: false,
        });
        self.tell_film(film::Input::Playback(film::Playback {
            path: Some(&path),
            audio: Some(1),
            subtitle: None,
            position: 0.0,
        }));
        self.tell_song(Input::Loaded {
            file,
            media: Media {
                duration: 20.0,
                ..media(&path)
            },
        });
    }
}

fn audio_track() -> Track {
    Track {
        id: 1,
        kind: TrackKind::Audio,
        title: None,
        lang: Some("eng".into()),
        codec: None,
        default: true,
        forced: false,
        external: false,
        albumart: false,
        image: false,
    }
}

fn silence() -> Reply {
    Reply::Json(200, r#"{"language":"en","segments":[]}"#.into())
}

#[test]
fn a_transcript_after_a_film_run_gets_the_runner_and_only_its_own_answers() {
    let (heard, requests) = channel();
    let mut first = true;
    // The request of the film is never answered, the one of the song is.
    let mut window = Window::new(Fake::new(move |_| {
        let _ = heard.send(());
        match std::mem::take(&mut first) {
            true => Reply::Hang,
            false => silence(),
        }
    }));
    window.play_film();
    window.tell_film(film::Input::ToggleGeneration);
    requests.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(window.film.generation().is_some());

    window.play_song();
    assert_eq!(window.film.generation(), None);
    window.until(|w| w.song.status() == Status::Empty);
    window.tell_song(Input::Start);
    window.until(|w| w.song.status() == Status::NoSpeech);

    assert!(!window.song.busy());
    assert_eq!(window.film.generation(), None);
    assert_eq!(window.notices, [film::Notice::GenerationStarting]);
}

#[test]
fn a_run_that_fails_is_told_by_its_owner_alone_and_leaves_neither_busy() {
    let mut fake = Fake::new(|_| silence());
    fake.server = Box::new(|_| Behaviour::CannotStart);
    let mut window = Window::new(fake);
    window.play_film();
    window.tell_film(film::Input::ToggleGeneration);
    window.until(|w| w.film.generation().is_none());
    let failed = film::Notice::GenerationFailed(Fail::Engine);
    assert_eq!(window.notices.last(), Some(&failed));
    assert!(!window.song.busy());

    window.play_song();
    window.until(|w| w.song.status() == Status::Empty);
    let said = window.notices.len();
    window.tell_song(Input::Start);
    window.until(|w| w.song.status() == Status::Failed(Fail::Engine));
    assert!(!window.song.busy());
    assert_eq!(window.film.generation(), None);
    assert_eq!(window.notices.len(), said, "the film says nothing of it");
}

#[test]
fn a_film_opt_in_ended_by_a_translation_waits_for_it_and_goes_on() {
    let mut fake = Fake::new(|_| silence());
    // The question of a download stays open until its run is stopped.
    fake.answer = None;
    let mut window = Window::new(fake);
    // The song has its text already, so it can be translated.
    let song = window.song_path();
    let subtitles = window.fake.dirs().subtitles;
    std::fs::create_dir_all(&subtitles).unwrap();
    let key = cache_key_for_file(&song, 0, "auto").unwrap();
    let mut cache = SubtitleCache::open(&subtitles, &key, &song);
    cache.lock_language("en");
    cache
        .add_chunk((0.0, 20.0), vec![Cue::new(1.0, 2.0, "Hello")])
        .unwrap();
    cache.mark_complete().unwrap();

    window.play_song();
    window.until(|w| w.song.status() == Status::Ready && !w.song.lines().is_empty());
    window.tell_film(film::Input::AutomaticOption(true));
    window.settings.translate_auto = true;
    window.surroundings();
    // The setup of the film's option asks for its download.
    window.until(|w| w.fake.questions().len() == 1);
    assert!(window.film.translation().is_some());

    window.tell_song(Input::Translate("it".into()));
    window.until(|w| w.fake.questions().len() == 2 && w.film.translation().is_none());
    assert!(window.song.busy());
    window.tell_film(film::Input::DeleteModels);
    assert_eq!(window.notices.last(), Some(&film::Notice::ModelsBusy));
    assert!(!window.film.deleting());

    window.tell_song(Input::StopTranslation);
    assert!(!window.song.busy());
    window.until(|w| w.fake.questions().len() == 3);
    assert!(window.film.translation().is_some());
    assert!(window.settings.translate_auto);
    assert!(!window.song.busy());
    // Nothing is left waiting on a thread.
    window.tell_film(film::Input::Shutdown);
}
