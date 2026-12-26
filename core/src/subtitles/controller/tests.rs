//! Recorded orders of events against the controller. A [`Bench`] holds the application's side of it: the
//! settings, the playback and the numbers of the file loads; what the controller asks for is compared
//! in short words (see [`word`]).

use super::*;
use crate::speech::events::ReplySender;
use crate::speech::install::Part;
use crate::speech::model_policy::{CpuInfo, GpuInfo};
use crate::speech::run::{AskKind, Fail, Question, TOutcome};
use crate::speech::runner::Local;
use crate::speech::source::TrackSource;
use crate::speech::{TranslationChoice, TranslationModel};

mod automatic;
mod random;
mod translation;

const FILM: &str = "/films/a.mkv";

struct Bench {
    c: Controller,
    settings: Settings,
    casting: bool,
    panel_open: bool,
    models_in_use: bool,
    file: u64,
    path: Option<String>,
    audio: Option<i64>,
    subtitle: Option<i64>,
    position: f64,
}

fn track(id: i64, kind: TrackKind, lang: Option<&str>) -> Track {
    Track {
        id,
        kind,
        title: None,
        lang: lang.map(str::to_string),
        codec: Some("subrip".into()),
        default: false,
        forced: false,
        external: false,
        albumart: false,
        image: false,
    }
}

/// Two audio streams (English, Italian; ids 1 and 2) and an English subtitle (id 1).
fn tracks() -> Vec<Track> {
    vec![
        track(1, TrackKind::Audio, Some("eng")),
        track(2, TrackKind::Audio, Some("ita")),
        track(1, TrackKind::Subtitle, Some("eng")),
    ]
}

/// The same with the subtitles `ids` added to the player since.
fn with_added(ids: &[i64]) -> Vec<Track> {
    let mut all = tracks();
    all.extend(ids.iter().map(|&id| track(id, TrackKind::Subtitle, None)));
    all
}

/// An action in short.
fn word(action: &Action) -> String {
    let file = |p: &PathBuf| p.file_name().unwrap().to_string_lossy().into_owned();
    match action {
        Action::Work(work) => match work {
            Work::Generate { request: r, .. } => {
                format!("generate {} of stream {}", r.session, r.audio_index)
            }
            Work::Translate { request: r, .. } => format!(
                "translate {}{}{}{}",
                r.session,
                if r.setup_only { " setup" } else { "" },
                if r.silent { " silent" } else { "" },
                if r.force_calibration {
                    " measuring"
                } else {
                    ""
                },
            ),
            Work::StopGeneration => "stop generation".into(),
            Work::StopTranslation => "stop translation".into(),
            Work::DeleteModels => "delete models".into(),
            Work::LookUp(l) => format!("look up stream {}", l.audio_index),
            Work::LookUpTranslation(l) => format!("look up {} {}", l.target, l.source_tag),
            Work::ReadHardware => "read hardware".into(),
            Work::ProbeEngine { .. } => "probe".into(),
        },
        Action::Player(work) => match work {
            PlayerWork::Swap {
                title,
                remove,
                add,
                select,
                ..
            } => {
                let gone: Vec<String> = remove.iter().map(file).collect();
                format!(
                    "{}add {} as {title:?}{}",
                    match gone.is_empty() {
                        true => String::new(),
                        false => format!("remove {}, ", gone.join(" and ")),
                    },
                    file(add),
                    if *select { ", selected" } else { "" },
                )
            }
            PlayerWork::FindSource { session, track, .. } => {
                format!("find source of {track} for {session}")
            }
            PlayerWork::FindSaved { track, .. } => format!("find saved of {track}"),
            PlayerWork::ShowSubtitles(true) => "show subtitles".into(),
            PlayerWork::ShowSubtitles(false) => "hide subtitles".into(),
        },
        Action::Notice(notice) => format!("{notice:?}"),
        Action::Save(change) => format!("save {change:?}"),
        Action::RefreshSettings => "refresh settings".into(),
        Action::Ask(question) => format!("ask {}", question.text),
        Action::AskAutomatic { id, source, target } => format!("offer {id} {source} {target}"),
        Action::WithdrawQuestion { id } => format!("withdraw {id}"),
        Action::ConfirmDelete => "confirm delete".into(),
        Action::Working(on) => format!("working {on}"),
    }
}

