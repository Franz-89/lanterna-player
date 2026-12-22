use super::*;

#[test]
fn a_minutes_timer_counts_down_and_ends_once() {
    let mut t = SleepTimer::default();
    assert!(!t.is_active());
    t.set(SleepSetting::Minutes(15), 1_000);
    assert_eq!(t.minutes_left(1_000), Some(15));
    assert_eq!(t.minutes_left(1_000 + 14 * 60_000 + 1), Some(1));
    assert!(!t.tick(1_000 + 15 * 60_000 - 1));
    assert!(t.tick(1_000 + 15 * 60_000));
    assert!(!t.is_active());
    assert!(!t.tick(1_000 + 20 * 60_000));
}

#[test]
fn changing_the_setting_restarts_the_clock() {
    let mut t = SleepTimer::default();
    t.set(SleepSetting::Minutes(15), 0);
    t.set(SleepSetting::Minutes(60), 5 * 60_000);
    assert_eq!(t.minutes_left(5 * 60_000), Some(60));
    t.set(SleepSetting::Off, 6 * 60_000);
    assert_eq!(t.minutes_left(6 * 60_000), None);
    assert!(!t.tick(10_000_000));
}

#[test]
fn the_volume_fades_over_the_last_ten_seconds() {
    let mut t = SleepTimer::default();
    t.set(SleepSetting::Minutes(15), 0);
    let end = 15 * 60_000;
    assert_eq!(t.minutes_gain(end - 11_000), 1.0);
    assert!((t.minutes_gain(end - 5_000) - 0.5).abs() < 1e-9);
    assert_eq!(t.minutes_gain(end), 0.0);
    assert_eq!(fade_gain(FADE_MS), 1.0);
}

#[test]
fn end_of_file_waits_for_any_file_end() {
    let mut t = SleepTimer::default();
    t.set(SleepSetting::EndOfFile, 0);
    assert_eq!(t.end_gain(100.0, false), 1.0);
    assert!((t.end_gain(2.5, false) - 0.25).abs() < 1e-9);
    assert!(t.file_ended(false));
    assert!(!t.is_active());
    assert!(!t.file_ended(true));
}

#[test]
fn end_of_playlist_waits_for_the_last_file() {
    let mut t = SleepTimer::default();
    t.set(SleepSetting::EndOfPlaylist, 0);
    assert!(t.plays_through());
    assert_eq!(t.end_gain(2.0, false), 1.0);
    assert!(t.end_gain(2.0, true) < 1.0);
    assert!(!t.file_ended(false));
    assert!(t.is_active());
    assert!(t.file_ended(true));
}

#[test]
fn only_suspend_and_shutdown_get_a_countdown() {
    assert!(!SleepAction::Pause.needs_countdown());
    assert!(!SleepAction::Close.needs_countdown());
    assert!(SleepAction::Suspend.needs_countdown());
    assert!(SleepAction::Shutdown.needs_countdown());
    assert_eq!(SleepAction::default(), SleepAction::Pause);
}

#[test]
fn the_sleep_key_goes_round_the_ladder() {
    let mut s = SleepSetting::Off;
    let mut seen = vec![s];
    for _ in 0..LADDER.len() {
        s = s.next();
        seen.push(s);
    }
    assert_eq!(
        seen,
        vec![
            SleepSetting::Off,
            SleepSetting::Minutes(15),
            SleepSetting::Minutes(30),
            SleepSetting::Minutes(60),
            SleepSetting::Minutes(90),
            SleepSetting::EndOfFile,
            SleepSetting::EndOfPlaylist,
            SleepSetting::Off,
        ]
    );
}

#[test]
fn a_setting_off_the_ladder_starts_over_from_off() {
    assert_eq!(SleepSetting::Minutes(45).next(), SleepSetting::Minutes(15));
}

#[test]
fn a_label_shows_the_minutes_left_or_else_the_chosen_ones() {
    assert_eq!(SleepSetting::Minutes(30).label_minutes(Some(12)), Some(12));
    assert_eq!(SleepSetting::Minutes(30).label_minutes(None), Some(30));
    assert_eq!(SleepSetting::Off.label_minutes(Some(12)), None);
    assert_eq!(SleepSetting::EndOfFile.label_minutes(None), None);
    assert_eq!(SleepSetting::EndOfPlaylist.label_minutes(Some(3)), None);
}

#[test]
fn only_do_it_now_or_an_unanswered_deadline_carries_the_power_action_out() {
    use PowerChoice::*;
    assert_eq!(read_power_answer(Now, false), PowerAnswer::Now);
    assert_eq!(read_power_answer(Now, true), PowerAnswer::Now);
    assert_eq!(read_power_answer(Cancel, false), PowerAnswer::Cancelled);
    assert_eq!(read_power_answer(Cancel, true), PowerAnswer::Cancelled);
    assert_eq!(read_power_answer(Closed, true), PowerAnswer::Expired);
    assert_eq!(read_power_answer(Closed, false), PowerAnswer::Cancelled);
}

#[test]
fn an_expired_answer_goes_ahead_only_after_the_deadline() {
    assert!(power_goes_ahead(PowerAnswer::Now, false));
    assert!(power_goes_ahead(PowerAnswer::Now, true));
    assert!(!power_goes_ahead(PowerAnswer::Cancelled, true));
    assert!(!power_goes_ahead(PowerAnswer::Cancelled, false));
    assert!(power_goes_ahead(PowerAnswer::Expired, true));
    assert!(!power_goes_ahead(PowerAnswer::Expired, false));
}
