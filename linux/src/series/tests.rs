use super::SkipShown;
use super::skip::skip_prompt;
use super::sleep::{run_power, setting_text};
use crate::i18n::{self, Key};
use crate::platform::power::{Power, fake::RecordingPower};
use lanterna_core::media::chapters::ChapterKind;
use lanterna_core::media::sleep::{SleepAction, SleepSetting};

#[test]
fn only_suspend_and_shutdown_call_the_system() {
    let power = RecordingPower::default();
    for action in SleepAction::ALL {
        let result = std::rc::Rc::new(std::cell::Cell::new(false));
        let seen = std::rc::Rc::clone(&result);
        run_power(&power, action, Box::new(move |r| seen.set(r.is_ok())));
        assert!(result.get());
    }
    assert_eq!(*power.calls.borrow(), ["suspend", "shutdown"]);
}

#[test]
fn an_action_the_system_cannot_do_is_not_offered() {
    let none: &dyn Power = &RecordingPower::default();
    assert!(none.can(SleepAction::Pause) && none.can(SleepAction::Close));
    assert!(!none.can(SleepAction::Suspend) && !none.can(SleepAction::Shutdown));
    let both = RecordingPower {
        suspend_ok: true,
        shutdown_ok: true,
        ..Default::default()
    };
    let both: &dyn Power = &both;
    assert!(both.can(SleepAction::Suspend) && both.can(SleepAction::Shutdown));
}

#[test]
fn logind_answers_that_allow_an_action() {
    use crate::platform::power::allows;
    assert!(allows("yes"));
    assert!(allows("challenge"));
    assert!(!allows("no"));
    assert!(!allows("na"));
    assert!(!allows(""));
}

#[test]
fn the_message_of_a_minutes_timer_shows_what_is_left() {
    let text = setting_text(SleepSetting::Minutes(30), Some(12));
    assert!(text.contains("12"), "{text}");
    assert!(!text.contains("30"), "{text}");
}

#[test]
fn the_skip_button_keeps_its_action_and_message() {
    let intro = ChapterKind::Intro;
    let offer = skip_prompt(SkipShown::Offer(intro), Some("Skipping in 3 s".into())).unwrap();
    assert_eq!(offer.label, i18n::text(Key::SkipIntro));
    assert_eq!(offer.message.as_deref(), Some("Skipping in 3 s"));
    assert!(!offer.end);
    let undo = skip_prompt(
        SkipShown::Undo(intro),
        Some(i18n::text(Key::SkippedIntro).into()),
    )
    .unwrap();
    assert_eq!(undo.label, i18n::text(Key::SkipUndo));
    assert_eq!(undo.message.as_deref(), Some(i18n::text(Key::SkippedIntro)));
    assert!(skip_prompt(SkipShown::Hidden, None).is_none());
    assert!(
        skip_prompt(SkipShown::Offer(ChapterKind::Credits), None)
            .unwrap()
            .end
    );
}

#[test]
fn the_intro_is_looked_up_once_the_file_can_be_fingerprinted() {
    use super::intro::lookup_due;
    use std::path::Path;
    let file = Path::new("a.mkv");
    // Opened before its audio track was known: nothing looked up, then the track arrives.
    assert!(!lookup_due(None, None));
    assert!(lookup_due(Some(file), None));
    // Already looked up (also after a manual audio track change): no second lookup.
    assert!(!lookup_due(Some(file), Some(file)));
    // A replacement can publish a pathless state before the next load supplies its path.
    assert!(!lookup_due(None, Some(file)));
    // Another file (N / P) is due again.
    assert!(lookup_due(Some(Path::new("b.mkv")), Some(file)));
}

#[test]
fn a_failed_forget_recovers_the_saved_mark_and_preserves_a_known_mark_if_reading_fails() {
    use super::intro::IntroState;
    use lanterna_core::media::intro::IntroMark;

    let mark = |id: &str| -> IntroMark {
        let numbers = vec!["1"; 100].join(", ");
        toml::from_str(&format!(
            "version = 2\nid = \"{id}\"\nseconds = 5.0\nepisode_seconds = 60.0\naudio_index = 0\nhashes = [{numbers}]\ntimes = [{numbers}]\n"
        ))
        .unwrap()
    };
    let mut intro = IntroState::default();
    let old = mark("0000000000000001");
    let new = mark("0000000000000002");
    assert!(intro.restore_saved_mark(Some(old)));
    assert!(intro.restore_saved_mark(Some(new.clone())));
    assert!(!intro.restore_saved_mark(None));
    assert!(!intro.restore_saved_mark(Some(new)));
}

#[test]
fn the_folder_scan_owns_lookup_until_it_is_replaced_or_the_source_changes() {
    use super::intro::IntroState;
    use std::sync::atomic::Ordering;

    let mut intro = IntroState::default();
    intro.set_folder(Some("show".into()));
    let lookup = intro.start_lookup();
    let old = intro.start_scan();
    assert!(lookup.load(Ordering::SeqCst));
    assert!(intro.defer_lookup());
    intro.set_folder(Some("show".into()));
    assert!(intro.accepts_scan(&old));
    assert!(!old.load(Ordering::SeqCst));

    let new = intro.start_scan();
    assert!(old.load(Ordering::SeqCst));
    assert!(!intro.accepts_scan(&old));
    assert!(intro.accepts_scan(&new));
    intro.set_folder(Some("other show".into()));
    assert!(new.load(Ordering::SeqCst));
    assert!(!intro.defer_lookup());

    let lookup = intro.start_lookup();
    intro.set_folder(None);
    assert!(lookup.load(Ordering::SeqCst));
    let scan = intro.start_scan();
    intro.set_folder(Some("next show".into()));
    assert!(scan.load(Ordering::SeqCst));
    let scan = intro.start_scan();
    intro.set_folder(None);
    assert!(scan.load(Ordering::SeqCst));
    assert!(!intro.accepts_scan(&scan));
}