impl Bench {
    /// An application that just started, in Italian, with nothing loaded.
    fn new() -> Bench {
        let settings = Settings {
            subtitle_languages: vec!["it".into()],
            translate_never_ask: true,
            ..Settings::default()
        };
        Bench {
            c: Controller::new(Abilities {
                recognition: true,
                measuring: false,
            }),
            settings,
            casting: false,
            panel_open: false,
            models_in_use: false,
            file: 0,
            path: None,
            audio: None,
            subtitle: None,
            position: 0.0,
        }
    }

    /// Reports the surroundings, then `input`, and gives everything asked for.
    fn on(&mut self, input: Input) -> Vec<Action> {
        let mut actions = self.c.on(Input::Surroundings(Surroundings {
            settings: &self.settings,
            interface: "it",
            casting: self.casting,
            panel_open: self.panel_open,
            models_in_use: self.models_in_use,
        }));
        actions.extend(self.c.on(input));
        for action in &actions {
            if let Action::Save(change) = action {
                change.clone().apply(&mut self.settings);
            }
        }
        actions
    }

    fn does(&mut self, input: Input) -> Vec<String> {
        self.on(input).iter().map(word).collect()
    }

    fn event(&mut self, event: SpeechEvent) -> Vec<String> {
        self.does(Input::Event(event))
    }

    fn translate(&mut self, event: TranslateEvent) -> Vec<String> {
        self.event(SpeechEvent::Translate(event))
    }

    fn opening(&mut self) -> Vec<String> {
        self.file += 1;
        let file = self.file;
        self.does(Input::Opening { file })
    }

    /// `path` was loaded; the playback has not reported it yet.
    fn loaded(&mut self, path: &str) -> Vec<String> {
        self.file += 1;
        let media = Media {
            path: path.into(),
            duration: 600.0,
            local: true,
            speech: true,
            tracks: tracks(),
        };
        let file = self.file;
        self.does(Input::Loaded {
            file,
            media,
            loading: false,
        })
    }

    /// The playback as it is now.
    fn plays(&mut self) -> Vec<String> {
        let (path, audio, subtitle) = (self.path.clone(), self.audio, self.subtitle);
        let position = self.position;
        self.does(Input::Playback(Playback {
            path: path.as_deref(),
            audio,
            subtitle,
            position,
        }))
    }

    fn plays_file(&mut self, path: &str) -> Vec<String> {
        self.path = Some(path.into());
        self.audio = Some(1);
        self.subtitle = None;
        self.plays()
    }

    /// A film that plays, with its first audio and no subtitle, and the first lookups answered.
    fn playing() -> Bench {
        let mut b = Bench::new();
        assert_eq!(b.loaded(FILM), [""; 0]);
        assert_eq!(b.plays_file(FILM), ["look up stream 0"]);
        assert_eq!(b.found(0, None), [""; 0]);
        b
    }

    fn selects(&mut self, subtitle: Option<i64>) -> Vec<String> {
        self.subtitle = subtitle;
        self.plays()
    }

    fn hears(&mut self, audio: i64) -> Vec<String> {
        self.audio = Some(audio);
        self.plays()
    }

    /// The answer of a lookup for the audio stream `stream`.
    fn found(&mut self, stream: u32, srt: Option<&str>) -> Vec<String> {
        let event = SpeechEvent::Cached {
            srt: srt.map(PathBuf::from),
            language: Some("en".into()),
            file: self.file,
            audio_index: stream,
            spoken: None,
            percent: 100,
            complete: true,
        };
        self.event(event)
    }

    fn phase(&mut self, session: u64, phase: Phase) -> Vec<String> {
        self.event(SpeechEvent::Phase { session, phase })
    }

    fn text(&mut self, session: u64, srt: &str) -> Vec<String> {
        self.event(SpeechEvent::Track {
            session,
            srt: srt.into(),
            language: Some("en".into()),
        })
    }

    /// The player answered the swap of the generated track; the list of tracks follows.
    fn added(&mut self, id: Option<i64>) -> Vec<String> {
        let event = SpeechEvent::TrackAdded {
            file: self.file,
            id,
        };
        let mut words = self.event(event);
        let ids: Vec<i64> = id.into_iter().collect();
        words.extend(self.does(Input::Tracks(&with_added(&ids))));
        words
    }

