use super::sleep::{
    LADDER, PowerAnswer, next_setting, power_goes_ahead, read_power_answer, run_power, setting_text,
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
