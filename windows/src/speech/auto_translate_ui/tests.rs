use super::*;

use super::super::translate_ui::SubtitleSource;
use super::state::PendingLookup;
use super::state::ReadinessState;
use crate::speech::{SpeechEvent, TranslateEvent};
use crate::video::engine::CoreEvent;
use crate::video::engine::Events;
use lanterna_core::speech::TranslationModel;
use std::sync::Arc;
use std::sync::atomic::Ordering;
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
fn discarded_lookup_reports_its_request() {
    let events = Events::new();
    let pending = PendingLookup {
        events: Arc::clone(&events),
        request: Some(42),
    };
    let job = move || pending.dispatched();
    drop(job);
    assert!(matches!(
        events.drain().as_slice(),
        [CoreEvent::Speech(SpeechEvent::Translate(
            TranslateEvent::LookupAbandoned { request: 42 }
        ))]
    ));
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
fn an_opt_in_looks_again_after_a_start_that_was_not_ready_but_only_once() {
    let mut ui = AutoUi::default();
    ui.opt_in_begins();
    assert!(!ui.not_ready_again());
    assert!(ui.not_ready_again());
    ui.opt_in_begins();
    assert!(!ui.not_ready_again(), "a new opt-in starts afresh");
}

#[test]
fn an_answer_counts_only_for_the_file_load_and_subtitle_it_was_asked_about() {
    let track = |id| Some(SubtitleSource::Track(id));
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
    let track = |id| Some(SubtitleSource::Track(id));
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
fn readiness_is_dropped_when_the_plan_changes_or_disappears() {
    let mut r = ReadinessState::default();
    let req = r.begin(TranslationModel::Light).expect("probe starts");
    // The plan disappears while the probe is in flight: its reply must not be accepted afterwards.
    r.sync(None);
    assert!(!r.accept(req, TranslationModel::Light, false));
    assert_eq!(r.missing_for(TranslationModel::Light), None);

    // The same plan coming back is a new plan: what was known before is not trusted.
    let req = r
        .begin(TranslationModel::Light)
        .expect("a new probe starts");
    assert!(r.accept(req, TranslationModel::Light, false));
    assert_eq!(r.missing_for(TranslationModel::Light), Some(false));
    r.sync(Some(TranslationModel::Light));
    assert_eq!(
        r.missing_for(TranslationModel::Light),
        Some(false),
        "same plan, same knowledge"
    );
    r.sync(None);
    assert_eq!(r.missing_for(TranslationModel::Light), None);
    r.sync(Some(TranslationModel::Light));
    assert_eq!(r.missing_for(TranslationModel::Light), None);
}

#[test]
fn readiness_of_another_model_is_ignored() {
    let mut r = ReadinessState::default();
    let req1 = r
        .begin(TranslationModel::Light)
        .expect("first probe starts");
    assert_eq!(
        r.begin(TranslationModel::Light),
        None,
        "duplicate in-flight probe is suppressed"
    );

    // Reply for the wrong model with the same request number is ignored.
    assert!(!r.accept(req1, TranslationModel::Accurate, false));
    assert_eq!(r.missing_for(TranslationModel::Light), None);
    assert_eq!(r.missing_for(TranslationModel::Accurate), None);

    // Switching the effective plan to Accurate starts a new generation; late Light reply is ignored.
    let req2 = r
        .begin(TranslationModel::Accurate)
        .expect("plan change starts a fresh probe");
    assert_ne!(req1, req2);
    assert!(!r.accept(req1, TranslationModel::Light, false));
    assert!(!r.accept(req2, TranslationModel::Light, false));

    // Matching request and model is accepted and only answers for that model.
    assert!(r.accept(req2, TranslationModel::Accurate, false));
    assert_eq!(r.missing_for(TranslationModel::Accurate), Some(false));
    assert_eq!(r.missing_for(TranslationModel::Light), None);

    // Invalidation drops known readiness and rejects stale replies.
    r.invalidate();
    assert_eq!(r.missing_for(TranslationModel::Accurate), None);
    assert!(!r.accept(req2, TranslationModel::Accurate, true));
}