    fn finished(&mut self, session: u64, outcome: Outcome) -> Vec<String> {
        self.event(SpeechEvent::Finished { session, outcome })
    }

    /// Generated subtitles of stream 0 (`g0.srt`, track 7) are shown, made by the run 1, which is
    /// still at work.
    fn generating() -> Bench {
        let mut b = Bench::playing();
        assert_eq!(
            b.does(Input::ToggleGeneration),
            ["generate 1 of stream 0", "GenerationStarting"]
        );
        assert_eq!(b.phase(1, Phase::Generating), ["GenerationStarting"]);
        assert_eq!(
            b.text(1, "/s/g0.srt"),
            [r#"add g0.srt as Generated(Some("en")), selected"#]
        );
        assert_eq!(b.added(Some(7)), [""; 0]);
        assert_eq!(b.selects(Some(7)), ["look up it g0"]);
        assert_eq!(b.saved(None), [""; 0]);
        b
    }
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

// ----- the playback

#[test]
fn a_report_of_another_position_does_nothing_and_needs_no_surroundings() {
    let mut b = Bench::generating();
    b.position = 12.5;
    let moved = Playback {
        path: Some(FILM),
        audio: Some(1),
        subtitle: Some(7),
        position: 12.5,
    };
    assert!(!b.c.notices(&moved));
    assert_eq!(b.c.on(Input::Playback(moved)), []);
    assert!(b.c.notices(&Playback {
        subtitle: None,
        ..moved
    }));
    // The same surroundings again cost nothing either.
    let around = Surroundings {
        settings: &b.settings,
        interface: "it",
        casting: false,
        panel_open: false,
        models_in_use: false,
    };
    assert!(!b.c.take_in(&around));
}

#[test]
fn the_playback_known_when_a_file_loads_is_still_the_one_of_the_file_before() {
    let mut b = Bench::playing();
    b.hears(2);
    // The same path again: only a report made since the load counts, even one that looks the same.
    assert_eq!(b.loaded(FILM), [""; 0]);
    assert_eq!(b.plays(), ["look up stream 1"]);
    // And its audio track is the first one of this load, not a switch.
    b.found(1, None);
    b.does(Input::ToggleGeneration);
    assert_eq!(b.loaded("/films/b.mkv"), ["stop generation"]);
    assert_eq!(b.plays_file("/films/b.mkv"), ["look up stream 0"]);
    // A report that named the new file before it was loaded is enough: a paused file makes no other.
    b.opening();
    b.plays_file(FILM);
    assert_eq!(b.loaded(FILM), ["look up stream 0"]);
}

// ----- the generation

#[test]
fn a_generation_goes_from_the_download_to_the_whole_file() {
    let mut b = Bench::playing();
    assert!(b.c.can_generate());
    b.does(Input::ToggleGeneration);
    assert_eq!(b.c.generation(), Some((Phase::Preparing, 0)));
    let ask = SpeechEvent::Ask {
        session: 1,
        question: question(false),
    };
    assert_eq!(b.event(ask), ["ask download?"]);
    b.phase(1, Phase::Downloading(Part::Model));
    let progress = |percent| SpeechEvent::Progress {
        session: 1,
        percent,
    };
    assert_eq!(b.event(progress(100)), ["Downloading(Model, 100)"]);
    assert_eq!(b.phase(1, Phase::Generating), ["GenerationStarting"]);
    assert_eq!(
        b.c.generation(),
        Some((Phase::Generating, 0)),
        "the percent of the download is not the one of the text"
    );
    assert_eq!(b.event(progress(40)), [""; 0]);
    // Waiting and going on is not a new start.
    b.phase(1, Phase::Waiting);
    assert_eq!(b.phase(1, Phase::Generating), [""; 0]);
    assert_eq!(b.c.generation(), Some((Phase::Generating, 40)));
    let measured = SpeechEvent::Measured {
        session: 1,
        rtf: 3.2649,
    };
    assert_eq!(b.event(measured), ["save TurboSpeed(3.3)"]);
    assert_eq!(b.finished(1, Outcome::Complete), ["GenerationDone"]);
    assert_eq!(b.c.generation(), None);
}

#[test]
fn a_generation_needs_a_local_video_with_an_own_audio_stream_that_plays_here() {
    let mut b = Bench::playing();
    b.casting = true;
    assert_eq!(b.does(Input::ToggleGeneration), [""; 0]);
    b.casting = false;
    let mut external = tracks();
    external[1].external = true;
    b.does(Input::Tracks(&external));
    b.hears(2);
    assert!(!b.c.can_generate(), "an external audio file");
    b.hears(1);
    assert!(b.c.can_generate());
    b.opening();
    assert!(!b.c.can_generate());
    assert!(!Bench::new().c.can_generate());
    let mut intel = Bench::playing();
    intel.c.abilities.recognition = false;
    assert_eq!(intel.does(Input::ToggleGeneration), [""; 0]);
}

#[test]
fn a_stopped_generation_says_so_and_its_late_events_change_nothing() {
    for (phase, notice) in [
        (Phase::Downloading(Part::Engine), "DownloadCancelled"),
        (Phase::Generating, "GenerationStopped"),
    ] {
        let mut b = Bench::playing();
        b.does(Input::ToggleGeneration);
        b.phase(1, phase);
        assert_eq!(b.does(Input::ToggleGeneration), ["stop generation", notice]);
        // A new run starts at once: the end of the first is not its end.
        b.does(Input::ToggleGeneration);
        for late in [
            b.text(1, "/s/g0.srt"),
            b.phase(1, Phase::Waiting),
            b.finished(1, Outcome::Cancelled),
            b.finished(1, Outcome::Failed(Fail::Engine)),
        ] {
            assert_eq!(late, [""; 0]);
        }
        let ask = SpeechEvent::Ask {
            session: 1,
            question: question(false),
        };
        assert_eq!(b.event(ask), [""; 0], "answered with no");
        assert_eq!(b.c.generation(), Some((Phase::Preparing, 0)));
        assert_eq!(b.finished(2, Outcome::Declined), [""; 0]);
        assert_eq!(b.c.generation(), None);
    }
}

#[test]
fn a_failure_is_told() {
    let mut b = Bench::playing();
    b.does(Input::ToggleGeneration);
    let failed = b.on(Input::Event(SpeechEvent::Finished {
        session: 1,
        outcome: Outcome::Failed(Fail::Network),
    }));
    let notice = Notice::GenerationFailed(Fail::Network);
    assert_eq!(failed, [Action::Notice(notice)]);
    assert_eq!(notice.severity(), Severity::Error);
}

#[test]
fn a_run_ends_with_the_load_it_started_on() {
    for path in ["/films/b.mkv", FILM] {
        let mut b = Bench::generating();
        assert_eq!(b.opening(), [""; 0]);
        assert_eq!(b.loaded(path), ["stop generation"]);
        // What was on its way for the file before finds nobody.
        assert_eq!(b.text(1, "/s/g0.srt"), [""; 0]);
        let late = SpeechEvent::TrackAdded {
            file: b.file - 1,
            id: Some(9),
        };
        assert_eq!(b.event(late), [""; 0]);
        assert_eq!(b.plays_file(path), ["look up stream 0"]);
    }
    let mut b = Bench::generating();
    b.file += 1;
    let file = b.file;
    assert_eq!(b.does(Input::Closed { file }), ["stop generation"]);
    assert!(!b.c.can_generate());
}

#[test]
fn an_open_that_is_refused_changes_nothing_for_the_file_that_plays_on() {
    let mut b = Bench::generating();
    // A swap is on its way when another file is asked for: its answer will not count.
    b.text(1, "/s/g0.srt");
    assert_eq!(b.opening(), [""; 0]);
    let late = SpeechEvent::TrackAdded {
        file: b.file - 1,
        id: Some(8),
    };
    assert_eq!(b.event(late), [""; 0]);
    // The run goes on, and adds nothing to a file that may be another one in a moment.
    assert_eq!(b.text(1, "/s/g0.srt"), [""; 0]);
    assert_eq!(b.does(Input::OpenRefused { loading: true }), [""; 0]);
    assert_eq!(
        b.does(Input::OpenRefused { loading: false }),
        [r#"remove g0.srt, add g0.srt as Generated(Some("en"))"#]
    );
    assert_eq!(b.c.generation(), Some((Phase::Generating, 0)));

    // Also when the run has nothing more to say: the swap on its way was dropped with the open.
    let mut b = Bench::generating();
    b.text(1, "/s/g0.srt");
    b.opening();
    assert_eq!(
        b.does(Input::OpenRefused { loading: false }),
        [r#"remove g0.srt, add g0.srt as Generated(Some("en"))"#]
    );

    // A first text and a lookup that fell into the same moment are not lost.
    let mut b = Bench::new();
    b.loaded(FILM);
    b.plays_file(FILM);
    b.does(Input::ToggleGeneration);
    b.opening();
    assert_eq!(b.text(1, "/s/g0.srt"), [""; 0]);
    assert_eq!(
        b.does(Input::OpenRefused { loading: false }),
        [
            r#"add g0.srt as Generated(Some("en")), selected"#,
            "look up stream 0"
        ]
    );
}

#[test]
fn nothing_happens_after_the_window_closed() {
    let mut b = Bench::generating();
    assert_eq!(b.does(Input::Shutdown), ["stop generation"]);
    assert_eq!(b.finished(1, Outcome::Cancelled), [""; 0]);
    assert_eq!(b.does(Input::ToggleGeneration), [""; 0]);
    assert_eq!(b.loaded("/films/b.mkv"), [""; 0]);
}

// ----- the track

#[test]
fn a_track_that_grows_is_replaced_one_swap_at_a_time() {
    let mut b = Bench::generating();
    let grown = [r#"remove g0.srt, add g0.srt as Generated(Some("en"))"#];
    assert_eq!(b.text(1, "/s/g0.srt"), grown);
    // Twice more while that one is on its way: one more swap, not two.
    assert_eq!(b.text(1, "/s/g0.srt"), [""; 0]);
    assert_eq!(b.text(1, "/s/g0.srt"), [""; 0]);
    assert_eq!(b.added(Some(8)), grown);
    assert_eq!(b.added(Some(9)), [""; 0]);
}

#[test]
fn a_track_that_cannot_be_added_leaves_the_next_text_to_try() {
    let mut b = Bench::playing();
    b.does(Input::ToggleGeneration);
    let add = [r#"add g0.srt as Generated(Some("en")), selected"#];
    assert_eq!(b.text(1, "/s/g0.srt"), add);
    assert_eq!(b.added(None), [""; 0]);
    assert!(!b.c.generated.present());
    assert_eq!(b.text(1, "/s/g0.srt"), add);
    // One that came while the player tried may be the last: it is tried at once.
    assert_eq!(b.text(1, "/s/g0.srt"), [""; 0]);
    assert_eq!(b.added(None), add);
    assert_eq!(b.added(None), [""; 0]);
}

#[test]
fn the_language_is_the_one_of_the_entry_the_player_shows() {
    let mut b = Bench::generating();
    // The run moves to the Italian audio; its entry is on its way, the English one still shows.
    b.hears(2);
    b.event(SpeechEvent::Track {
        session: 2,
        srt: "/s/g1.srt".into(),
        language: Some("it".into()),
    });
    let entry = |b: &Bench| b.c.generated.entry().unwrap().language.clone();
    assert_eq!(entry(&b).as_deref(), Some("en"));
    assert_eq!(b.c.generated_key().as_deref(), Some("g0"));
    b.added(None);
    assert_eq!(entry(&b).as_deref(), Some("en"), "it could not be added");
    b.event(SpeechEvent::Track {
        session: 2,
        srt: "/s/g1.srt".into(),
        language: None,
    });
    b.added(Some(8));
    assert_eq!(entry(&b), None, "not heard yet, not the one before");
    assert_eq!(b.c.generated_key().as_deref(), Some("g1"));
}

// ----- the audio

#[test]
fn generated_subtitles_follow_the_audio_they_say() {
    let mut b = Bench::generating();
    assert_eq!(
        b.hears(2),
        [
            "stop generation",
            "generate 2 of stream 1",
            "GenerationStarting",
            "look up stream 1"
        ]
    );
    // What is saved for the new audio shows while the run gets ready.
    assert_eq!(
        b.found(1, Some("/s/g1.srt")),
        [r#"remove g0.srt, add g1.srt as Generated(Some("en"))"#]
    );
    b.added(Some(8));
    // Now the text shown is of this audio: a second answer would bring nothing new.
    assert_eq!(b.found(1, Some("/s/g1.srt")), [""; 0]);
}

#[test]
fn a_quick_second_switch_comes_back_to_the_first_audio() {
    let mut b = Bench::generating();
    b.hears(2);
    // Back before the second run had any text: the subtitles on screen are still the first ones.
    assert_eq!(
        b.hears(1),
        [
            "stop generation",
            "generate 3 of stream 0",
            "GenerationStarting",
            "look up stream 0"
        ]
    );
    assert_eq!(b.found(1, Some("/s/g1.srt")), [""; 0], "the wrong audio");
    assert_eq!(b.found(0, Some("/s/g0.srt")), [""; 0], "it is on screen");
    assert_eq!(b.text(2, "/s/g1.srt"), [""; 0], "of the run in between");
}

#[test]
fn other_subtitles_stay_when_the_audio_changes_and_so_does_the_run() {
    let mut b = Bench::generating();
    b.selects(Some(1));
    assert_eq!(b.hears(2), [""; 0]);
    assert_eq!(b.c.generation(), Some((Phase::Generating, 0)));
    // An external audio file in between is no switch.
    let mut b = Bench::generating();
    let mut all = with_added(&[7]);
    all.push(Track {
        external: true,
        ..track(3, TrackKind::Audio, None)
    });
    b.does(Input::Tracks(&all));
    assert_eq!(b.hears(3), [""; 0]);
    assert_eq!(b.hears(1), [""; 0]);
    // The track list may know the new audio only after the playback does.
    b.audio = Some(4);
    assert_eq!(b.plays(), [""; 0]);
    all.push(track(4, TrackKind::Audio, None));
    let words = b.does(Input::Tracks(&all));
    assert_eq!(words[..2], ["stop generation", "generate 2 of stream 2"]);
}

// ----- the lookup

#[test]
fn subtitles_from_before_are_shown_and_selected_only_when_nothing_is() {
    for (subtitle, mode, selected) in [
        (None, SubtitleMode::Auto, ", selected"),
        (None, SubtitleMode::Off, ""),
        (Some(1), SubtitleMode::Auto, ""),
    ] {
        let mut b = Bench::new();
        b.settings.subtitle_mode = mode;
        b.loaded(FILM);
        b.plays_file(FILM);
        b.selects(subtitle);
        let add = format!(r#"add g0.srt as Generated(Some("en")){selected}"#);
        assert_eq!(b.found(0, Some("/s/g0.srt"))[0], add);
    }
}

#[test]
fn a_lookup_that_was_overtaken_is_made_again() {
    let mut b = Bench::new();
    b.loaded(FILM);
    b.plays_file(FILM);
    b.settings.speech_language = Some("en".into());
    let words = b.found(0, Some("/s/g0.srt"));
    assert_eq!(words, ["look up stream 0"], "another spoken language");
    // One for another load is dropped.
    let late = SpeechEvent::Cached {
        srt: Some("/s/g0.srt".into()),
        language: None,
        file: b.file - 1,
        audio_index: 0,
        spoken: Some("en".into()),
        percent: 0,
        complete: false,
    };
    assert_eq!(b.event(late), [""; 0]);
    // The lines of a file are not the business of the subtitles.
    let cues = SpeechEvent::Cues {
        request: 1,
        srt: "/s/g0.srt".into(),
        cues: Vec::new(),
    };
    assert_eq!(b.event(cues), [""; 0]);
}

#[test]
fn a_whole_file_without_lines_is_no_generated_text() {
    let mut b = Bench::new();
    b.loaded(FILM);
    b.plays_file(FILM);
    // Recognized to the end, and nothing was said.
    let empty = SpeechEvent::Cached {
        srt: None,
        language: Some("en".into()),
        file: b.file,
        audio_index: 0,
        spoken: None,
        percent: 100,
        complete: true,
    };
    assert_eq!(b.event(empty), [""; 0]);
    assert!(b.c.generated.entry().is_none());
    // As when nothing was saved: a run can be asked for.
    assert!(b.c.can_generate());
}

#[test]
fn a_saved_entry_does_not_replace_the_text_of_a_run() {
    let mut b = Bench::new();
    b.loaded(FILM);
    b.plays_file(FILM);
    b.does(Input::ToggleGeneration);
    // The run has shown its text before the lookup answers.
    b.text(1, "/s/g0.srt");
    b.added(Some(7));
    assert_eq!(b.found(0, Some("/s/g0.srt")), [""; 0]);
}

#[test]
fn an_application_that_measures_itself_looks_nothing_up() {
    let mut b = Bench::new();
    b.c.abilities.measuring = true;
    b.settings.translate_auto = true;
    b.loaded(FILM);
    b.plays_file(FILM);
    assert_eq!(b.selects(Some(1)), [""; 0]);
}

// ----- the models

#[test]
fn models_used_by_a_transcript_are_not_deleted() {
    let mut b = Bench::playing();
    assert!(!b.c.deleting());
    b.models_in_use = true;
    assert_eq!(b.does(Input::DeleteModels), ["ModelsBusy"]);
    b.models_in_use = false;
    assert_eq!(b.does(Input::DeleteModels), ["confirm delete"]);
    // The transcript began to work while the question was open.
    assert!(b.c.deleting());
    b.models_in_use = true;
    assert_eq!(b.event(SpeechEvent::DeleteAnswer(true)), ["ModelsBusy"]);
    assert!(!b.c.deleting());
}

#[test]
fn the_models_are_deleted_only_after_a_yes_and_never_under_a_run_at_work() {
    let mut b = Bench::generating();
    assert_eq!(b.does(Input::DeleteModels), ["ModelsBusy"]);
    b.phase(1, Phase::Waiting);
    assert_eq!(b.does(Input::DeleteModels), ["confirm delete"]);
    assert_eq!(b.does(Input::DeleteModels), [""; 0], "it is open");
    assert!(b.c.asks() && b.c.asks_itself());
    assert_eq!(b.event(SpeechEvent::DeleteAnswer(false)), [""; 0]);
    assert!(!b.c.asks_itself());
    assert!(b.c.generation().is_some());
    // The run began to work while the question was open.
    b.does(Input::DeleteModels);
    b.phase(1, Phase::Generating);
    assert_eq!(b.event(SpeechEvent::DeleteAnswer(true)), ["ModelsBusy"]);
    b.phase(1, Phase::Waiting);
    b.does(Input::DeleteModels);
    assert_eq!(
        b.event(SpeechEvent::DeleteAnswer(true)),
        ["delete models", "stop generation"]
    );
    // Nothing starts on files that are going away.
    assert_eq!(b.does(Input::ToggleGeneration), ["ModelsBusy"]);
    assert_eq!(b.event(SpeechEvent::DeleteAnswer(true)), [""; 0]);
    assert_eq!(
        b.event(SpeechEvent::ModelsDeleted(true)),
        ["ModelsDeleted", "refresh settings"]
    );
    assert_eq!(b.does(Input::ToggleGeneration)[0], "generate 2 of stream 0");
}

#[test]
fn the_hardware_is_read_once_and_again_only_while_the_card_is_not_known() {
    let mut b = Bench::new();
    let hardware = Arc::new(Hardware {
        gpu: GpuInfo::none(),
        cpu: CpuInfo {
            name: "Test CPU".into(),
            logical: 8,
            avx2: true,
            ram_total: 1 << 34,
        },
    });
    let read = |definitive| TranslateEvent::Hardware {
        hardware: Arc::clone(&hardware),
        definitive,
    };
    assert_eq!(b.does(Input::HardwareWanted), ["read hardware"]);
    assert_eq!(b.does(Input::HardwareWanted), [""; 0], "under way");
    assert_eq!(b.translate(read(false)), ["refresh settings"]);
    assert_eq!(b.c.hardware(), Some(&hardware), "provisional");
    assert_eq!(b.does(Input::HardwareWanted), ["read hardware"]);
    b.translate(read(true));
    assert_eq!(b.does(Input::HardwareWanted), [""; 0]);
}
