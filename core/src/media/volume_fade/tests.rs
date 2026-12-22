use super::*;

#[test]
fn the_fade_scales_the_users_volume_and_ending_it_gives_it_back() {
    let mut f = VolumeFade::new(80.0);
    assert!(!f.is_fading());
    assert_eq!(f.output(), 80.0);
    assert_eq!(f.set_gain(0.5), 40.0);
    assert!(f.is_fading());
    assert_eq!(f.user(), 80.0);
    assert_eq!(f.set_gain(0.25), 20.0);
    assert_eq!(f.user(), 80.0);
    assert_eq!(f.set_gain(1.0), 80.0);
    assert!(!f.is_fading());
}

#[test]
fn a_volume_the_user_sets_during_the_fade_is_taken_at_once() {
    let mut f = VolumeFade::new(80.0);
    f.set_gain(0.5);
    // Whatever the player reports (or does not report), the user's volume is already 60.
    assert_eq!(f.set_user(60.0), 30.0);
    assert_eq!(f.user(), 60.0);
    assert_eq!(f.set_gain(1.0), 60.0);
}

#[test]
fn a_volume_set_just_before_quitting_is_the_one_saved() {
    let mut f = VolumeFade::new(80.0);
    f.set_gain(0.1);
    f.set_user(55.0);
    // Nothing beat in between: the volume to save is still the user's.
    assert_eq!(f.user(), 55.0);
}

#[test]
fn a_fade_whose_readings_are_late_for_seconds_keeps_the_users_volume() {
    let mut f = VolumeFade::new(100.0);
    // Many fade steps with no report from the player at all: only the fade's own state counts.
    for step in 1..=40 {
        f.set_gain(1.0 - f64::from(step) / 50.0);
    }
    assert_eq!(f.user(), 100.0);
    assert!((f.output() - 20.0).abs() < 1e-9);
    assert_eq!(f.set_gain(1.0), 100.0);
}

#[test]
fn the_gain_stays_between_zero_and_one() {
    let mut f = VolumeFade::new(100.0);
    assert_eq!(f.set_gain(-1.0), 0.0);
    assert_eq!(f.set_gain(2.0), 100.0);
    assert_eq!(f.set_gain(f64::NAN), 100.0);
    assert!(!f.is_fading());
}

#[test]
fn the_output_never_passes_the_users_volume_so_the_limit_holds() {
    let mut f = VolumeFade::new(130.0);
    assert_eq!(f.set_gain(0.5), 65.0);
    assert!(f.output() <= f.user());
    f.set_gain(1.0);
    assert_eq!(f.output(), 130.0);
}

#[test]
fn the_fade_is_allowed_with_a_file_open_and_no_cast_or_passthrough() {
    assert!(fade_allowed(false, false, true));
    assert!(!fade_allowed(true, false, true));
    assert!(!fade_allowed(false, true, true));
    assert!(!fade_allowed(false, false, false));
}

#[test]
fn a_fade_that_may_not_run_asks_for_the_users_volume_back() {
    // Casting or passthrough starts, or the file closes: whatever the timer wants, ask for 1.
    assert_eq!(gain_to_ask(0.3, false), 1.0);
    assert_eq!(gain_to_ask(0.3, true), 0.3);
    assert_eq!(gain_to_ask(1.7, true), 1.0);
    assert_eq!(gain_to_ask(-1.0, true), 0.0);
    assert_eq!(gain_to_ask(f64::NAN, true), 1.0);
}
