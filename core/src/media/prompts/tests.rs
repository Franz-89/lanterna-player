use super::*;

fn ready() -> PromptFacts {
    PromptFacts {
        has_media: true,
        series_profile: true,
        ..PromptFacts::default()
    }
}

#[test]
fn prompts_need_an_open_series_file_and_a_free_video() {
    assert!(prompts_allowed(ready()));
    assert!(!prompts_allowed(PromptFacts::default()));
    for blocked in [
        PromptFacts {
            has_media: false,
            ..ready()
        },
        PromptFacts {
            loading: true,
            ..ready()
        },
        PromptFacts {
            series_profile: false,
            ..ready()
        },
        PromptFacts {
            pip: true,
            ..ready()
        },
        PromptFacts {
            casting: true,
            ..ready()
        },
        PromptFacts {
            eof_reached: true,
            ..ready()
        },
        PromptFacts {
            overlay_open: true,
            ..ready()
        },
        PromptFacts {
            question_open: true,
            ..ready()
        },
    ] {
        assert!(!prompts_allowed(blocked), "{blocked:?}");
    }
}

#[test]
fn a_beat_runs_the_prompts_only_when_nothing_holds_them() {
    assert_eq!(tick_plan(false, true), TickPlan::Prompts);
    assert_eq!(tick_plan(false, false), TickPlan::Hold);
    // The beat in which the sleep timer fired holds the skip button too, allowed or not.
    assert_eq!(tick_plan(true, true), TickPlan::Hold);
    assert_eq!(tick_plan(true, false), TickPlan::Hold);
}

#[test]
fn autoplay_settings_are_off_for_repeat_loop_and_end_of_file_timer() {
    let on = |sleep, repeat, ab| autoplay_settings_enabled(true, sleep, repeat, ab);
    assert!(on(SleepSetting::Off, false, false));
    assert!(on(SleepSetting::Minutes(30), false, false));
    assert!(on(SleepSetting::EndOfPlaylist, false, false));
    assert!(!on(SleepSetting::EndOfFile, false, false));
    assert!(!on(SleepSetting::Off, true, false));
    assert!(!on(SleepSetting::Off, false, true));
    assert!(!autoplay_settings_enabled(
        false,
        SleepSetting::Off,
        false,
        false
    ));
}

#[test]
fn autoplay_is_eligible_with_a_trigger_a_following_episode_and_no_cancel() {
    assert!(autoplay_eligible(true, true, true, false));
    assert!(!autoplay_eligible(false, true, true, false));
    assert!(!autoplay_eligible(true, false, true, false));
    assert!(!autoplay_eligible(true, true, false, false));
    assert!(!autoplay_eligible(true, true, true, true));
}

#[test]
fn only_a_fresh_unmodified_escape_or_enter_acts_on_the_button() {
    let key =
        |k, modified, repeat, focus, active| next_prompt_key(k, modified, repeat, focus, active);
    let esc = Some(NextKey::Escape);
    let enter = Some(NextKey::Enter);
    assert_eq!(
        key(esc, false, false, false, true),
        Some(PromptKeyAction::Cancel)
    );
    assert_eq!(
        key(esc, false, false, true, true),
        Some(PromptKeyAction::Cancel)
    );
    assert_eq!(
        key(enter, false, false, false, true),
        Some(PromptKeyAction::PlayNow)
    );
    assert_eq!(key(enter, false, false, true, true), None);
    assert_eq!(key(esc, true, false, false, true), None);
    assert_eq!(key(enter, true, false, false, true), None);
    assert_eq!(key(esc, false, true, false, true), None);
    assert_eq!(key(enter, false, true, false, true), None);
    assert_eq!(key(esc, false, false, false, false), None);
    assert_eq!(key(enter, false, false, false, false), None);
    assert_eq!(key(None, false, false, false, true), None);
}
