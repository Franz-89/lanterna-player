//! The offer and the option to translate by itself.

use super::*;

const READY: Local = Local {
    unavailable: false,
    ready: true,
    calibrates: false,
    definitive: true,
    passing: false,
};
const MISSING: Local = Local {
    ready: false,
    ..READY
};
const UNAVAILABLE: Local = Local {
    unavailable: true,
    ..MISSING
};

/// No model fits now, because little memory is free.
const NO_MEMORY: Local = Local {
    passing: true,
    ..UNAVAILABLE
};

impl Bench {
    /// The option is as `auto` says and the English subtitle is shown; nothing is saved for it, and the
    /// engine is looked at.
    fn wanted(auto: bool) -> Bench {
        let mut b = Bench::playing();
        b.settings.translate_auto = auto;
        b.settings.translate_never_ask = false;
        assert_eq!(b.selects(Some(1)), ["find saved of 1"]);
        assert_eq!(b.saved(None), ["probe"]);
        b
    }

    fn engine(&mut self, local: Local) -> Vec<String> {
        let request = self.c.auto.engine.request();
        self.translate(TranslateEvent::Local { request, local })
    }

    fn answers(&mut self, id: u64, yes: bool, never: bool) -> Vec<String> {
        self.translate(TranslateEvent::Answered { id, yes, never })
    }

    fn enabling(&self) -> bool {
        self.c.auto.is_enabling()
    }

    /// The option is on, everything is there, and the automatic run 1 is at work.
    fn translating() -> Bench {
        let mut b = Bench::wanted(true);
        assert_eq!(b.engine(READY), ["find source of 1 for 1"]);
        assert_eq!(b.sourced(1), ["translate 1 silent"]);
        assert_eq!(
            b.t_phase(1, TPhase::Translating),
            ["hide subtitles", "working true"]
        );
        b
    }
}

const OPTION_OFF: [&str; 2] = ["save TranslateAuto(false)", "refresh settings"];
const OPTION_ON: [&str; 2] = ["save TranslateAuto(true)", "refresh settings"];

// ----- the offer

#[test]
fn foreign_subtitles_are_offered_once_and_a_yes_sets_the_engine_up() {
    let mut b = Bench::wanted(false);
    assert!(!b.c.asks_itself());
    assert_eq!(b.engine(MISSING), ["offer 1 eng it"]);
    assert!(b.c.asks() && b.c.asks_itself());
    assert_eq!(b.plays(), [""; 0]);
    let mut words = OPTION_ON.to_vec();
    words.push("find source of 1 for 1");
    assert_eq!(b.answers(1, true, false), words);
    assert!(!b.c.asks_itself());
    assert_eq!(b.sourced(1), ["translate 1"], "it may ask for the download");
    // The first text says that the setup worked.
    assert!(b.enabling());
    b.t_phase(1, TPhase::Translating);
    b.t_text(1);
    assert!(!b.enabling());
}

#[test]
fn a_no_counts_for_the_file_and_never_for_all() {
    let mut b = Bench::wanted(false);
    b.engine(READY);
    assert_eq!(b.answers(1, false, false), [""; 0]);
    // The same file again: declined.
    b.loaded(FILM);
    b.plays_file(FILM);
    b.found(0, None);
    b.selects(Some(1));
    assert_eq!(b.saved(None), [""; 0], "the engine is not even looked at");
    // Another one is asked about.
    b.loaded("/films/b.mkv");
    b.plays_file("/films/b.mkv");
    b.found(0, None);
    b.selects(Some(1));
    b.saved(None);
    assert_eq!(b.engine(READY), ["offer 2 eng it"]);
    assert_eq!(b.answers(2, false, true), ["save TranslateNeverAsk"]);
}

