//! What the panel takes from a real controller.

use std::path::PathBuf;

use super::*;
use crate::settings::Settings;
use crate::speech::run::{Outcome as Ended, SpeechEvent, TOutcome, TranslateEvent};
use crate::speech::srt::Cue;
use crate::transcript::controller::{Action, Controller, FIRST_SESSION as S, Input, Media};

const TEXT: &str = "/s/k0.srt";
const ITALIAN: &str = "/s/t0.srt";

struct App {
    controller: Controller,
    settings: Settings,
    /// The last lookup of a saved translation.
    lookup: Option<u64>,
    panel: TranscriptPanel,
}

impl App {
    /// An audio file in English is open, to be translated into Italian; `saved` of it was found.
    fn new(saved: Option<(u8, bool)>) -> App {
        let (mut app, actions) = App::found(saved);
        if saved.is_some() {
            app.read(&actions, &["one", "two"]);
        }
        app
    }

    /// The same, before the lines of the saved text are read: what is to be done then comes too.
    fn found(saved: Option<(u8, bool)>) -> (App, Vec<Action>) {
        let settings = Settings {
            speech_language: None,
            subtitle_languages: vec!["it".into()],
            ..Settings::default()
        };
        let mut app = App {
            controller: Controller::new(true),
            settings,
            lookup: None,
            panel: TranscriptPanel::new(432.0, 320.0),
        };
        app.surroundings(false);
        app.does(Input::Loaded {
            file: 1,
            media: Media {
                path: "/music/a.mp3".into(),
                duration: 100.0,
                local: true,
                transcript: true,
                audio_index: Some(0),
            },
        });
        let actions = app.event(SpeechEvent::Cached {
            srt: saved.map(|_| TEXT.into()),
            language: saved.map(|_| "en".into()),
            file: 1,
            audio_index: 0,
            spoken: None,
            percent: saved.map_or(0, |(percent, _)| percent),
            complete: saved.is_some_and(|(_, complete)| complete),
        });
        (app, actions)
    }

    fn does(&mut self, input: Input<'_>) -> Vec<Action> {
        let actions = self.controller.on(input);
        for action in &actions {
            if let Action::LookUpTranslation(lookup) = action {
                self.lookup = Some(lookup.request);
            }
        }
        actions
    }

    /// Chooses Italian; no saved translation is found.
    fn translate(&mut self) {
        let actions = self.does(Input::Translate("it".into()));
        if actions.iter().any(|a| matches!(a, Action::Translate(_))) {
            return;
        }
        let request = self.lookup.take().expect("a lookup");
        self.event(SpeechEvent::Translate(TranslateEvent::Cached {
            request,
            target: "it".into(),
            srt: None,
            complete: false,
        }));
    }

    fn event(&mut self, event: SpeechEvent) -> Vec<Action> {
        self.does(Input::Event(event))
    }

    fn surroundings(&mut self, casting: bool) {
        self.controller.on(Input::Surroundings {
            settings: &self.settings,
            interface: "en",
            casting,
            models_deleting: false,
        });
    }

    fn read(&mut self, actions: &[Action], texts: &[&str]) {
        let (request, srt): (u64, PathBuf) = actions
            .iter()
            .find_map(|a| match a {
                Action::ReadCues { request, srt } => Some((*request, srt.clone())),
                _ => None,
            })
            .expect("a read");
        let cues = texts
            .iter()
            .enumerate()
            .map(|(i, t)| Cue::new(10.0 * i as f64, 10.0 * i as f64 + 5.0, *t))
            .collect();
        self.event(SpeechEvent::Cues { request, srt, cues });
    }

    /// Takes the view and checks that it is the controller's, then gives the buttons with those that are
    /// off marked.
    fn draw(&mut self) -> Vec<(Part, bool)> {
        let c = &self.controller;
        let v = View::of(c);
        assert_eq!(v.status, c.status());
        assert_eq!(v.translation, c.translation());
        assert_eq!(v.lines, c.lines());
        assert_eq!(v.current, c.current());
        assert_eq!(v.translations, c.shows_translations());
        assert_eq!(v.can_save, c.can_save());
        assert_eq!(v.can_translate, c.can_translate());
        self.panel.update(v, Instant::now(), &mut wrapped);
        self.panel
            .buttons()
            .map(|part| (part, self.panel.enabled(part)))
            .collect()
    }

