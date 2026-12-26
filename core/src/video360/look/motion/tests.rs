use super::*;
use crate::video360::look::INERTIA_MAX;

const SIZE: (f64, f64) = (1920.0, 1080.0);

fn view(yaw: f64, pitch: f64, fov: f64) -> ViewState {
    ViewState {
        yaw,
        pitch,
        roll: 0.0,
        fov,
    }
}

/// A drag of ten pointer moves, 10 ms apart, 20 px each, ending at 0.1 s.
fn fast_drag(m: &mut LookMotion) {
    m.begin_drag((0.0, 0.0));
    for i in 1..=10 {
        let to = (f64::from(i) * 20.0, 0.0);
        assert!(m.drag_to(to, f64::from(i) * 0.01, 90.0, SIZE).is_some());
    }
}

#[test]
fn a_drag_turns_the_view_with_the_pointer() {
    let mut m = LookMotion::default();
    m.begin_drag((0.0, 0.0));
    let change = m.drag_to((480.0, 0.0), 0.01, 90.0, SIZE).unwrap();
    let Change::Rotate { dyaw, dpitch } = change else {
        panic!("{change:?}");
    };
    assert!((dyaw + 22.5).abs() < 1e-9 && dpitch == 0.0);
    assert!(m.is_dragging());
}

#[test]
fn a_pointer_that_did_not_move_changes_nothing() {
    let mut m = LookMotion::default();
    m.begin_drag((5.0, 5.0));
    assert_eq!(m.drag_to((5.0, 5.0), 0.01, 90.0, SIZE), None);
}

#[test]
fn moving_without_a_drag_changes_nothing() {
    let mut m = LookMotion::default();
    assert_eq!(m.drag_to((5.0, 5.0), 0.01, 90.0, SIZE), None);
    assert!(!m.end_drag(0.0, true));
}

#[test]
fn a_release_within_the_rest_time_coasts() {
    let mut m = LookMotion::default();
    fast_drag(&mut m);
    assert!(m.end_drag(0.105, true));
    assert!(!m.is_dragging() && m.is_moving());
}

#[test]
fn a_release_after_a_rest_does_not_coast() {
    let mut m = LookMotion::default();
    fast_drag(&mut m);
    assert!(m.end_drag(0.5, true));
    assert!(!m.is_moving());
}

#[test]
fn a_release_without_coast_leaves_the_view_still() {
    let mut m = LookMotion::default();
    fast_drag(&mut m);
    assert!(m.end_drag(0.105, false));
    assert!(!m.is_moving());
}

#[test]
fn the_first_coast_step_counts_from_the_release() {
    let mut m = LookMotion::default();
    fast_drag(&mut m);
    m.end_drag(0.105, true);
    let Some(Change::Rotate { dyaw, .. }) = m.tick(0.105 + 0.05) else {
        panic!("no step");
    };
    // 50 ms at the release speed (negative: dragging right turns the view left), a little less
    // because the speed decays within the step.
    assert!(dyaw < -0.5 && dyaw > -INERTIA_MAX * 0.05, "{dyaw}");
}

#[test]
fn the_coast_covers_the_same_distance_at_any_frame_rate() {
    let total = |frame: f64| {
        let mut m = LookMotion::default();
        fast_drag(&mut m);
        m.end_drag(0.1, true);
        let (mut now, mut yaw) = (0.1, 0.0);
        while m.is_moving() {
            now += frame;
            if let Some(Change::Rotate { dyaw, .. }) = m.tick(now) {
                yaw += dyaw;
            }
            assert!(now < 20.0);
        }
        yaw
    };
    assert!((total(0.016) - total(0.032)).abs() < 0.2);
}

#[test]
fn the_coast_stops_below_the_stop_speed() {
    let mut m = LookMotion::default();
    fast_drag(&mut m);
    m.end_drag(0.1, true);
    let mut now = 0.1;
    let mut steps = 0;
    while m.is_moving() {
        now += 0.016;
        assert!(m.tick(now).is_some());
        steps += 1;
        assert!(steps < 1000);
    }
    assert_eq!(m.tick(now + 0.016), None);
}

#[test]
fn a_new_drag_stops_a_coast() {
    let mut m = LookMotion::default();
    fast_drag(&mut m);
    m.end_drag(0.1, true);
    m.begin_drag((0.0, 0.0));
    assert!(!m.is_moving());
    assert_eq!(m.tick(0.2), None);
}

#[test]
fn stop_ends_a_coast_and_a_reset_but_not_a_drag() {
    let mut m = LookMotion::default();
    fast_drag(&mut m);
    m.end_drag(0.1, true);
    m.stop();
    assert!(!m.is_moving());
    assert!(m.start_reset(view(40.0, 0.0, 90.0), view(0.0, 0.0, 90.0), 0.0));
    m.stop();
    assert!(!m.is_moving());
    m.begin_drag((0.0, 0.0));
    m.stop();
    assert!(m.is_dragging());
}

#[test]
fn a_tick_with_no_motion_is_nothing() {
    let mut m = LookMotion::default();
    assert_eq!(m.tick(1.0), None);
    assert!(!m.is_moving());
}

#[test]
fn a_reset_to_the_same_view_does_not_start() {
    let mut m = LookMotion::default();
    let v = view(10.0, 5.0, 90.0);
    assert!(!m.start_reset(v, v, 0.0));
    assert!(!m.is_moving());
}

#[test]
fn a_reset_is_eased_over_its_length() {
    let mut m = LookMotion::default();
    let (from, to) = (view(40.0, 20.0, 60.0), view(0.0, 0.0, 90.0));
    assert!(m.start_reset(from, to, 10.0));
    let Some(Change::Set(mid)) = m.tick(10.0 + RESET_DURATION / 2.0) else {
        panic!("no frame");
    };
    let t = f64::from(ease_out_cubic(0.5));
    assert!((mid.yaw - from.yaw * (1.0 - t)).abs() < 1e-9, "{mid:?}");
    assert!((mid.fov - (60.0 + 30.0 * t)).abs() < 1e-9, "{mid:?}");
    assert!(m.is_moving());
}

#[test]
fn the_end_of_a_reset_is_exactly_the_target() {
    let mut m = LookMotion::default();
    let to = ViewState {
        yaw: 12.5,
        pitch: -3.0,
        roll: 2.0,
        fov: 90.0,
    };
    m.start_reset(view(100.0, 30.0, 40.0), to, 0.0);
    assert_eq!(m.tick(RESET_DURATION + 0.01), Some(Change::Set(to)));
    assert!(!m.is_moving());
    assert_eq!(m.tick(1.0), None);
}

#[test]
fn a_reset_takes_the_short_way_round() {
    let mut m = LookMotion::default();
    m.start_reset(view(170.0, 0.0, 90.0), view(-170.0, 0.0, 90.0), 0.0);
    let Some(Change::Set(v)) = m.tick(RESET_DURATION * 0.01) else {
        panic!("no frame");
    };
    assert!(v.yaw > 170.0 || v.yaw < -170.0, "{}", v.yaw);
}

#[test]
fn a_drag_stops_a_reset() {
    let mut m = LookMotion::default();
    m.start_reset(view(40.0, 0.0, 90.0), view(0.0, 0.0, 90.0), 0.0);
    m.begin_drag((0.0, 0.0));
    assert!(!m.is_moving());
}
