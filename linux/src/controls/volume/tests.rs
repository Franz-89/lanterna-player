use super::*;

#[test]
fn volume_track_round_trips_normal_and_boost_values() {
    for width in [48.0, 64.0] {
        let track = VolumeTrack::new(width);
        assert!(((track.boost_start - track.normal_end) * width - theme::CHAPTER_GAP).abs() < 1e-5);
        for value in [0.0, 50.0, 100.0, 115.0, VOLUME_MAX] {
            let knob = track.knob((value / VOLUME_MAX) as f32);
            assert_eq!(track.volume(knob, false), value);
            if value > 100.0 {
                assert!(knob > track.boost_start);
            }
        }
        assert_eq!(track.volume(1.0, true), VOLUME_MAX);
        assert_eq!(track.knob(1.0), 1.0);
    }
}

#[test]
fn volume_gap_and_drag_snap_land_at_unity() {
    let track = VolumeTrack::new(64.0);
    for fraction in [
        track.normal_end,
        track.knob(NORMAL_FRACTION),
        track.boost_start,
    ] {
        assert_eq!(track.volume(fraction, false), 100.0);
    }
    for value in [96.0, 98.0, 102.0, 104.0] {
        let knob = track.knob((value / VOLUME_MAX) as f32);
        assert_eq!(track.volume(knob, false), value);
        let expected = if (value - 100.0).abs() <= 3.0 {
            100.0
        } else {
            value
        };
        assert_eq!(track.volume(knob, true), expected);
    }
}

#[test]
fn volume_split_notch_appears_when_knob_covers_unity_gap() {
    let track = VolumeTrack::new(64.0);
    let rect = Rect::new(10.0, 28.0, 64.0, 4.0);
    let unity_x = rect.x + rect.w * track.knob(NORMAL_FRACTION);
    let notch = track
        .split_notch(rect, unity_x, 30.0, theme::BAR_KNOB_REST_R)
        .expect("notch shown at 100%");
    assert!((notch.w - theme::CHAPTER_GAP).abs() < 1e-5);
    assert!(notch.x < unity_x && notch.right() > unity_x);
    assert!(
        track
            .split_notch(rect, rect.x, 30.0, theme::BAR_KNOB_REST_R)
            .is_none()
    );
}

#[test]
fn leaving_speaker_at_zero_width_cancels_pending_expansion() {
    let (hovered, step) = decide_volume_expand(VolumeExpandState::default(), true, true, 0.0);
    assert_eq!(
        hovered,
        VolumeExpandState {
            expand_wanted: true,
            collapse_armed: false
        }
    );
    assert_eq!(step, VolumeExpandStep::StartExpand);
    assert!(is_volume_expanded(0.0, true, false));

    // Leaving before the first animation tick arms no timer and frees the auto-hide again.
    let (left, step) = decide_volume_expand(hovered, false, true, 0.0);
    assert_eq!(left, VolumeExpandState::default());
    assert_eq!(step, VolumeExpandStep::CancelPendingExpand);
    assert!(!is_volume_expanded(0.0, false, false));
}

#[test]
fn leaving_after_expansion_arms_collapse_and_hiding_controls_collapses_now() {
    let expanded = VolumeExpandState {
        expand_wanted: true,
        collapse_armed: false,
    };
    let (armed, step) = decide_volume_expand(expanded, false, true, 0.4);
    assert_eq!(
        armed,
        VolumeExpandState {
            expand_wanted: false,
            collapse_armed: true
        }
    );
    assert_eq!(step, VolumeExpandStep::ArmCollapseTimer);
    assert!(is_volume_expanded(0.4, false, true));

    // Coming back cancels the timer and opens it again.
    let (reentered, step) = decide_volume_expand(armed, true, true, 0.4);
    assert!(reentered.expand_wanted && !reentered.collapse_armed);
    assert_eq!(step, VolumeExpandStep::StartExpand);

    // Hiding the controls closes it at once, with no delay.
    let (hidden, step) = decide_volume_expand(reentered, false, false, 1.0);
    assert_eq!(hidden, VolumeExpandState::default());
    assert_eq!(step, VolumeExpandStep::CollapseNow);
}
