use super::*;
use crate::speech::TFail;

fn track(id: i64) -> Option<SubtitleSource> {
    Some(SubtitleSource::Track(id))
}

#[test]
fn only_the_auto_worker_confirms_setup_with_text() {
    let mut ui = AutoUi::default();
    ui.opt_in_begins();
    ui.run_begins(7, false);
    assert!(ui.track_produced(6, false));
    assert!(ui.enabling);
    assert!(ui.track_produced(7, false));
    assert!(!ui.enabling);
}

#[test]
fn a_run_of_an_older_opt_in_cannot_decide_about_a_newer_one() {
    let mut ui = AutoUi::default();
    ui.opt_in_begins();
    ui.run_begins(1, false);
    // The user turns the option off and on again while the run goes on.
    ui.opt_in_ends();
    ui.opt_in_begins();
    assert!(ui.enabling);
    assert!(
        !ui.run_ends(),
        "its outcome must not roll back the newer opt-in"
    );
    assert!(ui.enabling, "the newer opt-in is untouched");
    assert_eq!(ui.session, None);

    // A run started under the opt-in in progress owns it.
    ui.run_begins(2, false);
    assert!(ui.run_ends());
    // A run started before any opt-in never owns a later one.
    ui.opt_in_ends();
    ui.run_begins(3, false);
    ui.opt_in_begins();
    assert!(!ui.run_ends());
    assert!(ui.enabling);
}

#[test]
fn a_late_track_of_an_older_run_does_not_end_a_newer_opt_in() {
    let mut ui = AutoUi::default();
    ui.opt_in_begins();
    ui.run_begins(1, false);
    ui.opt_in_ends();
    ui.opt_in_begins();
    ui.track_produced(1, false);
    assert!(
        ui.enabling,
        "the Track event of the old run leaves the newer opt-in alone"
    );
    ui.run_begins(2, false);
    ui.track_produced(2, false);
    assert!(!ui.enabling, "the run of this opt-in confirms it");
}

#[test]
fn an_answer_counts_only_for_the_file_load_and_subtitle_it_was_asked_about() {
    let mut ui = AutoUi::default();
    ui.question_asked(track(2));
    assert!(ui.asking);
    assert!(ui.question_answered(track(2)));
    assert!(!ui.asking);

    // The same path opened again is another load.
    ui.question_asked(track(2));
    ui.file_load_begins();
    assert!(!ui.question_answered(track(2)));

    // Another subtitle of the same load is another question.
    ui.question_asked(track(2));
    assert!(!ui.question_answered(track(3)));

    // An answer with no question open is never current.
    assert!(!ui.question_answered(track(3)));
}

#[test]
fn withdrawing_the_open_question_sets_its_flag_and_without_one_does_nothing() {
    let mut ui = AutoUi::default();
    ui.question_withdrawn(true);
    assert!(!ui.file.asked, "nothing open: nothing changes");

    let stop = ui.question_asked(track(2));
    ui.file.asked = true;
    ui.question_withdrawn(false);
    assert!(stop.load(Ordering::SeqCst));
    assert!(
        ui.file.asked,
        "the user decided for this file: it is not asked again"
    );

    let stop = ui.question_asked(track(2));
    assert!(
        !stop.load(Ordering::SeqCst),
        "a new question has its own flag"
    );
    ui.question_withdrawn(true);
    assert!(stop.load(Ordering::SeqCst));
    assert!(
        !ui.file.asked,
        "other subtitles are shown: the question may come again"
    );

    // Once answered there is nothing to withdraw.
    let stop = ui.question_asked(track(2));
    assert!(ui.question_answered(track(2)));
    ui.question_withdrawn(true);
    assert!(!stop.load(Ordering::SeqCst));

    // A file load withdraws the question too.
    let stop = ui.question_asked(track(2));
    ui.file_load_begins();
    assert!(stop.load(Ordering::SeqCst));
}

#[test]
fn discarded_lookup_reports_its_request() {
    let events = Events::new();
    let pending = PendingLookup {
        events: Arc::clone(&events),
        request: Some(42),
    };
    let job = move || pending.dispatched();
    drop(job);
    assert!(matches!(
        events.take().as_slice(),
        [SpeechEvent::Translate(TranslateEvent::LookupAbandoned {
            request: 42
        })]
    ));
    // A lookup that ran says nothing more.
    let pending = PendingLookup {
        events: Arc::clone(&events),
        request: Some(43),
    };
    pending.dispatched();
    assert!(events.take().is_empty());
}

#[test]
fn a_failed_download_is_a_refusal_of_the_opt_in_but_a_failed_engine_is_not() {
    assert_eq!(
        auto::enable_result(true, TOutcome::Failed(TFail::Engine), false, false),
        auto::EnableResult::Done
    );
}

#[test]
fn a_not_ready_start_is_looked_at_again_once_per_opt_in() {
    let mut auto = AutoUi::default();
    auto.opt_in_begins();
    assert!(!auto.not_ready_again(), "the first one is tried again");
    assert!(auto.not_ready_again(), "the second one gives up");
    auto.opt_in_begins();
    assert!(!auto.not_ready_again(), "a new opt-in starts afresh");
}
