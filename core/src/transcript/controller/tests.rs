//! Recorded orders of events against the controller. A [`Bench`] holds the application's side of it:
//! the settings and the numbers of the file loads.

use std::path::PathBuf;

use super::*;
use crate::settings::Settings;
use crate::speech::CpuCheck;
use crate::speech::events::ReplySender;
use crate::speech::model_policy::{CpuInfo, GpuInfo, Hardware};
use crate::speech::request::TranslationLookup;
use crate::speech::request::{RecognitionRequest, TranslationRequest};
use crate::speech::run::{
    AskKind, Fail, Lookup, Outcome, Phase, Question, Source, SpeechEvent, TFail, TOutcome, TPhase,
    TranslateEvent,
};
use crate::speech::srt::Cue;

mod random;
#[cfg(feature = "pinned-download")]
mod shared_runner;

const SONG: &str = "/music/a.mp3";
const S: u64 = FIRST_SESSION;
/// The saved text of the file in `Bench`, and of its translation.
const TEXT: &str = "/s/k0.srt";
const ITALIAN: &str = "/s/t0.srt";

struct Bench {
    c: Controller,
    settings: Settings,
    casting: bool,
    deleting: bool,
    file: u64,
    /// The last lookup of a saved translation, while it has no answer.
    lookup: Option<TranslationLookup>,
}

fn media(path: &str) -> Media {
    Media {
        path: path.into(),
        duration: 100.0,
        local: true,
        transcript: true,
        audio_index: Some(0),
    }
}

fn cues(texts: &[&str]) -> Vec<Cue> {
    texts
        .iter()
        .enumerate()
        .map(|(i, t)| Cue::new(10.0 * i as f64, 10.0 * i as f64 + 5.0, *t))
        .collect()
}

/// The actions without the redraws.
fn work(actions: Vec<Action>) -> Vec<Action> {
    actions
        .into_iter()
        .filter(|a| *a != Action::Changed)
        .collect()
}

impl Bench {
    fn new() -> Bench {
        let mut b = Bench {
            c: Controller::new(true),
            settings: Settings::default(),
            casting: false,
            deleting: false,
            file: 0,
            lookup: None,
        };
        b.settings.speech_language = None;
        b.settings.subtitle_languages = vec!["it".into()];
        b.around();
        b
    }

    fn does(&mut self, input: Input<'_>) -> Vec<Action> {
        let actions = work(self.c.on(input));
        for action in &actions {
            if let Action::LookUpTranslation(lookup) = action {
                self.lookup = Some(lookup.clone());
            }
        }
        actions
    }

    fn around(&mut self) -> Vec<Action> {
        let settings = self.settings.clone();
        self.does(Input::Surroundings {
            settings: &settings,
            interface: "en",
            casting: self.casting,
            models_deleting: self.deleting,
        })
    }

    /// Answers the lookup of a saved translation that waits.
    fn answer_lookup(&mut self, srt: Option<&str>, complete: bool) -> Vec<Action> {
        let lookup = self.lookup.take().expect("a lookup");
        self.translated(TranslateEvent::Cached {
            request: lookup.request,
            target: lookup.target,
            srt: srt.map(PathBuf::from),
            complete,
        })
    }

    /// Chooses a language; a saved translation that is looked for first is not there.
    fn choose(&mut self, target: &str) -> Vec<Action> {
        let mut actions = self.does(Input::Translate(target.into()));
        let waits = !actions.iter().any(|a| matches!(a, Action::Translate(_)));
        if waits && self.lookup.is_some() {
            actions.extend(self.answer_lookup(None, false));
        }
        actions
    }

    fn translate(&mut self) -> Vec<Action> {
        self.choose("it")
    }

    fn load(&mut self, media: Media) -> Vec<Action> {
        self.file += 1;
        self.does(Input::Loaded {
            file: self.file,
            media,
        })
    }

    fn event(&mut self, event: SpeechEvent) -> Vec<Action> {
        self.does(Input::Event(event))
    }

    fn translated(&mut self, event: TranslateEvent) -> Vec<Action> {
        self.event(SpeechEvent::Translate(event))
    }

    /// The answer to the lookup of the saved text.
    fn found(&mut self, srt: Option<&str>, percent: u8, complete: bool) -> Vec<Action> {
        let event = SpeechEvent::Cached {
            srt: srt.map(PathBuf::from),
            language: (percent > 0).then(|| "en".into()),
            file: self.file,
            audio_index: 0,
            spoken: self.settings.speech_language.clone(),
            percent,
            complete,
        };
        self.event(event)
    }

    /// Answers the read among `actions` with these lines.
    fn read(&mut self, actions: &[Action], texts: &[&str]) -> Vec<Action> {
        let (request, srt) = actions
            .iter()
            .find_map(|a| match a {
                Action::ReadCues { request, srt } => Some((*request, srt.clone())),
                _ => None,
            })
            .expect("a read");
        self.event(SpeechEvent::Cues {
            request,
            srt,
            cues: cues(texts),
        })
    }

    fn phase(&mut self, session: u64, phase: Phase) -> Vec<Action> {
        self.event(SpeechEvent::Phase { session, phase })
    }

    fn progress(&mut self, session: u64, percent: u8) -> Vec<Action> {
        self.event(SpeechEvent::Progress { session, percent })
    }

    fn text(&mut self, session: u64, srt: &str) -> Vec<Action> {
        self.event(SpeechEvent::Track {
            session,
            srt: srt.into(),
            language: Some("en".into()),
        })
    }

    /// New text of the run `session`, heard as `language`.
    fn heard(&mut self, session: u64, language: Option<&str>) -> Vec<Action> {
        self.event(SpeechEvent::Track {
            session,
            srt: TEXT.into(),
            language: language.map(str::to_string),
        })
    }

    fn finished(&mut self, session: u64, outcome: Outcome) -> Vec<Action> {
        self.event(SpeechEvent::Finished { session, outcome })
    }

    fn translation_ends(&mut self, session: u64, outcome: TOutcome) -> Vec<Action> {
        self.translated(TranslateEvent::Finished { session, outcome })
    }

    /// An audio file is open and nothing is saved for it.
    fn empty() -> Bench {
        let mut b = Bench::new();
        b.load(media(SONG));
        b.found(None, 0, false);
        b
    }

    /// The run `S` recognizes and has given two lines.
    fn working() -> Bench {
        let mut b = Bench::empty();
        b.does(Input::Start);
        b.phase(S, Phase::Generating);
        b.progress(S, 20);
        let read = b.text(S, TEXT);
        b.read(&read, &["one", "two"]);
        b
    }

    /// The whole text is saved, in English.
    fn ready() -> Bench {
        let mut b = Bench::new();
        b.load(media(SONG));
        let read = b.found(Some(TEXT), 100, true);
        b.read(&read, &["one", "two"]);
        b
    }

    fn texts(&self) -> Vec<&str> {
        self.c.lines().iter().map(|l| l.text.as_str()).collect()
    }
}

fn recognition(actions: &[Action]) -> &RecognitionRequest {
    match actions {
        [Action::Recognise(request)] => request,
        other => panic!("not one recognition: {other:?}"),
    }
}

