use super::*;

fn track(id: i64) -> Option<SubtitleSource> {
    Some(SubtitleSource::Track(id))
}

#[test]
fn only_the_auto_worker_confirms_setup_with_text() {
    let mut state = AutoState {
        session: Some(7),
        enabling: true,
        ..AutoState::default()
    };
    assert!(state.track_produced(6));
    assert!(state.enabling);
    assert!(state.track_produced(7));
    assert!(!state.enabling);
}

#[test]
fn a_track_of_an_automatic_run_is_selected_only_while_the_original_waits() {
    let mut state = AutoState {
        session: Some(7),
        waiting: true,
        ..AutoState::default()
    };
    assert!(
        state.track_produced(7),
        "the hidden original gives way to the translation"
    );
    state.file.took_over = true;
    assert!(!state.track_produced(7), "the user took over: no selection");
    state.file.took_over = false;
    state.loading = true;
    assert!(!state.track_produced(7), "a file is loading");
}

#[test]
fn an_answer_counts_only_for_the_file_load_and_subtitle_it_was_asked_about() {
    let mut state = AutoState::default();
    state.question_asked(1, "a.mkv".into(), track(2));
    assert!(state.asking);
    assert_eq!(
        state.question_answered(1, track(2)),
        Some((true, "a.mkv".into()))
    );
    assert!(!state.asking);

    // The same path opened again is another load.
    state.question_asked(2, "a.mkv".into(), track(2));
    state.file_load_begins();
    assert_eq!(
        state.question_answered(2, track(2)),
        Some((false, "a.mkv".into()))
    );

    // Another subtitle of the same load is another question.
    state.question_asked(3, "a.mkv".into(), track(2));
    assert_eq!(
        state.question_answered(3, track(3)),
        Some((false, "a.mkv".into()))
    );

    // An answer with no question open, or to another one, is nothing.
    assert_eq!(state.question_answered(3, track(3)), None);
    state.question_asked(4, "a.mkv".into(), track(2));
    assert_eq!(state.question_answered(9, track(2)), None);
    assert!(state.asking, "the open question stays open");
}

#[test]
fn withdrawing_the_open_question_names_it_once_and_without_one_does_nothing() {
    let mut state = AutoState::default();
    assert_eq!(state.question_withdrawn(true), None);
    assert!(!state.file.asked, "nothing open: nothing changes");

    state.question_asked(1, "a.mkv".into(), track(2));
    state.file.asked = true;
    assert_eq!(state.question_withdrawn(false), Some(1));
    assert_eq!(
        state.question_withdrawn(false),
        None,
        "the host is told once"
    );
    assert!(
        state.file.asked,
        "the user decided for this file: it is not asked again"
    );

    state.question_asked(2, "a.mkv".into(), track(2));
    assert_eq!(
        state.question_withdrawn(true),
        Some(2),
        "a new question can be withdrawn on its own"
    );
    assert!(
        !state.file.asked,
        "other subtitles are shown: the question may come again"
    );

    // Once answered there is nothing to withdraw.
    state.question_asked(3, "a.mkv".into(), track(2));
    assert!(state.question_answered(3, track(2)).is_some());
    assert_eq!(state.question_withdrawn(true), None);

    // A file load withdraws the question too.
    state.question_asked(4, "a.mkv".into(), track(2));
    assert_eq!(state.file_load_begins(), Some(4));
}

#[test]
fn sources_tell_tracks_generated_text_and_setup_apart() {
    assert_ne!(
        SubtitleSource::Track(1),
        SubtitleSource::Generated("1".into())
    );
    assert_ne!(
        SubtitleSource::Setup,
        SubtitleSource::Generated(String::new())
    );
}

#[test]
fn a_failing_cache_lookup_is_retried_once() {
    let mut lookup = CacheLookup::<(Option<SubtitleSource>, String)>::default();
    assert!(lookup.set_key((track(1), "it".into())));
    assert!(lookup.needs_check());
    lookup.start();
    assert!(lookup.pending());
    lookup.abandon();
    assert!(lookup.needs_check(), "tried again");
    lookup.start();
    lookup.abandon();
    assert!(!lookup.needs_check() && !lookup.pending(), "then given up");
    lookup.recheck();
    assert!(!lookup.needs_check(), "an exhausted lookup is not reopened");
}

#[test]
fn an_opt_in_looks_again_after_a_start_that_was_not_ready_but_only_once() {
    let mut state = AutoState::default();
    state.opt_in_begins();
    assert!(!state.not_ready_again(), "the first one is tried again");
    assert!(state.not_ready_again(), "the second one gives up");
    state.opt_in_begins();
    assert!(!state.not_ready_again(), "a new opt-in starts afresh");
}
