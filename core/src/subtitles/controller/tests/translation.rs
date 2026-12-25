//! Translations asked for by hand, and what goes on by itself.

use super::*;

impl Bench {
    /// The English subtitle is shown and its translation was asked for: the run 1 waits for its source.
    pub fn asked() -> Bench {
        let mut b = Bench::playing();
        assert_eq!(b.selects(Some(1)), ["find saved of 1"]);
        assert_eq!(b.saved(None), [""; 0]);
        assert_eq!(
            b.does(Input::ToggleTranslation),
            ["TranslationStarting", "find source of 1 for 1"]
        );
        b
    }

    /// The player says which stream the subtitle of the run is.
    pub fn sourced(&mut self, session: u64) -> Vec<String> {
        let source = Ok((TrackSource::Embedded { ff_index: 3 }, "e3".to_string()));
        let file = self.file;
        self.translate(TranslateEvent::Source {
            session,
            file,
            source,
        })
    }

    /// The answer of the lookup for a saved translation that was asked for last.
    pub fn saved(&mut self, srt: Option<(&str, bool)>) -> Vec<String> {
        let request = self.c.auto.request();
        self.translate(TranslateEvent::Cached {
            request,
            target: "it".into(),
            srt: srt.map(|(srt, _)| srt.into()),
            complete: srt.is_some_and(|(_, complete)| complete),
        })
    }

    pub fn t_phase(&mut self, session: u64, phase: TPhase) -> Vec<String> {
        self.translate(TranslateEvent::Phase { session, phase })
    }

    pub fn t_text(&mut self, session: u64) -> Vec<String> {
        let srt = "/s/t.srt".into();
        self.translate(TranslateEvent::Track { session, srt })
    }

    pub fn t_added(&mut self, id: Option<i64>) -> Vec<String> {
        let file = self.file;
        let mut words = self.translate(TranslateEvent::TrackAdded { file, id });
        let ids: Vec<i64> = id.into_iter().chain([7]).collect();
        words.extend(self.does(Input::Tracks(&with_added(&ids))));
        words
    }

    pub fn t_finished(&mut self, session: u64, outcome: TOutcome) -> Vec<String> {
        self.translate(TranslateEvent::Finished { session, outcome })
    }
}

const ADD: &str = r#"add t.srt as Translated("it")"#;

#[test]
fn a_translation_finds_its_source_starts_and_is_shown() {
    let mut b = Bench::asked();
    let actions = {
        let source = Ok((TrackSource::Embedded { ff_index: 3 }, "e3".to_string()));
        let file = b.file;
        b.on(Input::Event(SpeechEvent::Translate(
            TranslateEvent::Source {
                session: 1,
                file,
                source,
            },
        )))
    };
    let [
        Action::Work(Work::Translate {
            request,
            save_next_to_video,
        }),
    ] = actions.as_slice()
    else {
        panic!("{actions:?}");
    };
    assert_eq!(
        (request.target.as_str(), request.target_name.as_str()),
        ("it", "Italian")
    );
    assert_eq!(request.source_tag, "e3");
    assert_eq!(request.media, PathBuf::from(FILM));
    assert!(!request.silent && !request.setup_only && *save_next_to_video);
    b.t_phase(1, TPhase::Translating);
    assert_eq!(b.t_text(1), [format!("{ADD}, selected")]);
    assert_eq!(b.t_added(Some(8)), [""; 0]);
    assert_eq!(b.selects(Some(8)), [""; 0]);
    assert_eq!(b.c.translation_original(), Some(1));
    assert_eq!(b.c.translate_avail(), TranslateAvail::SameLanguage);
    assert_eq!(b.t_finished(1, TOutcome::Complete), ["TranslationDone"]);
}

