//! When the app must keep the clock running.

use super::*;
use crate::settings::SkipMode;

#[test]
fn nothing_open_needs_no_clock() {
    let r = Rig::new();
    assert!(!r.needs_clock());
}

#[test]
fn a_skippable_chapter_needs_the_clock_unless_skipping_is_off() {
    let mut r = Rig::episode();
    assert!(r.needs_clock());
    r.f.skip_mode = SkipMode::Never;
    // The countdown of the following episode still needs it.
    assert!(r.needs_clock());
    r.s.playlist_changed(None, &r.f);
    assert!(!r.needs_clock());
}

#[test]
fn the_countdown_needs_the_clock_only_while_it_can_run() {
    let mut r = Rig::new();
    r.f.skip_mode = SkipMode::Never;
    r.open(&credits_only(), Some(FOLLOWING));
    assert!(r.needs_clock());
    r.f.auto_next = false;
    assert!(!r.needs_clock());
    r.f.auto_next = true;
    r.at(31.0);
    r.beat();
    r.s.next_cancel(&r.f);
    assert!(!r.needs_clock());
}

#[test]
fn a_visible_button_needs_the_clock_but_only_with_a_file_open() {
    let mut r = Rig::new();
    r.f.skip_mode = SkipMode::Never;
    r.open(&credits_only(), Some(FOLLOWING));
    r.at(31.0);
    r.beat();
    r.f.auto_next = false;
    assert!(r.s.next_shown());
    assert!(r.needs_clock());
    r.f.has_media = false;
    assert!(!r.needs_clock());
}

#[test]
fn the_sleep_timer_needs_the_clock_also_without_a_file() {
    let mut r = Rig::new();
    r.s.set_sleep(SleepSetting::Minutes(15), &r.f);
    r.f.has_media = false;
    assert!(r.needs_clock());
    r.s.set_sleep(SleepSetting::Off, &r.f);
    assert!(!r.needs_clock());
}

#[test]
fn a_pause_not_reported_yet_a_countdown_and_a_fade_need_the_clock() {
    let mut r = Rig::plain();
    r.run_out_the_timer(1);
    assert!(r.needs_clock(), "the pause is on its way");
    r.f.paused = true;
    r.state_changed();
    assert!(!r.needs_clock());

    let mut r = Rig::plain();
    r.f.sleep_action = SleepAction::Suspend;
    r.run_out_the_timer(1);
    r.f.paused = true;
    r.state_changed();
    assert!(r.needs_clock(), "the power countdown runs");

    let mut r = Rig::plain();
    r.s.set_sleep(SleepSetting::EndOfFile, &r.f);
    r.at(35.0);
    r.beat();
    assert!(r.s.needs_clock(&r.f));
    r.s.set_sleep(SleepSetting::Off, &r.f);
    assert!(!r.needs_clock());
}