    fn message(&self) -> Option<Message> {
        self.panel.message().map(|m| m.0)
    }
}

use Part::{Copy, Language, Save, ShowTranslations, Start, Stop, Translate};

#[test]
fn a_whole_text_not_yet_read_says_it_is_preparing() {
    let (mut app, actions) = App::found(Some((100, true)));
    assert_eq!(app.controller.status(), Status::Reading);
    assert_eq!(app.draw(), []);
    assert_eq!(
        app.panel.message(),
        Some((Message::Text("transcript_preparing"), app.panel.list_rect()))
    );
    app.read(&actions, &["one", "two"]);
    app.draw();
    assert_eq!(app.message(), None);
}

#[test]
fn nothing_saved_then_working_then_stopped() {
    let mut app = App::new(None);
    assert_eq!(app.draw(), [(Language, true), (Start, true)]);
    assert_eq!(app.message(), Some(Message::Text("transcript_empty")));

    app.does(Input::Start);
    app.event(SpeechEvent::Phase {
        session: S,
        phase: Phase::Generating,
    });
    app.event(SpeechEvent::Progress {
        session: S,
        percent: 20,
    });
    let actions = app.event(SpeechEvent::Track {
        session: S,
        srt: TEXT.into(),
        language: Some("en".into()),
    });
    app.read(&actions, &["one", "two"]);
    app.does(Input::Playback { position: 12.0 });
    assert_eq!(
        app.draw(),
        [(Stop, true), (Translate, true), (Copy, true), (Save, false)]
    );
    assert_eq!(app.panel.current(), Some(1));
    assert_eq!(
        app.message(),
        Some(Message::Percent("transcript_working", 20))
    );

    app.does(Input::Stop);
    app.event(SpeechEvent::Finished {
        session: S,
        outcome: Ended::Cancelled,
    });
    assert_eq!(
        app.draw(),
        [
            (Language, true),
            (Start, true),
            (Translate, true),
            (Copy, true),
            (Save, true)
        ]
    );
    assert_eq!(
        app.panel.label(Start).map(|l| l.id),
        Some("transcript_continue")
    );

    // A TV plays it: the text stays, nothing can be started.
    app.surroundings(true);
    assert_eq!(app.draw(), [(Translate, false), (Copy, true), (Save, true)]);
    assert_eq!(app.message(), Some(Message::Text("transcript_casting")));
}

#[test]
fn ready_with_a_translation_and_then_casting() {
    let mut app = App::new(Some((100, true)));
    assert_eq!(
        app.draw(),
        [
            (Language, true),
            (Translate, true),
            (Copy, true),
            (Save, true)
        ]
    );
    assert_eq!(app.message(), None);

    app.translate();
    let actions = app.event(SpeechEvent::Translate(TranslateEvent::Track {
        session: S,
        srt: ITALIAN.into(),
    }));
    app.read(&actions, &["uno", "due"]);
    app.event(SpeechEvent::Translate(TranslateEvent::Finished {
        session: S,
        outcome: TOutcome::Complete,
    }));
    let whole = [
        (Language, true),
        (Translate, true),
        (ShowTranslations, true),
        (Copy, true),
        (Save, true),
    ];
    assert_eq!(app.draw(), whole, "another language can be chosen");
    assert!(app.panel.translations_shown());
    assert!(app.panel.translation_rect(0).is_some());
    app.does(Input::ShowTranslations(false));
    app.draw();
    assert!(!app.panel.translations_shown());

    // The whole text is there: the controller does not call it unavailable.
    app.surroundings(true);
    let casting = [
        (Language, false),
        (Translate, false),
        (ShowTranslations, true),
        (Copy, true),
        (Save, true),
    ];
    assert_eq!(app.draw(), casting);
    assert_eq!(app.message(), None);
}

#[test]
fn casting_turns_translate_off_on_a_whole_text() {
    let mut app = App::new(Some((100, true)));
    app.surroundings(true);
    assert_eq!(
        app.draw(),
        [
            (Language, false),
            (Translate, false),
            (Copy, true),
            (Save, true),
        ]
    );
    assert_eq!(app.message(), None);
}
