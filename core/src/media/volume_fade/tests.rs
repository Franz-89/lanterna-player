use super::*;

#[test]
fn the_fade_scales_the_users_volume_and_gives_it_back() {
    let mut f = VolumeFade::default();
    assert!(!f.is_fading());
    assert_eq!(f.drive(0.5, true, 80.0), Some(40.0));
    assert_eq!(f.base(), Some(80.0));
    // The player reports the volume the fade asked for: no user change.
    assert_eq!(f.drive(0.25, true, 40.0), Some(20.0));
    assert_eq!(f.base(), Some(80.0));
    assert_eq!(f.drive(1.0, true, 20.0), Some(80.0));
    assert!(!f.is_fading());
    assert_eq!(f.restore(80.0), None);
}

#[test]
fn a_volume_the_user_sets_during_the_fade_is_the_one_given_back() {
    let mut f = VolumeFade::default();
    f.drive(0.5, true, 80.0);
    assert_eq!(f.drive(0.5, true, 60.0), Some(30.0));
    assert_eq!(f.base(), Some(60.0));
    assert_eq!(f.restore(60.0), Some(60.0));
    assert_eq!(f.base(), None);
}

#[test]
fn a_change_the_fade_has_not_seen_yet_is_not_lost_when_it_ends() {
    let mut f = VolumeFade::default();
    f.drive(0.5, true, 80.0);
    // The user set 60 and the fade ends before the next beat.
    assert_eq!(f.restore(60.0), Some(60.0));
    // The fade's own volume reported back: the user's own volume stays the base.
    f.drive(0.5, true, 80.0);
    assert_eq!(f.restore(40.0), Some(80.0));
}

#[test]
fn a_late_report_of_an_earlier_fade_volume_is_not_a_user_change() {
    let mut f = VolumeFade::default();
    f.drive(0.9, true, 100.0);
    f.drive(0.8, true, 90.0);
    f.drive(0.7, true, 80.0);
    // The player still reports the volume of two steps ago.
    assert_eq!(f.drive(0.6, true, 90.0), Some(60.0));
    assert_eq!(f.base(), Some(100.0));
}

#[test]
fn the_user_volume_within_the_tolerance_of_a_sent_one_counts_as_the_fade() {
    let mut f = VolumeFade::default();
    f.drive(0.5, true, 80.0);
    f.drive(0.5, true, 40.4);
    assert_eq!(f.base(), Some(80.0));
    f.drive(0.5, true, 39.3);
    assert_eq!(f.base(), Some(39.3));
}

#[test]
fn only_the_last_volumes_asked_for_are_remembered() {
    let mut f = VolumeFade::default();
    f.drive(0.9, true, 100.0);
    for gain in [0.8, 0.7, 0.6, 0.5] {
        let current = f.sent.last().copied().unwrap();
        f.drive(gain, true, current);
    }
    assert_eq!(f.sent.len(), SENT_KEPT);
    assert_eq!(f.base(), Some(100.0));
    // The first volume asked for (90) fell out: reporting it is now a user change.
    f.drive(0.4, true, 90.0);
    assert_eq!(f.base(), Some(90.0));
}

#[test]
fn a_fade_that_may_not_run_gives_the_volume_back() {
    let mut f = VolumeFade::default();
    assert_eq!(f.drive(0.5, false, 70.0), None);
    assert!(!f.is_fading());
    f.drive(0.5, true, 70.0);
    assert_eq!(f.drive(0.4, false, 35.0), Some(70.0));
    assert!(!f.is_fading());
}

#[test]
fn a_full_gain_with_no_fade_does_nothing() {
    let mut f = VolumeFade::default();
    assert_eq!(f.drive(1.0, true, 50.0), None);
    assert_eq!(f.drive(2.0, true, 50.0), None);
}

#[test]
fn the_fade_is_allowed_with_a_file_open_and_no_cast_or_passthrough() {
    assert!(fade_allowed(false, false, true));
    assert!(!fade_allowed(true, false, true));
    assert!(!fade_allowed(false, true, true));
    assert!(!fade_allowed(false, false, false));
}
