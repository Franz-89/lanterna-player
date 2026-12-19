use super::*;

#[test]
fn a_partial_cache_resumes_only_with_the_option_on_and_local_playback() {
    let mut need = Need {
        selected_lang: Some("en".into()), selected_is_text: true,
        other_langs: vec![], target: "it".into(), available: true,
    };
    assert!(need_with_cache(&need, false, false, false));
    assert!(!need_with_cache(&need, true, false, false));
    assert!(!need_with_cache(&need, true, false, true));
    need.selected_lang = Some("it".into());
    assert!(!need_with_cache(&need, true, true, false));
    assert!(need_with_cache(&need, true, true, true));
    need.available = false;
    assert!(!need_with_cache(&need, true, true, true));
}

#[test]
fn an_explicit_opt_in_downloads_when_a_model_fits_and_says_why_when_none_does() {
    assert_eq!(enable_action(Some(TranslationModel::Light)), EnableAction::Start);
    assert_eq!(enable_action(Some(TranslationModel::Accurate)), EnableAction::Start);
    assert_eq!(enable_action(None), EnableAction::Unavailable);
}

#[test]
fn only_refusal_undoes_an_opt_in() {
    use EnableResult::*;
    for outcome in [TOutcome::Declined, TOutcome::Failed(TFail::Download(crate::speech::Fail::Disk))] {
        assert_eq!(enable_result(true, outcome, false, false), Disable);
        assert_eq!(enable_result(false, outcome, false, false), Done);
    }
    assert_eq!(enable_result(true, TOutcome::Cancelled, true, false), Disable);
    assert_eq!(enable_result(true, TOutcome::Cancelled, false, false), Pending);
    assert_eq!(enable_result(true, TOutcome::Cancelled, false, true), Done);
    for outcome in [TOutcome::Complete, TOutcome::UpTo, TOutcome::Failed(TFail::Engine)] {
        assert_eq!(enable_result(true, outcome, false, false), Done);
    }
}

#[test]
fn picks_after_start_and_all_stops_take_over() {
    let file = FileState::default();
    assert!(!takes_over(file, false, false, false));
    assert!(takes_over(file, true, false, false));
    assert!(takes_over(FileState { started: true, ..file }, false, false, false));
    assert!(takes_over(file, false, true, false));
    assert!(takes_over(file, false, false, true));
}

#[test]
fn an_answer_applies_only_to_the_question_that_is_still_open() {
    assert_eq!(answer(true, true, true, false), Answer::Enable);
    assert_eq!(answer(false, true, true, false), Answer::No { decline_file: true, never_ask: true });
    assert_eq!(answer(false, false, true, false), Answer::No { decline_file: true, never_ask: false });
    // A late answer enables nothing and declines nothing; only the ticked box is kept.
    assert_eq!(answer(true, true, false, false), Answer::Stale { never_ask: false });
    assert_eq!(answer(false, true, false, false), Answer::Stale { never_ask: true });
    assert_eq!(answer(false, false, false, false), Answer::Stale { never_ask: false });
}

#[test]
fn a_withdrawn_question_declines_nothing_and_remembers_nothing() {
    for (yes, never, current) in [(true, true, true), (false, true, true), (false, true, false), (false, false, true)] {
        assert_eq!(answer(yes, never, current, true), Answer::Withdrawn, "yes={yes} never={never} current={current}");
    }
}

#[test]
fn dropped_hits_need_another_lookup() {
    assert!(retry_cache_hit(true, false, true));
    assert!(retry_cache_hit(false, true, true));
    assert!(retry_cache_hit(false, false, false));
    assert!(!retry_cache_hit(false, false, true));
}

#[test]
fn follow_retries_until_ready() {
    assert_eq!(follow_action(true, false, false), FollowAction::Retry);
    assert_eq!(follow_action(true, false, true), FollowAction::Start);
    assert_eq!(follow_action(false, false, false), FollowAction::Drop);
    assert_eq!(follow_action(true, true, true), FollowAction::Drop);
}

#[test]
fn runs_require_local_playback() {
    let local = Some("/Users/me/film.mkv");
    let remote = Some("https://example.org/film.mkv");
    assert!(available(true, false, local, local));
    assert!(!available(true, true, local, local));
    assert!(!available(false, false, local, local));
    assert!(!available(true, false, remote, remote));
    assert!(!available(true, false, local, None));
}

#[test]
fn opt_in_setup_allows_an_empty_player_or_stream_but_waits_for_casting() {
    let stream = Some("https://example.org/film.mkv");
    for (has_media, path) in [(false, None), (true, stream)] {
        assert!(!available(has_media, false, path, path));
        assert!(may_setup(true, false));
        assert!(!may_setup(false, false));
        assert!(!may_setup(true, true));
    }
}

#[test]
fn feedback_begins_at_the_first_translation_phase() {
    let file = FileState::default();
    for phase in [TPhase::Preparing, TPhase::Downloading, TPhase::Starting, TPhase::Waiting] {
        assert!(!begins_feedback(phase, false, false));
    }
    assert!(!feedback_active(false, file));
    assert!(begins_feedback(TPhase::Translating, false, false));
    assert!(!begins_feedback(TPhase::Translating, true, false));
    assert!(!begins_feedback(TPhase::Translating, false, true));
    assert!(feedback_active(true, file));
    assert!(!feedback_active(true, FileState { took_over: true, ..file }));
    assert!(select_produced(file, false, false)); // Cached text can arrive before the phase.
    assert!(select_produced(file, true, true));
    assert!(!select_produced(file, false, true));
}

