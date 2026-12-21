use super::sleep::{
    LADDER, PowerAnswer, fade_allowed, next_setting, other_load, power_goes_ahead,
    read_power_answer, run_power, setting_text,
};
use crate::platform::power::fake::RecordingPower;
use lanterna_core::media::sleep::{SleepAction, SleepSetting};

#[test]
fn the_sleep_key_walks_the_ladder_and_comes_back_to_off() {
    let mut setting = SleepSetting::Off;
    let mut seen = Vec::new();
    for _ in 0..LADDER.len() {
        setting = next_setting(setting);
        seen.push(setting);
    }
    assert_eq!(seen.last(), Some(&SleepSetting::Off));
    assert_eq!(seen[0], SleepSetting::Minutes(15));
    assert!(seen.contains(&SleepSetting::EndOfFile));
    assert!(seen.contains(&SleepSetting::EndOfPlaylist));
}

#[test]
fn a_minutes_value_that_is_not_on_the_ladder_restarts_it() {
    assert_eq!(
        next_setting(SleepSetting::Minutes(7)),
        SleepSetting::Minutes(15)
    );
}

#[test]
fn only_the_button_or_an_unanswered_deadline_goes_ahead() {
    assert_eq!(read_power_answer(Some(1), false), PowerAnswer::Now);
    assert_eq!(read_power_answer(Some(0), false), PowerAnswer::Cancelled);
    assert_eq!(
        read_power_answer(None, false),
        PowerAnswer::Cancelled,
        "Esc"
    );
    assert_eq!(read_power_answer(None, true), PowerAnswer::Expired);
    assert_eq!(
        read_power_answer(Some(0), true),
        PowerAnswer::Cancelled,
        "a Cancel that arrives with the deadline still cancels"
    );
    assert!(power_goes_ahead(PowerAnswer::Now, false));
    assert!(power_goes_ahead(PowerAnswer::Expired, true));
    assert!(!power_goes_ahead(PowerAnswer::Expired, false));
    assert!(!power_goes_ahead(PowerAnswer::Cancelled, true));
}

#[test]
fn only_suspend_and_shutdown_call_the_system() {
    let power = RecordingPower::default();
    for action in SleepAction::ALL {
        run_power(&power, action).unwrap();
    }
    assert_eq!(*power.0.borrow(), ["suspend", "shutdown"]);
}

#[test]
fn the_message_of_a_minutes_timer_shows_what_is_left() {
    let text = setting_text(SleepSetting::Minutes(30), Some(12));
    assert!(text.contains("12"), "{text}");
    assert!(!text.contains("30"), "{text}");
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
        serde_json::from_value(serde_json::json!({
            "version": 2, "id": id, "seconds": 5.0, "episode_seconds": 60.0,
            "audio_index": 0, "hashes": vec![1; 100], "times": vec![0; 100]
        }))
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
fn the_beat_where_the_sleep_timer_fires_runs_no_prompt_tick() {
    use super::{TickPlan, tick_plan};
    assert_eq!(tick_plan(true, true), TickPlan::Sleeping);
    assert_eq!(tick_plan(true, false), TickPlan::Sleeping);
    assert_eq!(tick_plan(false, true), TickPlan::Prompts);
    assert_eq!(tick_plan(false, false), TickPlan::Held);
}

#[test]
fn a_fade_gives_the_volume_back_when_casting_or_passthrough_starts_or_the_file_closes() {
    assert!(fade_allowed(false, false, true));
    assert!(!fade_allowed(true, false, true));
    assert!(!fade_allowed(false, true, true));
    assert!(!fade_allowed(false, false, false));
}

#[test]
fn only_another_file_counts_as_the_user_being_awake() {
    assert!(
        !other_load(Some("a.mkv"), "a.mkv"),
        "late event or the Insta360 switch"
    );
    assert!(other_load(Some("a.mkv"), "b.mkv"));
    assert!(other_load(None, "a.mkv"));
}

#[test]
fn the_pause_of_the_timer_holds_the_next_episode_until_it_is_reported() {
    use super::next::{FileEnd, decide_file_end};
    use super::{TickPlan, tick_plan};
    // The beat after the timer fired: still waiting for the pause.
    assert_eq!(tick_plan(true, true), TickPlan::Sleeping);
    assert_eq!(
        decide_file_end(true, false, true, false, false, false, true),
        FileEnd::Stop,
        "the end of the file is held while the pause is on its way"
    );
    assert_eq!(
        decide_file_end(false, false, true, false, false, false, true),
        FileEnd::Advanced,
        "nothing stays held once the pause was reported or the user resumed"
    );
}