#[test]
fn an_offer_goes_when_its_file_or_its_subtitles_go_and_its_answer_counts_for_nothing() {
    let mut b = Bench::wanted(false);
    b.engine(READY);
    assert_eq!(b.opening(), ["withdraw 1"]);
    assert_eq!(b.loaded("/films/b.mkv"), [""; 0], "once");
    assert_eq!(b.answers(1, true, true), [""; 0]);
    assert!(!b.settings.translate_auto && !b.settings.translate_never_ask);

    // Another subtitle: what is shown then may be asked about.
    let mut b = Bench::wanted(false);
    b.engine(READY);
    assert_eq!(b.does(Input::UserChoseSubtitle), ["withdraw 1"]);
    assert_eq!(
        b.answers(1, false, false),
        [""; 0],
        "the player is not there yet"
    );
    assert!(!b.c.auto.file().declined);
    assert_eq!(b.selects(None), [""; 0]);
    assert_eq!(b.selects(Some(1)), ["find saved of 1"]);
    assert_eq!(b.saved(None), ["offer 2 eng it"]);
    // A translation by hand makes it moot.
    assert_eq!(
        b.does(Input::ToggleTranslation),
        [
            "withdraw 2",
            "TranslationStarting",
            "find source of 1 for 1"
        ]
    );
}

#[test]
fn an_answer_about_subtitles_that_changed_by_themselves_is_not_applied() {
    let mut b = Bench::wanted(false);
    b.engine(READY);
    b.selects(None);
    assert_eq!(b.answers(1, true, false), [""; 0]);
    assert!(!b.settings.translate_auto);
    b.selects(Some(1));
    assert_eq!(b.saved(None), ["offer 2 eng it"], "asked again");
    b.selects(None);
    assert_eq!(b.answers(2, false, true), ["save TranslateNeverAsk"]);
}

#[test]
fn no_offer_covers_a_panel_or_a_question_of_the_generation() {
    let mut b = Bench::playing();
    b.settings.translate_never_ask = false;
    b.panel_open = true;
    b.selects(Some(1));
    b.saved(None);
    assert_eq!(b.engine(READY), [""; 0]);
    b.panel_open = false;
    assert_eq!(b.plays(), ["offer 1 eng it"], "when the panel closes");
    let mut b = Bench::playing();
    b.settings.translate_never_ask = false;
    b.does(Input::ToggleGeneration);
    b.selects(Some(1));
    b.saved(None);
    assert_eq!(b.engine(READY), [""; 0]);
    let words = b.phase(1, Phase::Generating);
    assert_eq!(words, ["GenerationStarting", "offer 1 eng it"]);
}

#[test]
fn nothing_is_offered_that_is_not_needed_or_cannot_be() {
    let mut b = Bench::wanted(false);
    assert_eq!(b.engine(UNAVAILABLE), [""; 0]);
    // A subtitle in the language wanted is there.
    let mut b = Bench::playing();
    b.settings.translate_never_ask = false;
    let mut all = tracks();
    all.push(track(2, TrackKind::Subtitle, Some("ita")));
    b.does(Input::Tracks(&all));
    b.selects(Some(1));
    assert_eq!(b.saved(None), [""; 0]);
}

// ----- the option

#[test]
fn the_option_translates_by_itself_and_hides_the_original_until_there_is_text() {
    let mut b = Bench::translating();
    let actions = b.on(Input::Event(SpeechEvent::Translate(
        TranslateEvent::Track {
            session: 1,
            srt: "/s/t.srt".into(),
        },
    )));
    let [Action::Player(PlayerWork::Swap { unless, select, .. })] = actions.as_slice() else {
        panic!("{actions:?}");
    };
    // The user picks a subtitle before the player gets to it.
    let chose = unless.clone().unwrap();
    assert!(*select && !chose.get());
    assert_eq!(b.t_added(Some(8)), ["show subtitles"]);
    let covered = TranslateEvent::Covered {
        session: 1,
        ranges: vec![(0.0, 60.0)],
    };
    assert_eq!(b.translate(covered), ["working false"]);
    b.position = 90.0;
    assert_eq!(b.plays(), ["working true"]);
    assert_eq!(b.does(Input::UserChoseSubtitle), ["working false"]);
    assert!(chose.get());
    // It ends without starting again.
    assert_eq!(b.t_finished(1, TOutcome::Complete), ["TranslationDone"]);
    assert_eq!(b.plays(), [""; 0]);
}