#[test]
fn abandoned_lookup_retries_once_per_file_source_and_target() {
    let mut lookup = CacheLookup::default();
    for key in [(Some(1), "it"), (Some(2), "it"), (Some(2), "fr")] {
        assert!(lookup.set_key(key));
        for attempt in 0..2 {
            assert!(lookup.needs_check());
            lookup.start();
            assert!(lookup.pending());
            assert!(!lookup.set_key(key));
            lookup.abandon();
            assert!(!lookup.pending());
            assert_eq!(lookup.needs_check(), attempt == 0);
        }
        lookup.recheck();
        assert!(!lookup.needs_check());
    }
    lookup = CacheLookup::default(); // A new file load can reuse the same track ID.
    assert!(lookup.set_key((Some(2), "fr")));
    assert!(lookup.needs_check());
}

#[test]
fn cached_track_respects_the_option_and_manual_choice() {
    let file = FileState::default();
    assert!(select_cached(true, file));
    assert!(!select_cached(false, file));
    assert!(!select_cached(true, FileState { took_over: true, ..file }));
}

#[test]
fn only_a_known_tag_names_a_language() {
    for tag in [None, Some(""), Some(" \t"), Some("und"), Some(" mis "), Some("MUL"), Some("zxx")] {
        assert_eq!(known_language(tag), None, "{tag:?}");
    }
    assert_eq!(known_language(Some(" eng ")), Some("eng"));
}

#[test]
fn translation_needs_a_foreign_text_track_and_no_target_track() {
    let mut need = Need {
        selected_lang: Some("eng".into()),
        selected_is_text: true,
        other_langs: vec![None, Some("und".into())],
        target: "en".into(),
        available: true,
    };
    assert!(!needs_translation(&need));
    need.target = "it".into();
    assert!(needs_translation(&need));
    need.other_langs.push(Some(" ita ".into()));
    assert!(!needs_translation(&need));
    need.other_langs.pop();
    assert!(!needs_translation(&Need { selected_is_text: false, ..need.clone() }));
    assert!(!needs_translation(&Need { available: false, ..need.clone() }));
    assert!(!needs_translation(&Need { selected_lang: Some("mis".into()), ..need }));
}

fn inputs() -> Inputs {
    Inputs {
        needed: true,
        unavailable: false,
        option_on: false,
        never_ask: false,
        engine_ready: false,
        dialog_open: false,
        running: false,
        file: FileState::default(),
    }
}

#[test]
fn asks_once_when_the_option_is_off_and_the_dialog_can_open() {
    let i = inputs();
    assert_eq!(decide(&i), AutoAction::Ask);
    for blocked in [
        Inputs { never_ask: true, ..i },
        Inputs { dialog_open: true, ..i },
        Inputs { file: FileState { asked: true, ..i.file }, ..i },
        Inputs { file: FileState { declined: true, ..i.file }, ..i },
    ] {
        assert_eq!(decide(&blocked), AutoAction::Nothing);
    }
}

#[test]
fn the_option_starts_one_ready_run_without_asking() {
    let mut i = Inputs { option_on: true, ..inputs() };
    assert_eq!(decide(&i), AutoAction::Nothing);
    i.engine_ready = true;
    assert_eq!(decide(&i), AutoAction::Start);
    assert_eq!(decide(&Inputs { file: FileState { started: true, ..i.file }, ..i }), AutoAction::Nothing);
}

#[test]
fn neither_action_runs_when_unneeded_taken_over_or_already_running() {
    for option_on in [false, true] {
        let i = Inputs { option_on, engine_ready: true, ..inputs() };
        for blocked in [
            Inputs { needed: false, ..i },
            Inputs { unavailable: true, ..i },
            Inputs { file: FileState { took_over: true, ..i.file }, ..i },
            Inputs { running: true, ..i },
        ] {
            assert_eq!(decide(&blocked), AutoAction::Nothing);
        }
    }
}

#[test]
fn coverage_includes_both_borders_with_tolerance() {
    let covered = [(1.0, 3.0), (5.0, 10.0)];
    for position in [1.0, 3.0, 1.0 - GAP_EPS, 3.0 + GAP_EPS, 10.0] {
        assert!(position_covered(&covered, position), "{position}");
    }
    for position in [1.0 - GAP_EPS - 0.001, 3.0 + GAP_EPS + 0.001] {
        assert!(!position_covered(&covered, position), "{position}");
    }
    assert!(!position_covered(&[], 0.0));
}

#[test]
fn the_engine_is_ready_with_a_model_that_fits_and_every_file_on_the_disk() {
    for model in [TranslationModel::Light, TranslationModel::Accurate] {
        assert!(engine_ready(Some(model), false));
        assert!(!engine_ready(Some(model), true));
    }
    assert!(!engine_ready(None, false));
    assert!(!engine_ready(None, true));
}
