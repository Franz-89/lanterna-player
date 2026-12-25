use super::sleep::{other_load, power_choice, run_power, setting_text};
use crate::platform::power::fake::RecordingPower;
use lanterna_core::media::sleep::{PowerChoice, SleepAction, SleepSetting};

#[test]
fn the_buttons_of_the_countdown_dialog_map_to_the_choices() {
    assert_eq!(power_choice(Some(1)), PowerChoice::Now);
    assert_eq!(power_choice(Some(0)), PowerChoice::Cancel);
    assert_eq!(power_choice(None), PowerChoice::Closed, "Esc");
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
fn the_intro_uses_the_selected_internal_audio_tracks_index_and_language() {
    use lanterna_core::media::tracks::{Track, TrackKind};
    use lanterna_core::subtitles::source::selected_audio_stream;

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
fn only_another_file_counts_as_the_user_being_awake() {
    assert!(
        !other_load(Some("a.mkv"), "a.mkv"),
        "late event or the Insta360 switch"
    );
    assert!(other_load(Some("a.mkv"), "b.mkv"));
    assert!(other_load(None, "a.mkv"));
}

#[test]
fn while_the_sleep_pause_is_on_its_way_no_prompt_tick_runs_and_the_end_of_the_file_stops() {
    use super::TickPlan;
    use lanterna_core::media::file_end::{FileEnd, FileEndFacts, decide_file_end};
    use lanterna_core::media::prompts::tick_plan;
    let ended = |sleep_stopped| {
        decide_file_end(FileEndFacts {
            sleep_stopped,
            next_finished_at_end: true,
            ..FileEndFacts::default()
        })
    };
    // `sleep_stopped` is what `on_series_timer` hands to the plan, with the beat's `fired`.
    assert_eq!(tick_plan(true, true), TickPlan::Hold);
    assert_eq!(ended(true), FileEnd::Stop);
    assert_eq!(tick_plan(false, true), TickPlan::Prompts);
    assert_eq!(ended(false), FileEnd::Advanced);
}