#[test]
fn a_failed_or_stopped_automatic_run_brings_the_original_back() {
    let mut b = Bench::translating();
    let failed = TOutcome::Failed(TFail::Engine);
    assert_eq!(
        b.t_finished(1, failed),
        [
            "show subtitles",
            "TranslationFailed(Engine)",
            "working false"
        ]
    );
    let mut b = Bench::translating();
    assert_eq!(
        b.does(Input::ToggleTranslation),
        [
            "stop translation",
            "show subtitles",
            "TranslationStopped",
            "working false"
        ]
    );
    assert_eq!(b.selects(None), [""; 0]);
    assert_eq!(b.selects(Some(1)), [""; 0], "the user took over");
    assert!(b.settings.translate_auto);
}

#[test]
fn an_opt_in_without_anything_to_translate_only_sets_the_engine_up() {
    let mut b = Bench::new();
    let mut words = OPTION_ON.to_vec();
    words.push("probe");
    assert_eq!(b.does(Input::AutomaticOption(true)), words);
    assert_eq!(b.engine(MISSING), ["translate 1 setup"]);
    // A download changed what is there: looked at again once somebody needs to know.
    let changed = b.translate(TranslateEvent::ModelsChanged);
    assert_eq!(changed, ["refresh settings"]);
    assert_eq!(b.t_finished(1, TOutcome::Complete), ["refresh settings"]);
    assert!(!b.enabling() && b.settings.translate_auto);
}

#[test]
fn a_stream_is_not_translated_but_an_opt_in_over_it_sets_the_engine_up() {
    let mut b = Bench::playing();
    b.c.media.as_mut().unwrap().local = false;
    b.settings.translate_auto = true;
    assert_eq!(b.selects(Some(1)), [""; 0]);
    b.settings.translate_auto = false;
    assert_eq!(
        b.does(Input::AutomaticOption(true)).last().unwrap(),
        "probe"
    );
    assert_eq!(b.engine(MISSING), ["translate 1 setup"]);
}

#[test]
fn a_setup_waits_while_another_feature_uses_the_models() {
    let mut b = Bench::new();
    b.models_in_use = true;
    assert_eq!(b.does(Input::AutomaticOption(true)), OPTION_ON);
    b.models_in_use = false;
    assert_eq!(b.plays(), ["probe"]);
    // The models are taken again before the engine is known.
    b.models_in_use = true;
    assert_eq!(b.engine(MISSING), [""; 0]);
    b.models_in_use = false;
    assert_eq!(b.plays(), ["translate 1 setup"]);
}

#[test]
fn a_setup_that_another_feature_ended_waits_for_it() {
    let mut b = Bench::new();
    b.does(Input::AutomaticOption(true));
    assert_eq!(b.engine(MISSING), ["translate 1 setup"]);
    // The translation of the other feature took the place of this run.
    b.models_in_use = true;
    let words = b.t_finished(1, TOutcome::Cancelled);
    assert!(
        !words.iter().any(|w| w.starts_with("translate")),
        "{words:?}"
    );
    b.models_in_use = false;
    assert_eq!(b.plays(), ["translate 2 setup"]);
}

#[test]
fn a_processor_check_made_elsewhere_is_looked_at_again() {
    let mut b = Bench::wanted(false);
    b.engine(UNAVAILABLE);
    assert_eq!(b.plays(), [""; 0]);
    b.settings.translation_cpu_check = Some(CpuCheck {
        cpu: "Test CPU".into(),
        model: TranslationModel::Light.id().into(),
        secs: 5.0,
        limit: 20.0,
    });
    assert_eq!(b.plays(), ["probe"]);
}

#[test]
fn a_refusal_turns_the_option_off_again() {
    for outcome in [
        TOutcome::Declined,
        TOutcome::Failed(TFail::Download(Fail::Disk)),
        TOutcome::TooSlow,
    ] {
        let mut b = Bench::new();
        b.does(Input::AutomaticOption(true));
        b.engine(MISSING);
        assert_eq!(b.t_finished(1, outcome)[..2], OPTION_OFF, "{outcome:?}");
        assert!(!b.enabling());
    }
    // A failure of the engine is none.
    let mut b = Bench::new();
    b.does(Input::AutomaticOption(true));
    b.engine(MISSING);
    b.t_finished(1, TOutcome::Failed(TFail::Engine));
    assert!(b.settings.translate_auto && !b.enabling());
}