fn translation_request(actions: &[Action]) -> TranslationRequest {
    actions
        .iter()
        .find_map(|a| match a {
            Action::Translate(request) => Some(request.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no translation: {actions:?}"))
}

fn question(translation: bool) -> Question {
    Question {
        text: "download?".into(),
        kind: AskKind::Download,
        translation,
        reply: ReplySender::channel().0,
        stop: Default::default(),
    }
}

const PREPARING: Status = Status::Working {
    phase: Phase::Preparing,
    percent: 0,
};

// ----- starting and stopping

#[test]
fn nothing_starts_by_itself() {
    let mut b = Bench::new();
    assert_eq!(
        b.load(media(SONG)),
        [Action::LookUp(Lookup {
            path: SONG.into(),
            duration: 100.0,
            file: 1,
            audio_index: 0,
            spoken: None,
            variant: None,
        })]
    );
    assert_eq!(b.found(None, 0, false), []);
    assert_eq!(b.does(Input::Playback { position: 3.0 }), []);
    assert_eq!(b.around(), []);
    assert_eq!(b.c.status(), Status::Empty);
    assert_eq!(b.c.translation(), Translation::None);
    assert!(!b.c.busy() && !b.c.can_save());
}

#[test]
fn saved_text_is_shown_on_load() {
    let mut b = Bench::new();
    b.load(media(SONG));
    let read = b.found(Some(TEXT), 100, true);
    assert!(matches!(
        &read[..],
        [Action::ReadCues { srt, .. }, Action::LookUpTranslation(lookup)]
            if srt == &PathBuf::from(TEXT) && lookup.source_tag == "k0" && lookup.target == "it"
                && lookup.path == SONG && lookup.duration == 100.0
    ));
    assert_eq!(b.c.status(), Status::Reading);
    b.read(&read, &["one", "two"]);
    assert_eq!(b.c.status(), Status::Ready);
    assert_eq!(b.texts(), ["one", "two"]);
    assert!(b.c.can_save());
    assert_eq!(b.does(Input::Start), []);
}

#[test]
fn a_saved_translation_is_shown_under_the_text() {
    let mut b = Bench::new();
    b.load(media(SONG));
    let asked = b.found(Some(TEXT), 100, true);
    b.read(&asked, &["one", "two"]);
    let Some(Action::LookUpTranslation(lookup)) = asked.last() else {
        panic!("{asked:?}");
    };
    let read = b.translated(TranslateEvent::Cached {
        request: lookup.request,
        target: "it".into(),
        srt: Some(ITALIAN.into()),
        complete: false,
    });
    assert_eq!(b.c.translation(), Translation::Partial);
    b.read(&read, &["uno", "due"]);
    assert_eq!(b.c.lines()[1].translation.as_deref(), Some("due"));
    assert_eq!(b.texts(), ["one", "two"]);
}

#[test]
fn a_partial_text_is_stopped_with_its_percent() {
    let mut b = Bench::new();
    b.load(media(SONG));
    let read = b.found(Some(TEXT), 40, false);
    b.read(&read, &["one"]);
    assert_eq!(b.c.status(), Status::Stopped { percent: 40 });
    assert_eq!(b.texts(), ["one"]);
    assert!(b.c.can_save());

    // Also when what is done holds no line yet.
    b.load(media("/music/b.mp3"));
    b.found(None, 30, false);
    assert_eq!(b.c.status(), Status::Stopped { percent: 30 });
}

#[test]
fn start_after_stop_asks_for_the_same_entry() {
    let mut b = Bench::empty();
    b.settings.speech_language = Some("en".into());
    b.around();
    b.found(None, 0, false);
    let first = b.does(Input::Start);
    let first = recognition(&first).clone();
    assert_eq!(first.session, S);
    assert_eq!(first.media, PathBuf::from(SONG));
    assert_eq!(first.duration, 100.0);
    assert_eq!(first.audio_index, 0);
    assert_eq!(first.language.as_deref(), Some("en"));
    assert_eq!(first.max_line, Some(400));
    assert_eq!(b.c.status(), PREPARING);
    assert!(b.c.busy());
    assert_eq!(b.does(Input::Start), [], "never two at once");

    b.phase(S, Phase::Generating);
    b.progress(S, 35);
    assert_eq!(
        b.c.status(),
        Status::Working {
            phase: Phase::Generating,
            percent: 35
        }
    );
    assert!(!b.c.can_save());
    assert_eq!(b.does(Input::Stop), [Action::StopRecognition]);
    assert_eq!(b.c.status(), Status::Stopped { percent: 35 });
    assert!(!b.c.busy());

    let again = b.does(Input::Start);
    let again = recognition(&again);
    assert_eq!(again.session, S + 1);
    assert_eq!(
        *again,
        RecognitionRequest {
            session: S + 1,
            ..first
        }
    );
}

#[test]
fn refusing_the_download_goes_back_to_empty() {
    let mut b = Bench::empty();
    b.does(Input::Start);
    let asked = question(false);
    let event = SpeechEvent::Ask {
        session: S,
        question: asked.clone(),
    };
    assert_eq!(b.event(event), [Action::Ask(asked)]);
    assert_eq!(b.finished(S, Outcome::Declined), []);
    assert_eq!(b.c.status(), Status::Empty);
}

#[test]
fn a_start_before_the_lookup_answered_keeps_what_was_saved() {
    let mut b = Bench::new();
    b.load(media(SONG));
    b.does(Input::Start);
    let read = b.found(Some(TEXT), 40, false);
    b.read(&read, &["one"]);
    b.finished(S, Outcome::Declined);
    assert_eq!(b.c.status(), Status::Stopped { percent: 40 });
    assert_eq!(b.texts(), ["one"]);
}

#[test]
fn the_download_shows_its_own_percent_and_leaves_the_text_done() {
    let mut b = Bench::new();
    b.load(media(SONG));
    b.found(None, 30, false);
    b.does(Input::Start);
    let part = crate::speech::install::Part::Model;
    b.phase(S, Phase::Downloading(part));
    b.progress(S, 90);
    assert_eq!(
        b.c.status(),
        Status::Working {
            phase: Phase::Downloading(part),
            percent: 90
        }
    );
    b.does(Input::Stop);
    assert_eq!(b.c.status(), Status::Stopped { percent: 30 });
}

#[test]
fn a_failed_run_keeps_the_text_and_can_be_tried_again() {
    let mut b = Bench::working();
    b.finished(S, Outcome::Failed(Fail::Engine));
    assert_eq!(b.c.status(), Status::Failed(Fail::Engine));
    assert_eq!(b.texts(), ["one", "two"]);
    assert_eq!(recognition(&b.does(Input::Start)).session, S + 1);
    assert_eq!(b.c.status(), PREPARING);
}

#[test]
fn a_run_that_completes_is_ready() {
    let mut b = Bench::working();
    b.finished(S, Outcome::Complete);
    assert_eq!(b.c.status(), Status::Ready);
    assert!(b.c.can_save() && !b.c.busy());
}

#[test]
fn no_speech_is_said() {
    let mut b = Bench::new();
    b.load(media(SONG));
    assert_eq!(b.found(None, 100, true), []);
    assert_eq!(b.c.status(), Status::NoSpeech);
    assert_eq!(b.does(Input::Start), []);
    assert_eq!(b.translate(), []);

    let mut b = Bench::empty();
    b.does(Input::Start);
    b.phase(S, Phase::Generating);
    b.progress(S, 100);
    b.finished(S, Outcome::Complete);
    assert_eq!(b.c.status(), Status::NoSpeech);
}

#[test]
fn a_new_spoken_language_looks_up_its_own_entry() {
    let mut b = Bench::working();
    b.settings.speech_language = Some("es".into());
    assert_eq!(
        b.around(),
        [
            Action::StopRecognition,
            Action::LookUp(Lookup {
                path: SONG.into(),
                duration: 100.0,
                file: 1,
                audio_index: 0,
                spoken: Some("es".into()),
                variant: None,
            })
        ]
    );
    assert_eq!(b.c.lines(), []);
    assert_eq!(b.c.status(), Status::Empty);
    // The late answer for the language left counts for nothing.
    b.settings.speech_language = None;
    let late = b.found(Some(TEXT), 100, true);
    assert_eq!(late, []);
    assert_eq!(b.c.status(), Status::Empty);
}

#[test]
fn another_audio_stream_looks_up_its_own_entry() {
    let mut b = Bench::ready();
    assert_eq!(b.does(Input::AudioStream(Some(0))), []);
    // No stream of the file: the text stays that of the last one.
    assert_eq!(b.does(Input::AudioStream(None)), []);
    assert_eq!(b.texts(), ["one", "two"]);
    let asked = b.does(Input::AudioStream(Some(1)));
    assert!(matches!(&asked[..], [Action::LookUp(l)] if l.audio_index == 1));
    assert_eq!(b.c.lines(), []);
}

// ----- the file and the TV

#[test]
fn another_file_stops_the_run_and_drops_its_lines() {
    let mut b = Bench::working();
    assert_eq!(b.does(Input::Opening { file: 2 }), []);
    // Still the file on screen: its run goes on until the other one is there.
    assert!(b.c.busy());
    let asked = b.load(media("/music/b.mp3"));
    assert!(matches!(
        &asked[..],
        [Action::StopRecognition, Action::LookUp(l)] if l.path == "/music/b.mp3"
    ));
    assert_eq!(b.c.lines(), []);
    assert_eq!(b.c.status(), Status::Empty);
    assert_eq!(b.c.current(), None);
    assert_eq!(b.does(Input::Closed { file: 9 }), []);
    assert_eq!(b.c.status(), Status::Unavailable(Unavailable::NoAudio));
}

#[test]
fn closing_stops_the_run() {
    let mut b = Bench::working();
    assert_eq!(b.does(Input::Closed { file: 2 }), [Action::StopRecognition]);
    assert_eq!(b.c.lines(), []);
    assert_eq!(b.does(Input::Start), []);
}

#[test]
fn a_refused_file_leaves_the_one_playing_as_it_was() {
    let mut b = Bench::new();
    b.load(media(SONG));
    // The answer under way is for the load before.
    assert_eq!(b.does(Input::Opening { file: 2 }), []);
    assert_eq!(b.does(Input::Start), []);
    // Yet another one is on its way.
    assert_eq!(b.does(Input::OpenRefused { loading: true }), []);
    assert_eq!(b.does(Input::Start), []);
    let asked = b.does(Input::OpenRefused { loading: false });
    assert!(matches!(&asked[..], [Action::LookUp(l)] if l.file == 2));
}

#[test]
fn a_late_yes_starts_nothing_for_the_new_file() {
    let mut b = Bench::empty();
    b.does(Input::Start);
    let asked = question(false);
    b.event(SpeechEvent::Ask {
        session: S,
        question: asked,
    });
    let actions = b.load(media("/music/b.mp3"));
    // The run that asked is stopped: the thread takes a yes that comes now for a no.
    assert_eq!(actions[0], Action::StopRecognition);
    assert_eq!(b.phase(S, Phase::Generating), []);
    assert_eq!(b.text(S, TEXT), []);
    assert_eq!(b.finished(S, Outcome::Cancelled), []);
    assert_eq!(
        b.event(SpeechEvent::Ask {
            session: S,
            question: question(false)
        }),
        []
    );
    assert_eq!(b.c.status(), Status::Empty);
    assert!(!b.c.busy());
}

#[test]
fn a_cast_stops_the_run_and_keeps_the_text() {
    let mut b = Bench::working();
    b.casting = true;
    assert_eq!(b.around(), [Action::StopRecognition]);
    assert_eq!(b.c.status(), Status::Unavailable(Unavailable::Casting));
    assert_eq!(b.texts(), ["one", "two"]);
    assert_eq!(b.c.current(), Some(0));
    assert_eq!(b.does(Input::Start), []);
    assert_eq!(b.translate(), []);
    b.casting = false;
    assert_eq!(b.around(), []);
    assert_eq!(b.c.status(), Status::Stopped { percent: 20 });
}

#[test]
fn a_cast_leaves_a_whole_text_ready() {
    let mut b = Bench::ready();
    b.casting = true;
    b.around();
    assert_eq!(b.c.status(), Status::Ready);
    assert_eq!(b.translate(), []);
}

#[test]
fn a_video_makes_it_unavailable() {
    let mut b = Bench::working();
    let video = Media {
        transcript: false,
        ..media("/films/a.mkv")
    };
    assert_eq!(b.load(video), [Action::StopRecognition]);
    assert_eq!(b.c.status(), Status::Unavailable(Unavailable::NoAudio));
    assert_eq!(b.c.lines(), []);
    assert_eq!(b.does(Input::Start), []);
}

#[test]
fn what_cannot_be_read_is_not_looked_up() {
    let cases = [
        (
            Media {
                local: false,
                ..media(SONG)
            },
            Unavailable::NotLocal,
        ),
        (
            Media {
                audio_index: None,
                ..media(SONG)
            },
            Unavailable::NoAudio,
        ),
        (
            Media {
                duration: 0.0,
                ..media(SONG)
            },
            Unavailable::UnknownLength,
        ),
        (
            Media {
                duration: f64::NAN,
                ..media(SONG)
            },
            Unavailable::UnknownLength,
        ),
    ];
    for (media, why) in cases {
        let mut b = Bench::new();
        assert_eq!(b.load(media), []);
        assert_eq!(b.c.status(), Status::Unavailable(why));
        assert_eq!(b.does(Input::Start), []);
    }
}

#[test]
fn a_length_known_later_is_looked_up_then() {
    let mut b = Bench::new();
    b.load(Media {
        duration: 0.0,
        ..media(SONG)
    });
    let update = Input::Loaded {
        file: 1,
        media: media(SONG),
    };
    assert!(matches!(&b.does(update)[..], [Action::LookUp(_)]));
    assert_eq!(b.c.status(), Status::Empty);
}

#[test]
fn a_reload_that_knows_less_keeps_the_length() {
    let mut b = Bench::working();
    let less = Media {
        duration: 0.0,
        ..media(SONG)
    };
    let update = Input::Loaded {
        file: 1,
        media: less,
    };
    assert_eq!(b.does(update), []);
    assert!(matches!(b.c.status(), Status::Working { .. }));
}

#[test]
fn without_an_engine_saved_text_is_still_read() {
    let mut b = Bench::new();
    b.c = Controller::new(false);
    b.around();
    b.load(media(SONG));
    assert_eq!(b.c.status(), Status::Unavailable(Unavailable::NoEngine));
    let read = b.found(Some(TEXT), 40, false);
    b.read(&read, &["one"]);
    assert_eq!(b.texts(), ["one"]);
    assert_eq!(b.does(Input::Start), []);
}

#[test]
fn late_events_of_an_old_run_are_ignored() {
    let mut b = Bench::working();
    b.does(Input::Stop);
    b.does(Input::Start);
    assert_eq!(b.phase(S, Phase::Generating), []);
    assert_eq!(b.progress(S, 90), []);
    assert_eq!(b.text(S, TEXT), []);
    assert_eq!(b.finished(S, Outcome::Failed(Fail::Engine)), []);
    let measured = SpeechEvent::Measured {
        session: S,
        rtf: 3.0,
    };
    assert_eq!(b.event(measured), []);
    assert_eq!(b.c.status(), PREPARING);
}

#[test]
fn an_older_read_does_not_undo_a_newer_one() {
    let mut b = Bench::working();
    let first = b.text(S, TEXT);
    let second = b.text(S, TEXT);
    b.read(&second, &["one", "two", "three"]);
    b.read(&first, &["one"]);
    assert_eq!(b.texts(), ["one", "two", "three"]);
    // A read that failed says nothing about the text.
    let third = b.text(S, TEXT);
    b.read(&third, &[]);
    assert_eq!(b.texts(), ["one", "two", "three"]);
}

#[test]
fn a_shutdown_ends_everything() {
    let mut b = Bench::working();
    assert_eq!(b.does(Input::Shutdown), [Action::StopRecognition]);
    assert_eq!(b.does(Input::Start), []);
    assert_eq!(b.load(media(SONG)), []);
}

// ----- what is drawn

#[test]
fn the_current_line_follows_the_playback() {
    let mut b = Bench::ready();
    assert_eq!(b.c.current(), Some(0));
    assert_eq!(b.c.on(Input::Playback { position: 4.0 }), []);
    assert_eq!(
        b.c.on(Input::Playback { position: 12.0 }),
        [Action::Changed]
    );
    assert_eq!(b.c.current(), Some(1));
    assert_eq!(b.c.on(Input::Playback { position: f64::NAN }), []);
    assert_eq!(b.c.current(), Some(1));
}

#[test]
fn changed_is_said_only_when_something_drawn_did() {
    let mut b = Bench::working();
    let same = SpeechEvent::Progress {
        session: S,
        percent: 20,
    };
    assert_eq!(b.c.on(Input::Event(same)), []);
    let more = SpeechEvent::Progress {
        session: S,
        percent: 21,
    };
    assert_eq!(b.c.on(Input::Event(more)), [Action::Changed]);
    assert_eq!(b.c.on(Input::ShowTranslations(true)), []);
    assert_eq!(b.c.on(Input::ShowTranslations(false)), [Action::Changed]);
    assert!(!b.c.shows_translations());
}

#[test]
fn a_turbo_speed_is_kept() {
    let mut b = Bench::empty();
    b.does(Input::Start);
    let measured = SpeechEvent::Measured {
        session: S,
        rtf: 3.4159,
    };
    assert_eq!(b.event(measured), [Action::KeepTurboSpeed(3.4)]);
}

// ----- translation

#[test]
fn translating_asks_for_the_entry_of_the_text() {
    let mut b = Bench::ready();
    b.does(Input::ShowTranslations(false));
    let actions = b.translate();
    let request = translation_request(&actions);
    assert_eq!(kept(&actions), Some("it"));
    assert_eq!(actions.len(), 2);
    assert_eq!(request.session, S);
    assert!(!request.silent && !request.setup_only && !request.force_calibration);
    assert_eq!(request.media, PathBuf::from(SONG));
    assert_eq!(request.duration, 100.0);
    assert_eq!(request.source, Source::Generated { key: "k0".into() });
    assert_eq!(request.source_tag, "k0");
    assert_eq!(request.target, "it");
    assert_eq!(request.target_name, "Italian");
    assert!(b.c.shows_translations());
    assert!(b.c.busy() && !b.c.can_save());
    assert_eq!(b.translate(), []);

    b.translated(TranslateEvent::Phase {
        session: S,
        phase: TPhase::Translating,
    });
    b.translated(TranslateEvent::Progress {
        session: S,
        percent: 60,
    });
    assert_eq!(
        b.c.translation(),
        Translation::Working {
            phase: TPhase::Translating,
            percent: 60
        }
    );
    let read = b.translated(TranslateEvent::Track {
        session: S,
        srt: ITALIAN.into(),
    });
    b.read(&read, &["uno", "due"]);
    assert_eq!(b.c.lines()[0].translation.as_deref(), Some("uno"));
    b.translation_ends(S, TOutcome::Complete);
    assert_eq!(b.c.translation(), Translation::Ready);
    assert!(b.c.can_save());
    assert_eq!(b.translate(), []);
}

#[test]
fn a_stopped_translation_is_partial_and_goes_on() {
    let mut b = Bench::ready();
    b.translate();
    assert_eq!(b.does(Input::StopTranslation), [Action::StopTranslation]);
    assert_eq!(b.c.translation(), Translation::None);
    b.translate();
    let read = b.translated(TranslateEvent::Track {
        session: S + 1,
        srt: ITALIAN.into(),
    });
    b.read(&read, &["uno"]);
    b.does(Input::StopTranslation);
    assert_eq!(b.c.translation(), Translation::Partial);
    assert_eq!(translation_request(&b.translate()).session, S + 2);
}

#[test]
fn a_refused_translation_leaves_nothing() {
    let mut b = Bench::ready();
    b.translate();
    let asked = question(true);
    let event = SpeechEvent::Ask {
        session: S,
        question: asked.clone(),
    };
    assert_eq!(b.event(event), [Action::Ask(asked)]);
    b.translation_ends(S, TOutcome::Declined);
    assert_eq!(b.c.translation(), Translation::None);
}

#[test]
fn a_failed_translation_says_why_and_can_be_tried_again() {
    let mut b = Bench::ready();
    b.translate();
    b.translation_ends(S, TOutcome::Failed(TFail::Engine));
    assert_eq!(b.c.translation(), Translation::Failed(TFail::Engine));
    assert_eq!(translation_request(&b.translate()).session, S + 1);
}

#[test]
fn translation_follows_a_growing_text() {
    let mut b = Bench::working();
    let request = translation_request(&b.translate());
    assert_eq!(request.source_tag, "k0");
    // Both run; the text grows and only its lines are read again.
    assert!(matches!(&b.text(S, TEXT)[..], [Action::ReadCues { .. }]));
    assert!(b.c.busy());
    // Stopping the recognition leaves the translation to catch up.
    assert_eq!(b.does(Input::Stop), [Action::StopRecognition]);
    assert!(matches!(b.c.translation(), Translation::Working { .. }));
}

#[test]
fn translation_starts_again_after_it_caught_up() {
    let mut b = Bench::working();
    b.translate();
    b.translated(TranslateEvent::Track {
        session: S + 1,
        srt: ITALIAN.into(),
    });
    b.does(Input::Stop);
    b.translation_ends(S + 1, TOutcome::UpTo);
    assert_eq!(b.c.translation(), Translation::Partial);
    b.does(Input::Start);
    b.does(Input::ShowTranslations(false));
    let again = b.text(S + 2, TEXT);
    assert_eq!(translation_request(&again).session, S + 3);
    // Hidden stays hidden: the user did not ask for this restart.
    assert!(!b.c.shows_translations());
    // A translation the user stops does not come back.
    b.does(Input::StopTranslation);
    assert!(matches!(
        &b.text(S + 2, TEXT)[..],
        [Action::ReadCues { .. }]
    ));
}

#[test]
fn a_followed_translation_that_is_stopped_while_it_waits_stays_stopped() {
    let mut b = Bench::working();
    b.translate();
    b.translation_ends(S + 1, TOutcome::UpTo);
    assert_eq!(b.does(Input::StopTranslation), []);
    assert!(matches!(&b.text(S, TEXT)[..], [Action::ReadCues { .. }]));
}

#[test]
fn the_same_language_cannot_be_translated() {
    let mut b = Bench::new();
    b.settings.subtitle_languages = vec!["en".into()];
    b.around();
    b.load(media(SONG));
    let asked = b.found(Some(TEXT), 100, true);
    assert!(matches!(&asked[..], [Action::ReadCues { .. }]));
    assert_eq!(b.c.translation(), Translation::None);
    assert_eq!(b.does(Input::Translate("en".into())), []);

    // Another target: its saved translation is looked for.
    b.settings.subtitle_languages = vec!["fr".into()];
    let asked = b.around();
    assert!(matches!(&asked[..], [Action::LookUpTranslation(l)] if l.target == "fr"));
    assert_eq!(b.c.target(), "fr");
    assert_eq!(b.c.translation(), Translation::None);
}

#[test]
fn another_target_stops_the_translation_and_drops_it() {
    let mut b = Bench::ready();
    b.translate();
    let read = b.translated(TranslateEvent::Track {
        session: S,
        srt: ITALIAN.into(),
    });
    b.read(&read, &["uno", "due"]);
    b.settings.subtitle_languages = vec!["fr".into()];
    let actions = b.around();
    assert!(matches!(
        &actions[..],
        [Action::StopTranslation, Action::LookUpTranslation(l)] if l.target == "fr"
    ));
    assert_eq!(b.c.lines()[0].translation, None);
    assert_eq!(b.texts(), ["one", "two"]);
}

#[test]
fn the_automatic_option_of_subtitles_does_nothing_here() {
    let mut b = Bench::new();
    b.settings.translate_auto = true;
    b.around();
    b.load(media(SONG));
    let asked = b.found(Some(TEXT), 100, true);
    assert!(matches!(
        &asked[..],
        [Action::ReadCues { .. }, Action::LookUpTranslation(_)]
    ));
    b.read(&asked, &["one"]);
    assert_eq!(b.does(Input::Playback { position: 1.0 }), []);
    assert!(!b.c.busy());
}

#[test]
fn a_processor_check_is_kept() {
    let mut b = Bench::ready();
    b.translate();
    let check = CpuCheck {
        cpu: "cpu".into(),
        model: "light".into(),
        secs: 4.0,
        limit: 10.0,
    };
    let calibrated = |persist| TranslateEvent::Calibrated {
        session: S,
        check: Some(check.clone()),
        persist,
    };
    assert_eq!(
        b.translated(calibrated(true)),
        [Action::KeepCpuCheck(check.clone())]
    );
    // One measured under a debug override counts for this session only.
    assert_eq!(b.translated(calibrated(false)), []);
    b.does(Input::StopTranslation);
    let verdicts = translation_request(&b.translate()).verdicts;
    assert_eq!(verdicts.session, Some(check));
}

#[test]
fn a_late_lookup_answer_does_not_undo_a_run_that_is_over() {
    let mut b = Bench::new();
    b.load(media(SONG));
    b.does(Input::Start);
    b.finished(S, Outcome::Complete);
    assert_eq!(b.found(Some(TEXT), 40, false), []);
    assert_eq!(b.c.status(), Status::NoSpeech);

    let mut b = Bench::new();
    b.load(media(SONG));
    b.does(Input::Start);
    b.phase(S, Phase::Generating);
    b.progress(S, 60);
    b.does(Input::Stop);
    assert_eq!(b.found(Some(TEXT), 40, false), []);
    assert_eq!(b.c.status(), Status::Stopped { percent: 60 });
}

#[test]
fn nothing_starts_while_the_models_are_deleted() {
    let mut b = Bench::empty();
    b.deleting = true;
    b.around();
    assert_eq!(b.does(Input::Start), [Action::ModelsBusy]);
    b.deleting = false;
    b.around();
    assert_eq!(recognition(&b.does(Input::Start)).session, S);

    let mut b = Bench::ready();
    b.deleting = true;
    b.around();
    assert_eq!(b.translate(), [Action::ModelsBusy]);
    // Nothing to do anyway: nothing to say.
    assert_eq!(b.does(Input::Start), []);

    // A translation that waits for text goes on after the deletion.
    let mut b = Bench::working();
    b.translate();
    b.translation_ends(S + 1, TOutcome::UpTo);
    b.deleting = true;
    b.around();
    assert!(matches!(&b.text(S, TEXT)[..], [Action::ReadCues { .. }]));
    b.deleting = false;
    b.around();
    assert_eq!(translation_request(&b.text(S, TEXT)).session, S + 2);
}

#[test]
fn a_language_that_settles_as_the_target_stops_the_translation() {
    let mut b = Bench::empty();
    b.does(Input::Start);
    b.phase(S, Phase::Generating);
    b.heard(S, None);
    b.translate();
    let actions = b.heard(S, Some("it"));
    assert!(matches!(
        &actions[..],
        [Action::ReadCues { .. }, Action::StopTranslation]
    ));
    assert_eq!(b.c.translation(), Translation::None);
    assert!(b.c.can_translate(), "another language can be chosen");
    assert_eq!(b.does(Input::Translate("it".into())), []);
}

/// A translation into Italian is dropped because the run `S` heard Italian.
fn dropped_for_its_language() -> Bench {
    let mut b = Bench::empty();
    b.does(Input::Start);
    b.phase(S, Phase::Generating);
    b.heard(S, None);
    b.translate();
    b.heard(S, Some("it"));
    assert_eq!(b.c.translation(), Translation::None);
    b
}

fn translates(actions: &[Action]) -> bool {
    actions.iter().any(|a| matches!(a, Action::Translate(_)))
}

#[test]
fn a_translation_dropped_for_its_language_comes_back_when_it_changes() {
    let mut b = dropped_for_its_language();
    assert!(!translates(&b.heard(S, Some("it"))), "still the target");
    let again = b.heard(S, Some("es"));
    assert_eq!(translation_request(&again).session, S + 2);
    assert!(matches!(b.c.translation(), Translation::Working { .. }));

    // While it waits it uses no model.
    let mut b = dropped_for_its_language();
    b.finished(S, Outcome::Complete);
    assert!(!b.c.busy());
}

#[test]
fn what_ends_a_translation_also_ends_its_wait_for_another_language() {
    // A Stop, with the run that would bring the other language.
    let mut b = dropped_for_its_language();
    b.does(Input::Stop);
    b.does(Input::Start);
    assert!(!translates(&b.heard(S + 2, Some("es"))), "stop");

    let mut b = dropped_for_its_language();
    b.does(Input::StopTranslation);
    assert!(
        !translates(&b.heard(S, Some("es"))),
        "stop of the translation"
    );

    let mut b = dropped_for_its_language();
    b.casting = true;
    b.around();
    b.casting = false;
    b.around();
    b.does(Input::Start);
    assert!(!translates(&b.heard(S + 2, Some("es"))), "cast");

    let mut b = dropped_for_its_language();
    b.settings.subtitle_languages = vec!["fr".into()];
    b.around();
    assert!(!translates(&b.heard(S, Some("es"))), "target");

    for change in ["file", "stream", "spoken language"] {
        let mut b = dropped_for_its_language();
        match change {
            "file" => drop(b.load(media("/music/b.mp3"))),
            "stream" => drop(b.does(Input::AudioStream(Some(1)))),
            _ => {
                b.settings.speech_language = Some("es".into());
                b.around();
            }
        }
        b.does(Input::Start);
        assert!(!translates(&b.heard(S + 2, Some("es"))), "{change}");
    }
}

#[test]
fn another_target_ends_the_wait_of_a_translation_that_caught_up() {
    let mut b = Bench::working();
    b.translate();
    b.translation_ends(S + 1, TOutcome::UpTo);
    b.settings.subtitle_languages = vec!["fr".into()];
    b.around();
    assert!(!translates(&b.text(S, TEXT)));
}

#[test]
fn translate_is_known_to_be_possible_or_not() {
    let b = Bench::empty();
    assert!(!b.c.can_translate(), "no text");
    let mut b2 = Bench::ready();
    assert!(b2.c.can_translate());
    b2.casting = true;
    assert_eq!(
        b2.c.on(Input::Surroundings {
            settings: &b2.settings,
            interface: "en",
            casting: true,
            models_deleting: false,
        }),
        [Action::Changed]
    );
    assert!(!b2.c.can_translate());
    b2.casting = false;
    b2.around();
    b2.translate();
    assert!(!b2.c.can_translate(), "running");
    b2.translation_ends(S, TOutcome::Complete);
    assert!(b2.c.can_translate(), "done: another language");
}

#[test]
fn a_translation_that_waits_still_keeps_the_models() {
    let mut b = Bench::working();
    b.translate();
    b.translated(TranslateEvent::Phase {
        session: S + 1,
        phase: TPhase::Waiting,
    });
    b.finished(S, Outcome::Complete);
    assert!(b.c.busy(), "it goes on in a moment");
    b.translation_ends(S + 1, TOutcome::Complete);
    assert!(!b.c.busy());
}

// ----- the shared parts

#[test]
fn events_reach_their_owner() {
    let hardware = std::sync::Arc::new(Hardware {
        cpu: CpuInfo {
            name: "Test CPU".into(),
            logical: 8,
            avx2: true,
            ram_total: 1 << 34,
        },
        gpu: GpuInfo::none(),
    });
    let of_a_run = |session| -> Vec<SpeechEvent> {
        let translate = SpeechEvent::Translate;
        vec![
            SpeechEvent::Phase {
                session,
                phase: Phase::Preparing,
            },
            SpeechEvent::Progress {
                session,
                percent: 1,
            },
            SpeechEvent::Track {
                session,
                srt: TEXT.into(),
                language: None,
            },
            SpeechEvent::Measured { session, rtf: 1.0 },
            SpeechEvent::Finished {
                session,
                outcome: Outcome::Complete,
            },
            SpeechEvent::Ask {
                session,
                question: question(false),
            },
            translate(TranslateEvent::Phase {
                session,
                phase: TPhase::Preparing,
            }),
            translate(TranslateEvent::Progress {
                session,
                percent: 1,
            }),
            translate(TranslateEvent::Calibrating { session }),
            translate(TranslateEvent::Calibrated {
                session,
                check: None,
                persist: false,
            }),
            translate(TranslateEvent::Covered {
                session,
                ranges: Vec::new(),
            }),
            translate(TranslateEvent::Track {
                session,
                srt: TEXT.into(),
            }),
            translate(TranslateEvent::Finished {
                session,
                outcome: TOutcome::Complete,
            }),
            translate(TranslateEvent::Source {
                session,
                file: 1,
                source: Err("gone".into()),
            }),
        ]
    };
    for (session, expected) in [(1, Owner::Subtitles), (S, Owner::Transcript)] {
        for event in of_a_run(session) {
            assert_eq!(owner(&event), expected, "{event:?}");
        }
    }
    let translate = SpeechEvent::Translate;
    let of_none = [
        SpeechEvent::Cached {
            srt: None,
            language: None,
            file: 1,
            audio_index: 0,
            spoken: None,
            percent: 0,
            complete: false,
        },
        SpeechEvent::Cues {
            request: S,
            srt: TEXT.into(),
            cues: Vec::new(),
        },
        SpeechEvent::TrackAdded { file: 1, id: None },
        SpeechEvent::DeleteAnswer(true),
        SpeechEvent::ModelsDeleted(true),
        translate(TranslateEvent::ModelsChanged),
        translate(TranslateEvent::TrackAdded { file: 1, id: None }),
        translate(TranslateEvent::Cached {
            request: S,
            target: "it".into(),
            srt: None,
            complete: false,
        }),
        translate(TranslateEvent::LookupAbandoned { request: S }),
        translate(TranslateEvent::Hardware {
            hardware,
            definitive: true,
        }),
        translate(TranslateEvent::Local {
            request: 1,
            local: crate::speech::runner::Local {
                unavailable: false,
                ready: true,
                calibrates: false,
                definitive: true,
                passing: false,
            },
        }),
        translate(TranslateEvent::Answered {
            id: 1,
            yes: true,
            never: false,
        }),
        translate(TranslateEvent::CredentialsCleaned),
    ];
    for event in of_none {
        assert_eq!(owner(&event), Owner::Both, "{event:?}");
    }
}

// ----- following the text while it grows

/// The run `S` recognizes and its translation has caught up with it, at 60.
fn following() -> Bench {
    let mut b = Bench::working();
    b.translate();
    b.translated(TranslateEvent::Progress {
        session: S + 1,
        percent: 60,
    });
    b.translated(TranslateEvent::Track {
        session: S + 1,
        srt: ITALIAN.into(),
    });
    b.translation_ends(S + 1, TOutcome::UpTo);
    b
}

const FOLLOWING: Translation = Translation::Working {
    phase: TPhase::Waiting,
    percent: 60,
};

#[test]
fn a_followed_translation_is_shown_at_work_and_can_be_stopped() {
    let mut b = following();
    assert_eq!(b.c.translation(), FOLLOWING);
    assert!(!b.c.can_translate());
    assert!(!translates(&b.translate()), "it follows already");

    assert!(b.does(Input::StopTranslation).is_empty(), "no run to stop");
    assert_eq!(b.c.translation(), Translation::Partial);
    assert!(b.c.can_translate());
    assert!(!translates(&b.text(S, TEXT)));
}

#[test]
fn with_the_recognition_stopped_a_followed_translation_is_partial() {
    let mut b = following();
    b.does(Input::Stop);
    assert_eq!(b.c.translation(), Translation::Partial);
    assert!(!b.c.busy());

    b.does(Input::Start);
    assert_eq!(b.c.translation(), FOLLOWING);
}

#[test]
fn a_translation_waiting_for_text_is_busy_until_its_run_ends() {
    let mut b = Bench::working();
    b.translate();
    b.translated(TranslateEvent::Phase {
        session: S + 1,
        phase: TPhase::Waiting,
    });
    b.does(Input::Stop);
    assert!(b.c.busy(), "the run of the translation is still there");
    b.translation_ends(S + 1, TOutcome::UpTo);
    assert!(!b.c.busy(), "what waits to be followed uses no model");
}

#[test]
fn a_followed_translation_ends_with_the_recognition_that_adds_no_line() {
    let mut b = following();
    let last = b.finished(S, Outcome::Complete);
    assert_eq!(translation_request(&last).session, S + 2);
    b.translation_ends(S + 2, TOutcome::Complete);
    assert_eq!(b.c.translation(), Translation::Ready);
}

// ----- a saved text that cannot be read

#[test]
fn a_saved_text_being_read_is_not_ready_yet() {
    let mut b = Bench::new();
    b.load(media(SONG));
    let read = b.found(Some(TEXT), 100, true);
    assert_eq!(b.c.status(), Status::Reading);
    b.read(&read, &["one"]);
    assert_eq!(b.c.status(), Status::Ready);

    // While more of it comes, the lines held stay.
    let mut b = Bench::working();
    b.text(S, TEXT);
    b.does(Input::Stop);
    assert_eq!(b.c.status(), Status::Stopped { percent: 20 });
}

#[test]
fn a_saved_text_that_cannot_be_read_is_as_if_nothing_were_saved() {
    for (percent, complete) in [(100, true), (40, false)] {
        let mut b = Bench::new();
        b.load(media(SONG));
        let read = b.found(Some(TEXT), percent, complete);
        b.read(&read, &[]);
        assert_eq!(b.c.status(), Status::Empty, "{percent}");
        assert_eq!(b.c.translation(), Translation::None);
        assert!(!b.c.can_translate());
        let start = b.does(Input::Start);
        assert_eq!(recognition(&start).session, S);
    }
}

#[test]
fn an_unread_text_does_not_pass_for_a_text_without_speech() {
    // The run finds the whole file saved and ends before its text is read.
    let mut b = Bench::empty();
    b.does(Input::Start);
    let read = b.text(S, TEXT);
    b.finished(S, Outcome::Complete);
    assert_eq!(b.c.status(), Status::Reading);
    b.read(&read, &[]);
    assert_eq!(b.c.status(), Status::Empty);

    // The read fails while the run is still at work.
    let mut b = Bench::empty();
    b.does(Input::Start);
    let read = b.text(S, TEXT);
    b.read(&read, &[]);
    b.finished(S, Outcome::Complete);
    assert_eq!(b.c.status(), Status::Empty);

    // A run that failed still says so.
    let mut b = Bench::empty();
    b.does(Input::Start);
    let read = b.text(S, TEXT);
    b.read(&read, &[]);
    b.finished(S, Outcome::Failed(Fail::Engine));
    assert_eq!(b.c.status(), Status::Failed(Fail::Engine));
}

/// `Bench::ready` with a complete saved translation, and the read of it.
fn saved_translation() -> (Bench, Vec<Action>) {
    let mut b = Bench::new();
    b.load(media(SONG));
    let asked = b.found(Some(TEXT), 100, true);
    b.read(&asked, &["one", "two"]);
    let Some(Action::LookUpTranslation(lookup)) = asked.last() else {
        panic!("{asked:?}");
    };
    let read = b.translated(TranslateEvent::Cached {
        request: lookup.request,
        target: "it".into(),
        srt: Some(ITALIAN.into()),
        complete: true,
    });
    (b, read)
}

#[test]
fn a_saved_translation_that_cannot_be_read_can_be_asked_again() {
    let (mut b, read) = saved_translation();
    let after = b.read(&read, &[]);
    assert_eq!(after, [], "nothing is looked for or started by itself");
    assert_eq!(b.c.translation(), Translation::None);
    assert!(b.c.can_translate());
    assert_eq!(b.texts(), ["one", "two"]);
    assert!(translates(&b.translate()));

    // The run that serves the same file ends before it is read, and it still cannot be.
    let session = S;
    let read = b.translated(TranslateEvent::Track {
        session,
        srt: ITALIAN.into(),
    });
    b.translation_ends(session, TOutcome::Complete);
    assert_eq!(b.c.translation(), Translation::Ready, "being read");
    assert_eq!(b.read(&read, &[]), []);
    assert_eq!(b.c.translation(), Translation::None);
    assert!(b.c.can_translate());
}

#[test]
fn a_translation_that_fails_to_be_read_while_it_runs_waits_for_its_run() {
    let mut b = Bench::ready();
    b.translate();
    let read = b.translated(TranslateEvent::Track {
        session: S,
        srt: ITALIAN.into(),
    });
    b.read(&read, &[]);
    assert!(matches!(b.c.translation(), Translation::Working { .. }));
    b.translation_ends(S, TOutcome::Complete);
    assert_eq!(b.c.translation(), Translation::None);
    assert!(b.c.can_translate());
}

// ----- the language of the translation

/// The saved text of `Bench::ready`, with the lookup of its translation answered: nothing is saved.
fn untranslated() -> Bench {
    let mut b = Bench::ready();
    b.answer_lookup(None, false);
    b
}

fn kept(actions: &[Action]) -> Option<&str> {
    actions.iter().find_map(|a| match a {
        Action::KeepTranscriptLanguage(code) => Some(code.as_str()),
        _ => None,
    })
}

#[test]
fn without_a_choice_the_target_is_the_one_of_the_subtitles() {
    for (preferred, target, name) in [
        (vec!["fr"], "fr", "French"),
        (vec!["pt"], "pt-BR", "Brazilian Portuguese"),
        (vec!["zh"], "zh-Hans", "Simplified Chinese"),
        (vec!["nl"], "nl", "Dutch"),
        (vec![], "en", "English"),
    ] {
        let mut b = Bench::ready();
        b.settings.speech_language = Some("sv".into());
        b.settings.subtitle_languages = preferred.iter().map(|l| l.to_string()).collect();
        b.around();
        assert_eq!(b.c.target(), target, "{name}");
    }
    let mut b = untranslated();
    b.settings.subtitle_languages = vec!["pt".into()];
    b.around();
    let lookup = b.lookup.clone().unwrap();
    assert_eq!(lookup.target, "pt-BR");
    let actions = b.choose("pt-BR");
    let request = translation_request(&actions);
    assert_eq!(request.target, "pt-BR");
    assert_eq!(request.target_name, "Brazilian Portuguese");
}

#[test]
fn a_chosen_language_is_kept_and_holds_for_the_next_file() {
    let mut b = untranslated();
    let actions = b.choose("fr");
    assert_eq!(kept(&actions), Some("fr"));
    assert_eq!(translation_request(&actions).target, "fr");
    assert_eq!(b.c.target(), "fr");

    b.settings.transcript_language = Some("fr".into());
    b.around();
    assert!(
        matches!(b.c.translation(), Translation::Working { .. }),
        "kept as said"
    );
    b.load(media("/music/b.mp3"));
    let asked = b.found(Some(TEXT), 100, true);
    assert_eq!(b.lookup.as_ref().unwrap().target, "fr");
    b.read(&asked, &["one"]);
    b.settings.subtitle_languages = vec!["de".into()];
    b.around();
    assert_eq!(b.c.target(), "fr", "the choice is above the preference");
}

#[test]
fn a_kept_value_that_is_no_target_counts_for_nothing() {
    for value in ["xx", "", "nl", "zh-Hant"] {
        let mut b = Bench::ready();
        b.settings.transcript_language = Some(value.into());
        b.around();
        assert_eq!(b.c.target(), "it", "{value}");
    }
    for (value, target) in [("pt", "pt-BR"), ("zh", "zh-Hans"), ("PT-br", "pt-BR")] {
        let mut b = Bench::ready();
        b.settings.transcript_language = Some(value.into());
        b.around();
        assert_eq!(b.c.target(), target, "{value}");
    }
    let mut b = untranslated();
    assert_eq!(b.does(Input::Translate("nl".into())), [], "not offered");
}

#[test]
fn another_language_after_a_complete_one_and_back_is_served_from_the_cache() {
    let mut b = untranslated();
    b.translate();
    let read = b.translated(TranslateEvent::Track {
        session: S,
        srt: ITALIAN.into(),
    });
    b.read(&read, &["uno", "due"]);
    b.translation_ends(S, TOutcome::Complete);
    assert!(b.c.can_translate(), "another language can be asked for");

    let actions = b.choose("fr");
    assert_eq!(translation_request(&actions).target, "fr");
    assert_eq!(
        b.c.lines()[0].translation,
        None,
        "the Italian lines are gone"
    );
    b.translation_ends(S + 1, TOutcome::Complete);

    let asked = b.does(Input::Translate("it".into()));
    assert!(!translates(&asked), "looked for first");
    assert!(matches!(b.c.translation(), Translation::Working { .. }));
    assert!(!b.c.can_translate());
    assert!(!b.c.busy(), "a lookup uses no model");
    let read = b.answer_lookup(Some(ITALIAN), true);
    assert!(!translates(&read), "no second run");
    b.read(&read, &["uno", "due"]);
    assert_eq!(b.c.translation(), Translation::Ready);
    assert_eq!(b.c.lines()[0].translation.as_deref(), Some("uno"));
}

#[test]
fn a_saved_part_is_shown_and_goes_on() {
    let mut b = untranslated();
    b.does(Input::Translate("fr".into()));
    let actions = b.answer_lookup(Some("/s/t1.srt"), false);
    assert_eq!(translation_request(&actions).target, "fr");
    assert!(actions.iter().any(|a| matches!(a, Action::ReadCues { .. })));
}

#[test]
fn choosing_the_language_already_complete_only_shows_it() {
    let (mut b, read) = saved_translation();
    b.read(&read, &["uno", "due"]);
    b.does(Input::ShowTranslations(false));
    let actions = b.choose("it");
    assert!(!translates(&actions));
    assert_eq!(kept(&actions), Some("it"), "it was chosen");
    assert!(b.c.shows_translations());
}

#[test]
fn the_language_of_the_audio_is_not_a_choice() {
    let mut b = untranslated();
    assert_eq!(b.c.audio_language(), Some("en"));
    assert_eq!(b.does(Input::Translate("en".into())), []);
    // Also when it is the default: the button is there for the others.
    b.settings.subtitle_languages = vec!["en".into()];
    b.around();
    assert_eq!(b.c.translation(), Translation::None);
    assert!(b.c.can_translate());
    assert_eq!(translation_request(&b.choose("fr")).target, "fr");
}

#[test]
fn a_chosen_language_follows_the_text_as_it_grows() {
    let mut b = Bench::working();
    assert_eq!(translation_request(&b.choose("fr")).target, "fr");
    b.translation_ends(S + 1, TOutcome::UpTo);
    assert_eq!(translation_request(&b.text(S, TEXT)).target, "fr");
}

#[test]
fn a_chosen_language_that_seems_to_be_the_audio_one_waits() {
    // Heard while the run is at work.
    let mut b = Bench::empty();
    b.does(Input::Start);
    b.heard(S, None);
    b.choose("es");
    b.heard(S, Some("es"));
    assert_eq!(b.c.translation(), Translation::None);
    assert_eq!(translation_request(&b.heard(S, Some("fr"))).target, "es");

    // Heard while the saved translation is still looked for.
    let mut b = Bench::empty();
    b.does(Input::Start);
    b.heard(S, None);
    b.does(Input::Translate("es".into()));
    b.heard(S, Some("es"));
    assert!(!translates(&b.answer_lookup(None, false)));
    assert_eq!(translation_request(&b.heard(S, Some("fr"))).target, "es");
}

#[test]
fn a_choice_that_still_waits_can_be_stopped() {
    for stop in ["translation", "cast", "file"] {
        let mut b = Bench::ready();
        b.does(Input::Translate("it".into()));
        let lookup = b.lookup.take().unwrap();
        match stop {
            "translation" => drop(b.does(Input::StopTranslation)),
            "cast" => {
                b.casting = true;
                drop(b.around());
                b.casting = false;
                drop(b.around());
            }
            _ => drop(b.load(media("/music/b.mp3"))),
        }
        let answer = TranslateEvent::Cached {
            request: lookup.request,
            target: lookup.target,
            srt: None,
            complete: false,
        };
        assert!(!translates(&b.translated(answer)), "{stop}");
    }
    // A lookup that is lost does not hold the choice back.
    let mut b = Bench::ready();
    b.does(Input::Translate("it".into()));
    let request = b.lookup.take().unwrap().request;
    let actions = b.translated(TranslateEvent::LookupAbandoned { request });
    assert_eq!(translation_request(&actions).target, "it");
}

#[test]
fn choosing_the_language_that_was_stopped_or_failed_goes_on() {
    for outcome in [None, Some(TOutcome::Failed(TFail::Engine))] {
        let mut b = untranslated();
        b.choose("fr");
        match outcome {
            None => drop(b.does(Input::StopTranslation)),
            Some(outcome) => drop(b.translation_ends(S, outcome)),
        }
        let again = b.does(Input::Translate("fr".into()));
        assert_eq!(translation_request(&again).session, S + 1);
        assert_eq!(kept(&again), None, "it is the choice already");
    }
}

// ----- what is said, and from where the percent starts

fn said(actions: &[Action]) -> Vec<&str> {
    actions
        .iter()
        .filter_map(|a| match a {
            Action::Announce(id) => Some(*id),
            _ => None,
        })
        .collect()
}

#[test]
fn a_run_that_ends_whole_says_so() {
    let mut b = Bench::working();
    assert_eq!(said(&b.finished(S, Outcome::Complete)), ["transcript_done"]);
    b.translate();
    let ended = b.translation_ends(S + 1, TOutcome::Complete);
    assert_eq!(said(&ended), ["transcript_translation_done"]);
}

#[test]
fn what_does_not_end_whole_or_was_only_read_says_nothing() {
    for outcome in [
        Outcome::Cancelled,
        Outcome::Declined,
        Outcome::Failed(Fail::Engine),
    ] {
        let mut b = Bench::working();
        assert!(said(&b.finished(S, outcome)).is_empty(), "{outcome:?}");
    }
    // Nothing was said in the file: the panel says that itself.
    let mut b = Bench::empty();
    b.does(Input::Start);
    assert!(said(&b.finished(S, Outcome::Complete)).is_empty());
    for outcome in [
        TOutcome::UpTo,
        TOutcome::Cancelled,
        TOutcome::Failed(TFail::Engine),
    ] {
        let mut b = Bench::working();
        b.translate();
        assert!(
            said(&b.translation_ends(S + 1, outcome)).is_empty(),
            "{outcome:?}"
        );
    }
    let (mut b, read) = saved_translation();
    assert!(said(&b.read(&read, &["uno", "due"])).is_empty());
}

#[test]
fn a_run_that_goes_on_starts_from_what_is_done() {
    let mut b = Bench::new();
    b.load(media(SONG));
    let read = b.found(Some(TEXT), 40, false);
    b.read(&read, &["one"]);
    b.does(Input::Start);
    b.phase(S, Phase::Preparing);
    b.phase(S, Phase::Generating);
    assert_eq!(
        b.c.status(),
        Status::Working {
            phase: Phase::Generating,
            percent: 40
        }
    );
}

#[test]
fn another_spoken_language_is_another_text_and_the_first_comes_back() {
    let mut b = Bench::ready();
    b.settings.speech_language = Some("it".into());
    let asked = b.around();
    assert!(matches!(&asked[..], [Action::LookUp(l)] if l.spoken.as_deref() == Some("it")));
    b.found(None, 0, false);
    assert_eq!(b.c.status(), Status::Empty);
    assert!(b.texts().is_empty());
    assert_eq!(
        recognition(&b.does(Input::Start)).language.as_deref(),
        Some("it")
    );

    b.settings.speech_language = None;
    b.around();
    let read = b.found(Some(TEXT), 100, true);
    b.read(&read, &["one", "two"]);
    assert_eq!(b.c.status(), Status::Ready);
    assert_eq!(b.texts(), ["one", "two"]);
}

// ----- what can be done while a file is opened, a TV plays or the models are deleted

#[test]
fn recognition_can_start_only_with_an_engine_here_and_no_file_being_opened() {
    let mut b = Bench::ready();
    assert!(b.c.can_recognise());
    b.does(Input::Opening { file: 2 });
    assert!(!b.c.can_recognise(), "opening");
    b.does(Input::OpenRefused { loading: false });
    assert!(b.c.can_recognise());
    b.casting = true;
    b.around();
    assert!(!b.c.can_recognise(), "casting");
    assert!(!Controller::new(false).can_recognise(), "no engine");
}

/// A language chosen while its saved copy is still looked up.
fn chosen_and_looked_up() -> Bench {
    let mut b = Bench::ready();
    assert!(!translates(&b.does(Input::Translate("it".into()))));
    b
}

#[test]
fn a_choice_waits_for_the_file_that_was_being_opened() {
    let mut b = chosen_and_looked_up();
    b.does(Input::Opening { file: 2 });
    assert!(!translates(&b.answer_lookup(None, false)));
    assert!(matches!(b.c.translation(), Translation::Working { .. }));
    assert!(translates(&b.does(Input::OpenRefused { loading: false })));
}

#[test]
fn a_choice_that_finds_the_models_being_deleted_says_so_and_ends() {
    let mut b = chosen_and_looked_up();
    b.deleting = true;
    b.around();
    let answered = b.answer_lookup(None, false);
    assert!(answered.contains(&Action::ModelsBusy), "{answered:?}");
    assert!(!translates(&answered));
    assert_eq!(b.c.translation(), Translation::None);
    b.deleting = false;
    assert!(!translates(&b.around()));
}

#[test]
fn nothing_is_saved_while_a_choice_is_looked_up() {
    let b = chosen_and_looked_up();
    assert!(!b.c.can_save());
}