#[test]
fn a_download_of_a_translation_is_told_and_a_question_belongs_to_its_run() {
    let mut b = Bench::asked();
    b.sourced(1);
    let ask = |session, translation| SpeechEvent::Ask {
        session,
        question: question(translation),
    };
    assert_eq!(b.event(ask(1, true)), ["ask download?"]);
    assert_eq!(b.event(ask(1, false)), [""; 0], "of a generation");
    assert_eq!(b.event(ask(2, true)), [""; 0]);
    b.t_phase(1, TPhase::Downloading);
    let progress = TranslateEvent::Progress {
        session: 1,
        percent: 30,
    };
    assert_eq!(b.translate(progress), ["TranslationDownloading(30)"]);
    assert_eq!(b.c.translation(), Some((TPhase::Downloading, 30)));
    assert_eq!(
        b.does(Input::ToggleTranslation),
        ["stop translation", "DownloadCancelled"]
    );
}

#[test]
fn a_second_press_stops_the_first_and_its_late_answers_start_nothing() {
    let mut b = Bench::asked();
    assert_eq!(
        b.does(Input::ToggleTranslation),
        ["stop translation", "TranslationStopped"]
    );
    assert_eq!(b.sourced(1), [""; 0]);
    b.does(Input::ToggleTranslation);
    assert_eq!(b.sourced(1), [""; 0]);
    assert_eq!(b.t_finished(1, TOutcome::Cancelled), [""; 0]);
    assert_eq!(b.sourced(2), ["translate 2"]);
}

#[test]
fn a_source_that_cannot_be_found_is_a_failure() {
    let mut b = Bench::asked();
    let file = b.file;
    let words = b.translate(TranslateEvent::Source {
        session: 1,
        file,
        source: Err("the player dropped the command".into()),
    });
    assert_eq!(words, ["TranslationFailed(Source)"]);
    assert_eq!(b.c.translation(), None);
}

#[test]
fn a_run_goes_on_when_another_file_is_asked_for_and_refused() {
    // One that waits for its source asks again: the answer to the first question counts for nothing.
    let mut b = Bench::asked();
    assert_eq!(b.opening(), [""; 0]);
    let late = TranslateEvent::Source {
        session: 1,
        file: b.file - 1,
        source: Err("the player dropped the command".into()),
    };
    assert_eq!(b.translate(late), [""; 0]);
    assert_eq!(b.does(Input::OpenRefused { loading: true }), [""; 0]);
    assert_eq!(
        b.does(Input::OpenRefused { loading: false }),
        ["find source of 1 for 1"]
    );
    assert_eq!(b.sourced(1), ["translate 1"]);
    let mut b = Bench::asked();
    b.opening();
    assert_eq!(b.loaded("/films/b.mkv"), ["stop translation"]);
    // One at work does, and what it made meanwhile is shown.
    let mut b = Bench::asked();
    b.sourced(1);
    b.opening();
    assert_eq!(b.t_text(1), [""; 0]);
    assert_eq!(
        b.does(Input::OpenRefused { loading: false }),
        [format!("{ADD}, selected")]
    );
    assert_eq!(b.loaded("/films/b.mkv"), ["stop translation"]);
}

#[test]
fn a_translation_that_caught_up_goes_on_when_the_generated_text_grows() {
    let mut b = Bench::generating();
    b.saved(None);
    assert_eq!(
        b.does(Input::ToggleTranslation),
        ["TranslationStarting", "translate 2"]
    );
    b.t_text(2);
    b.t_added(Some(8));
    assert_eq!(b.t_finished(2, TOutcome::UpTo), [""; 0]);
    let grown = b.text(1, "/s/g0.srt");
    assert_eq!(grown[1..], ["TranslationStarting", "translate 3"]);
    b.t_finished(3, TOutcome::UpTo);
    // A reload of the same file keeps it; another file does not.
    b.loaded(FILM);
    assert!(b.c.follow.is_some());
    b.loaded("/films/b.mkv");
    assert!(b.c.follow.is_none());
}

