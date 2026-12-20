use super::sleep::{LADDER, next_setting, power_goes_ahead, run_power, setting_text};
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
fn only_the_deadline_or_the_button_goes_ahead() {
    assert!(power_goes_ahead(true, false));
    assert!(power_goes_ahead(false, true));
    assert!(
        !power_goes_ahead(false, false),
        "Esc and Cancel keep the PC on"
    );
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