#[test]
fn an_older_opt_in_does_not_decide_about_a_newer_one() {
    let mut b = Bench::new();
    b.does(Input::AutomaticOption(true));
    b.engine(MISSING);
    b.does(Input::AutomaticOption(false));
    b.does(Input::AutomaticOption(true));
    // The run of the first is refused only now.
    let words = b.t_finished(1, TOutcome::Declined);
    assert_eq!(words, ["refresh settings", "translate 2 setup"]);
    assert!(b.settings.translate_auto && b.enabling());
    // Off alone stays off, whatever the run says.
    b.does(Input::AutomaticOption(false));
    assert_eq!(b.t_finished(2, TOutcome::Complete), ["refresh settings"]);
    assert!(!b.settings.translate_auto && !b.enabling());
}

#[test]
fn an_engine_that_went_away_is_looked_at_once_more_and_then_the_opt_in_ends() {
    let mut b = Bench::wanted(false);
    b.engine(READY);
    b.answers(1, true, false);
    assert_eq!(b.sourced(1), ["translate 1 silent"]);
    // The file of the model went away after the look.
    assert_eq!(b.t_finished(1, TOutcome::NotReady), ["probe"]);
    assert!(b.enabling());
    assert_eq!(b.plays(), [""; 0], "no start before the answer");
    b.engine(READY);
    assert_eq!(b.sourced(2), ["translate 2 silent"]);
    b.t_finished(2, TOutcome::NotReady);
    assert!(!b.enabling() && b.settings.translate_auto);
    assert_eq!(b.engine(READY), [""; 0]);
    assert_eq!(b.plays(), [""; 0]);
}

#[test]
fn a_reason_that_was_told_is_not_told_twice() {
    // Little free memory: the run says so in a dialog. It may pass, so the option stays on.
    let mut b = Bench::new();
    b.does(Input::AutomaticOption(true));
    assert_eq!(b.engine(UNAVAILABLE), ["translate 1 setup"]);
    assert_eq!(b.t_finished(1, TOutcome::NotReady), ["refresh settings"]);
    assert!(!b.enabling() && b.settings.translate_auto);
    assert_eq!(b.plays(), [""; 0]);
}

#[test]
fn a_card_that_is_not_known_yet_does_not_turn_the_option_off() {
    let unknown = Local {
        definitive: false,
        ..UNAVAILABLE
    };
    let mut b = Bench::new();
    b.does(Input::AutomaticOption(true));
    assert_eq!(b.engine(unknown), ["probe"], "read once more");
    assert_eq!(b.engine(unknown), ["translate 1 setup"]);
    b.t_finished(1, TOutcome::Declined);
    assert!(!b.enabling() && b.settings.translate_auto);
}

#[test]
fn a_processor_that_is_not_measured_yet_makes_a_run_that_may_speak() {
    let calibrates = Local {
        calibrates: true,
        ..READY
    };
    let mut b = Bench::wanted(true);
    b.engine(calibrates);
    assert_eq!(b.sourced(1), ["translate 1"]);
    // Too slow: the option goes off although no opt-in owns the run.
    let words = b.t_finished(1, TOutcome::TooSlow);
    assert_eq!(words, OPTION_OFF);
}

#[test]
fn another_model_or_a_deletion_makes_the_engine_be_looked_at_again() {
    let mut b = Bench::wanted(true);
    b.settings.translation_choice = TranslationChoice::Light;
    assert_eq!(b.plays(), ["probe"]);
    // The answer about the model before is late.
    let late = TranslateEvent::Local {
        request: b.c.auto.engine.request() - 1,
        local: READY,
    };
    assert_eq!(b.translate(late), [""; 0]);
    b.event(SpeechEvent::ModelsDeleted(true));
    assert_eq!(
        b.engine(MISSING),
        [""; 0],
        "nothing starts, nobody is asked"
    );
}