#[test]
fn what_caught_up_does_not_go_on_with_the_text_of_another_audio() {
    let mut b = Bench::generating();
    b.saved(None);
    b.does(Input::ToggleTranslation);
    b.t_finished(2, TOutcome::UpTo);
    b.hears(2);
    b.found(1, None);
    b.text(3, "/s/g1.srt");
    b.added(Some(9));
    assert_eq!(
        b.text(3, "/s/g1.srt"),
        [r#"remove g1.srt, add g1.srt as Generated(Some("en"))"#]
    );
}

#[test]
fn a_cast_ends_both_runs_and_neither_comes_back() {
    let mut b = Bench::generating();
    b.saved(None);
    b.does(Input::ToggleTranslation);
    assert_eq!(
        b.does(Input::StopAll),
        ["stop generation", "stop translation"]
    );
    b.casting = true;
    assert_eq!(b.plays(), [""; 0]);
    // The processor can be measured meanwhile, and a panel that closes does not end that.
    b.does(Input::CheckProcessor);
    b.panel_open = true;
    assert_eq!(b.plays(), [""; 0]);
    b.does(Input::StopAll);
    assert_eq!(b.does(Input::ToggleTranslation), [""; 0]);
    b.casting = false;
    assert_eq!(b.plays(), [""; 0]);
}

#[test]
fn a_translation_that_waited_for_text_when_a_cast_began_does_not_go_on_after_it() {
    let mut b = Bench::generating();
    b.does(Input::ToggleTranslation);
    b.t_finished(2, TOutcome::UpTo);
    b.does(Input::StopAll);
    b.does(Input::ToggleGeneration);
    assert_eq!(b.text(3, "/s/g0.srt").len(), 1, "the track only");
}

#[test]
fn the_processor_is_not_measured_while_another_feature_uses_the_models() {
    let mut b = Bench::new();
    b.models_in_use = true;
    assert_eq!(b.does(Input::CheckProcessor), ["ModelsBusy"]);
    b.models_in_use = false;
    assert_eq!(
        b.does(Input::CheckProcessor),
        ["translate 1 setup measuring"]
    );
}

#[test]
fn the_processor_is_measured_without_a_file_and_only_its_own_run_brings_the_verdict() {
    let mut b = Bench::new();
    assert_eq!(
        b.does(Input::CheckProcessor),
        ["translate 1 setup measuring"]
    );
    assert_eq!(b.does(Input::CheckProcessor), [""; 0], "under way");
    let refresh = ["refresh settings"];
    assert_eq!(
        b.translate(TranslateEvent::Calibrating { session: 1 }),
        refresh
    );
    assert!(b.c.calibrating());
    let check = CpuCheck {
        cpu: "Test CPU".into(),
        model: TranslationModel::Light.id().into(),
        secs: 11.0,
        limit: 20.0,
    };
    let verdict = |session, persist| TranslateEvent::Calibrated {
        session,
        check: Some(check.clone()),
        persist,
    };
    assert_eq!(b.translate(verdict(9, true)), [""; 0]);
    // One under a debug override counts for the session only.
    assert_eq!(b.translate(verdict(1, false)), refresh);
    assert_eq!(b.c.verdicts().session, Some(check.clone()));
    assert_eq!(b.c.verdicts().saved, None);
    b.translate(verdict(1, true));
    assert_eq!(b.settings.translation_cpu_check, Some(check));
    assert!(!b.c.calibrating());
    assert_eq!(
        b.t_finished(1, TOutcome::Complete),
        refresh,
        "no word about it"
    );
}

#[test]
fn a_choice_made_while_a_swap_waits_is_not_undone_by_it() {
    let mut b = Bench::asked();
    b.sourced(1);
    let actions = b.on(Input::Event(SpeechEvent::Translate(
        TranslateEvent::Track {
            session: 1,
            srt: "/s/t.srt".into(),
        },
    )));
    let [Action::Player(PlayerWork::Swap { unless, select, .. })] = actions.as_slice() else {
        panic!("{actions:?}");
    };
    assert!(
        *select && unless.is_none(),
        "asked for by hand: it is shown"
    );
}

impl Bench {
    /// The run 1 gives its text as the file `srt`.
    fn t_text_in(&mut self, srt: &str) -> Vec<String> {
        let srt = srt.into();
        self.translate(TranslateEvent::Track { session: 1, srt })
    }
}

#[test]
fn the_first_text_is_still_selected_when_an_open_that_is_refused_interrupts_it() {
    let refused = Input::OpenRefused { loading: false };
    let mut b = Bench::asked();
    b.sourced(1);
    assert_eq!(b.t_text(1), [format!("{ADD}, selected")]);
    b.opening();
    assert_eq!(b.does(refused), [format!("{ADD}, selected")]);
    // The user picks a subtitle meanwhile: that stays.
    let mut b = Bench::asked();
    b.sourced(1);
    b.t_text(1);
    b.opening();
    b.does(Input::UserChoseSubtitle);
    assert_eq!(b.does(Input::OpenRefused { loading: false })[0], ADD);
}

#[test]
fn a_swap_that_ran_unheard_leaves_no_second_track() {
    let add = |srt| format!(r#"add {srt} as Translated("it")"#);
    let mut b = Bench::asked();
    b.sourced(1);
    b.t_text_in("/s/t.srt");
    b.t_added(Some(8));
    assert_eq!(
        b.t_text_in("/s/u.srt"),
        [format!("remove t.srt, {}", add("u.srt"))]
    );
    // The player may have done it when the next file is asked for: nobody hears of it.
    b.opening();
    assert_eq!(b.t_text_in("/s/v.srt"), [""; 0]);
    assert_eq!(
        b.does(Input::OpenRefused { loading: false }),
        [format!("remove t.srt and u.srt, {}", add("v.srt"))]
    );
    b.t_added(Some(9));
    assert_eq!(
        b.t_text_in("/s/w.srt"),
        [format!("remove v.srt, {}", add("w.srt"))]
    );
}

#[test]
fn a_refusal_of_an_open_that_was_never_told_changes_nothing() {
    let refused = || Input::OpenRefused { loading: false };
    let mut b = Bench::asked();
    assert_eq!(b.does(refused()), [""; 0], "the question is on its way");
    assert_eq!(b.sourced(1), ["translate 1"]);
    assert_eq!(b.sourced(1), [""; 0], "answered once");
    // A swap is on its way and the text grew: one swap at a time.
    b.t_text(1);
    b.t_text(1);
    assert_eq!(b.does(refused()), [""; 0]);
    assert_eq!(b.does(Input::OpenRefused { loading: true }), [""; 0]);
    assert_eq!(b.t_added(Some(8)), [format!("remove t.srt, {ADD}")]);
}

#[test]
fn what_the_user_asks_for_is_shown_although_it_is_in_the_list_already() {
    // A translation from before is listed, not selected: the option is off.
    let mut b = Bench::playing();
    b.selects(Some(1));
    assert_eq!(b.saved(Some(("/s/t.srt", true))), [ADD]);
    b.t_added(Some(8));
    b.does(Input::ToggleTranslation);
    b.sourced(1);
    let again = format!("remove t.srt, {ADD}");
    assert_eq!(b.t_text(1), [format!("{again}, selected")]);
    b.t_added(Some(9));
    // Only its first text: later the choice of the user stays.
    assert_eq!(b.t_text(1), [again]);

    // The same for generated subtitles, with others on screen.
    let mut b = Bench::new();
    b.loaded(FILM);
    b.plays_file(FILM);
    b.selects(Some(1));
    let add = r#"add g0.srt as Generated(Some("en"))"#;
    assert_eq!(b.found(0, Some("/s/g0.srt"))[0], add);
    b.does(Input::ToggleGeneration);
    // The one from before is still on its way.
    assert_eq!(b.text(1, "/s/g0.srt"), [""; 0]);
    assert!(
        b.added(Some(7))
            .contains(&format!("remove g0.srt, {add}, selected"))
    );
}