#[test]
fn intro_results_are_scoped_to_the_episode_identity_and_mark() {
    use super::intro::IntroState;
    use lanterna_core::media::intro::{EpisodeIdentity, Found};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("episode.mkv");
    std::fs::write(&path, b"episode").unwrap();
    let old = EpisodeIdentity::read(&path).unwrap();
    let found = Found {
        start: 5.0,
        end: 15.0,
        votes: 100,
        partial: false,
    };
    let mut intro = IntroState::default();
    intro.record_result(old.clone(), "mark-a", Some(found));
    assert_eq!(intro.result_for(old.clone(), "mark-a"), Some(Some(found)));
    assert_eq!(intro.result_for(old, "mark-b"), None);

    std::fs::write(&path, b"new episode").unwrap();
    let new = EpisodeIdentity::read(&path).unwrap();
    assert_eq!(intro.result_for(new.clone(), "mark-a"), None);
    intro.record_result(new.clone(), "mark-a", None);
    assert_eq!(intro.result_for(new, "mark-a"), Some(None));
}

#[test]
fn the_intro_uses_the_selected_internal_audio_tracks_index_and_language() {
    use lanterna_core::media::tracks::{Track, TrackKind};
    use lanterna_core::speech::source::selected_audio_stream;

    let track = |id, kind, lang: &str, external| Track {
        id,
        kind,
        title: None,
        lang: Some(lang.into()),
        codec: None,
        default: false,
        forced: false,
        external,
        albumart: false,
        image: false,
    };
    let tracks = [
        track(2, TrackKind::Video, "ita", false),
        track(1, TrackKind::Audio, "spa", false),
        track(2, TrackKind::Subtitle, "fra", false),
        track(2, TrackKind::Audio, "eng", false),
        track(3, TrackKind::Audio, "deu", true),
    ];
    let (index, selected) = selected_audio_stream(&tracks, Some(2)).unwrap();
    assert_eq!(index, 1);
    assert_eq!(selected.lang.as_deref(), Some("eng"));
    assert!(selected_audio_stream(&tracks, Some(3)).is_none());
}

#[test]
fn a_countdown_whose_dialog_never_answers_ends_a_second_after_the_deadline() {
    use super::sleep::countdown_is_stuck;
    assert!(!countdown_is_stuck(30_000, 30_000));
    assert!(!countdown_is_stuck(30_999, 30_000));
    assert!(countdown_is_stuck(31_000, 30_000));
}

#[test]
fn the_sleep_hold_lasts_from_the_firing_until_the_user_resumes() {
    use super::SleepHold::{None, Paused, Pausing};
    // The pause is not reported yet: held, even though the file still reads as playing.
    assert_eq!(Pausing(1000).advance(false, 1250), Pausing(1000));
    assert!(Pausing(1000).advance(false, 1250).is_held());
    // Reported: held for as long as it stays paused.
    assert_eq!(Pausing(1000).advance(true, 1500), Paused);
    assert_eq!(Paused.advance(true, 60_000), Paused);
    // The user resumes: nothing stays held.
    assert_eq!(Paused.advance(false, 61_000), None);
    // A file that was already paused and resumed before it was reported does not hold for ever.
    assert_eq!(Pausing(1000).advance(false, 3000), None);
    assert_eq!(None.advance(false, 0), None);
}

#[test]
fn only_another_load_counts_as_the_user_being_awake() {
    use super::other_load;
    use std::time::{Duration, Instant};
    let a = Instant::now();
    let b = a + Duration::from_secs(1);
    assert!(!other_load(Some(a), a), "late event of the same load");
    assert!(other_load(Some(a), b));
    assert!(other_load(None, a));
}

#[test]
fn the_preview_switch_keeps_the_countdown_and_a_manual_reopen_does_not() {
    use super::{follow_preview, other_load};
    use std::time::{Duration, Instant};
    let original = Instant::now();
    let preview = original + Duration::from_secs(2);
    // The preview takes the original's place under the same session: the countdown follows it.
    let followed = follow_preview(Some(original), Some(original), preview);
    assert_eq!(followed, Some(preview));
    assert!(!other_load(followed, preview));
    // A countdown decided for some other load is left alone.
    assert_eq!(follow_preview(None, Some(original), preview), None);
    // The user reopening the file by hand is a new load that is not the one the countdown knows.
    let reopened = preview + Duration::from_secs(5);
    assert!(other_load(followed, reopened));
}

#[test]
fn while_the_sleep_pause_lasts_no_prompt_tick_runs_and_the_end_of_the_file_stops() {
    use super::SleepHold;
    use lanterna_core::media::file_end::{FileEnd, FileEndFacts, decide_file_end};
    use lanterna_core::media::prompts::{TickPlan, tick_plan};
    let ended = |held| {
        decide_file_end(FileEndFacts {
            sleep_stopped: held,
            next_finished_at_end: true,
            ..FileEndFacts::default()
        })
    };
    let held = SleepHold::Pausing(1000).is_held();
    assert_eq!(tick_plan(held, true), TickPlan::Hold);
    assert_eq!(ended(held), FileEnd::Stop);
    // The user resumed: nothing stays held.
    let held = SleepHold::Paused.advance(false, 2000).is_held();
    assert_eq!(tick_plan(held, true), TickPlan::Prompts);
    assert_eq!(ended(held), FileEnd::Advanced);
}