#[test]
fn an_opt_in_waits_for_the_end_of_a_cast_and_a_closed_window_ends_it() {
    let mut b = Bench::new();
    b.casting = true;
    assert_eq!(b.does(Input::AutomaticOption(true)), OPTION_ON);
    b.casting = false;
    assert_eq!(b.plays(), ["probe"]);
    b.engine(MISSING);
    assert_eq!(b.does(Input::Shutdown), ["stop translation"]);
    assert!(b.settings.translate_auto, "closing is no refusal");
}

#[test]
fn nothing_starts_by_itself_while_the_models_may_be_deleted() {
    let mut b = Bench::wanted(true);
    b.does(Input::DeleteModels);
    assert_eq!(b.engine(READY), [""; 0]);
    assert_eq!(b.selects(None), [""; 0]);
    assert_eq!(b.selects(Some(1)), [""; 0], "and nothing is said about it");
    assert_eq!(
        b.event(SpeechEvent::DeleteAnswer(false)),
        ["find source of 1 for 1"]
    );
}

#[test]
fn an_open_that_is_refused_does_not_keep_the_translation_from_being_shown() {
    let selected = [r#"add t.srt as Translated("it"), selected"#];
    // The text comes after the refusal, and before it.
    for early in [false, true] {
        let mut b = Bench::translating();
        assert_eq!(b.opening(), ["show subtitles", "working false"]);
        if early {
            assert_eq!(b.t_text(1), [""; 0]);
        }
        let refused = b.does(Input::OpenRefused { loading: false });
        let shown = if early { refused } else { b.t_text(1) };
        assert!(
            shown.contains(&selected[0].to_string()),
            "{early}: {shown:?}"
        );
    }
    // Not against the user, who picked a subtitle meanwhile.
    let mut b = Bench::translating();
    b.opening();
    b.does(Input::UserChoseSubtitle);
    b.does(Input::OpenRefused { loading: false });
    assert_eq!(b.t_text(1), [r#"add t.srt as Translated("it")"#]);
}

#[test]
fn a_translation_that_begins_while_a_file_is_asked_for_in_vain_is_shown() {
    let mut b = Bench::wanted(true);
    b.engine(READY);
    b.sourced(1);
    b.opening();
    assert_eq!(b.t_phase(1, TPhase::Translating), [""; 0]);
    b.does(Input::OpenRefused { loading: false });
    assert_eq!(b.t_text(1), [r#"add t.srt as Translated("it"), selected"#]);
}

#[test]
fn an_automatic_run_that_waited_for_its_source_starts_after_a_refused_open() {
    let mut b = Bench::wanted(true);
    b.engine(READY);
    assert_eq!(b.opening(), [""; 0]);
    assert_eq!(
        b.does(Input::OpenRefused { loading: false }),
        ["find source of 1 for 1"]
    );
    assert_eq!(b.sourced(1), ["translate 1 silent"]);
}

#[test]
fn a_run_stopped_right_after_the_opt_in_takes_the_option_back() {
    let mut b = Bench::playing();
    b.selects(Some(1));
    b.saved(None);
    // The switch is told before the setting that goes with it.
    assert_eq!(
        b.does(Input::AutomaticOption(true)).last().unwrap(),
        "probe"
    );
    assert_eq!(b.engine(READY), ["find source of 1 for 1"]);
    b.sourced(1);
    let words = b.does(Input::ToggleTranslation);
    assert!(words.contains(&OPTION_OFF[0].to_string()), "{words:?}");
    assert!(!b.settings.translate_auto);
}

#[test]
fn little_free_memory_is_looked_at_again_while_the_file_plays() {
    let mut b = Bench::wanted(true);
    assert_eq!(b.engine(NO_MEMORY), [""; 0]);
    let at = |b: &mut Bench, position| {
        b.position = position;
        b.plays()
    };
    assert_eq!(at(&mut b, 2.0), [""; 0], "not at every report");
    assert_eq!(at(&mut b, 6.0), ["probe"]);
    assert_eq!(at(&mut b, 20.0), [""; 0], "it has not answered");
    assert_eq!(b.engine(NO_MEMORY), [""; 0]);
    assert_eq!(at(&mut b, 26.0), ["probe"]);
    assert_eq!(b.engine(READY), ["find source of 1 for 1"]);
    // A card that is missing for good is not looked for again.
    let mut b = Bench::wanted(true);
    b.engine(UNAVAILABLE);
    assert_eq!(at(&mut b, 60.0), [""; 0]);
}

#[test]
fn a_run_that_found_no_memory_starts_again_when_there_is_some() {
    let mut b = Bench::wanted(true);
    b.engine(READY);
    b.sourced(1);
    // It went between the look and the start. Nobody is told, and nothing starts at once.
    assert_eq!(b.t_finished(1, TOutcome::NotReady), [""; 0]);
    b.position = 6.0;
    assert_eq!(b.plays(), ["probe"]);
    assert_eq!(b.engine(READY), ["find source of 1 for 2"]);
}

// ----- the saved translation

#[test]
fn a_saved_translation_shows_at_once_and_a_partial_one_goes_on() {
    let mut b = Bench::playing();
    b.settings.translate_auto = true;
    b.selects(Some(1));
    let shown = r#"add t.srt as Translated("it"), selected"#;
    assert_eq!(b.saved(Some(("/s/t.srt", true))), [shown]);
    b.t_added(Some(8));
    assert_eq!(b.selects(Some(8)), [""; 0]);

    let mut b = Bench::playing();
    b.settings.translate_auto = true;
    b.selects(Some(1));
    assert_eq!(b.saved(Some(("/s/t.srt", false))), [shown, "probe"]);
    // The player already shows the part that is there: the rest comes from the original.
    b.t_added(Some(8));
    b.selects(Some(8));
    assert_eq!(b.engine(READY), ["find source of 1 for 1"]);
    // Without the option it is added, not selected, and nothing goes on.
    let mut b = Bench::playing();
    b.selects(Some(1));
    assert_eq!(
        b.saved(Some(("/s/t.srt", false))),
        [r#"add t.srt as Translated("it")"#]
    );
}

#[test]
fn a_lookup_answers_for_the_subtitle_it_was_made_for() {
    let mut b = Bench::playing();
    b.settings.translate_auto = true;
    b.selects(Some(1));
    let first = b.c.auto.request();
    let mut all = tracks();
    all.push(track(2, TrackKind::Subtitle, Some("fra")));
    b.does(Input::Tracks(&all));
    assert_eq!(b.selects(Some(2)), ["find saved of 2"]);
    let late = TranslateEvent::Cached {
        request: first,
        target: "it".into(),
        srt: Some("/s/t.srt".into()),
        complete: true,
    };
    assert_eq!(b.translate(late), [""; 0]);
}

#[test]
fn a_lookup_the_player_dropped_is_made_once_more() {
    let mut b = Bench::playing();
    b.settings.translate_auto = true;
    b.selects(Some(1));
    let dropped = |b: &mut Bench| {
        let request = b.c.auto.request();
        b.translate(TranslateEvent::LookupAbandoned { request })
    };
    assert_eq!(dropped(&mut b), ["find saved of 1"]);
    assert_eq!(dropped(&mut b), ["probe"], "then it goes on without");
}

#[test]
fn an_automatic_run_that_caught_up_goes_on_only_while_it_is_wanted() {
    let caught_up = || {
        let mut b = Bench::generating();
        b.settings.translate_auto = true;
        b.saved(None);
        b.engine(READY);
        b.t_finished(2, TOutcome::UpTo);
        b
    };
    let mut b = caught_up();
    let words = b.text(1, "/s/g0.srt");
    assert_eq!(words[1..], ["translate 3 silent"]);
    // The engine has to be looked at first: the next text tries again.
    let mut b = caught_up();
    b.translate(TranslateEvent::ModelsChanged);
    assert_eq!(b.text(1, "/s/g0.srt")[1..], ["probe"]);
    b.added(Some(8));
    b.engine(READY);
    b.selects(Some(8));
    b.added(Some(8));
    assert_eq!(b.text(1, "/s/g0.srt")[1..], ["translate 3 silent"]);
    // The option went off.
    let mut b = caught_up();
    b.does(Input::AutomaticOption(false));
    assert_eq!(b.text(1, "/s/g0.srt").len(), 1);
}
