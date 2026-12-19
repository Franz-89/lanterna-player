use super::*;

#[test]
fn easing_is_monotonic_and_clamped() {
    assert_eq!(ease_out_cubic(0.0), 0.0);
    assert_eq!(ease_out_cubic(1.0), 1.0);
    assert!(ease_out_cubic(0.5) > 0.5, "ease-out starts fast");
    assert_eq!(ease_out_cubic(-3.0), 0.0);
    assert_eq!(ease_out_cubic(9.0), 1.0);
    let mut last = 0.0;
    for i in 0..=20 {
        let v = ease_out_cubic(i as f32 / 20.0);
        assert!(v >= last);
        last = v;
    }
}

#[test]
fn spatial_motion_settles_without_changing_opacity() {
    assert_eq!(settle(0.0), 0.0);
    assert_eq!(settle(1.0), 1.0);
    assert!(settle(0.95) > 1.0);
    assert!((0..=100).all(|i| settle(i as f32 / 100.0) <= 1.025));
}

#[test]
fn animates_then_finishes_and_goes_idle() {
    let t0 = Instant::now();
    let mut a = Animator::default();
    assert!(!a.is_active());
    a.start(Target::Controls, 0.0, 1.0, Duration::from_millis(100), t0);
    assert!(a.is_active());
    let mid = a.tick(t0 + Duration::from_millis(50));
    assert_eq!(mid.len(), 1);
    assert!(mid[0].1 > 0.5 && mid[0].1 < 1.0);
    assert!(a.is_active());
    let end = a.tick(t0 + Duration::from_millis(100));
    assert_eq!(end, vec![(Target::Controls, 1.0)]);
    assert!(!a.is_active());
    assert!(a.tick(t0 + Duration::from_millis(200)).is_empty());
}

#[test]
fn unchanged_opacity_needs_no_ticks() {
    let mut a = Animator::default();
    a.start(
        Target::Osd,
        1.0,
        1.0,
        Duration::from_millis(100),
        Instant::now(),
    );
    assert!(!a.is_active());
}

#[test]
fn restarting_replaces_and_cancel_removes() {
    let t0 = Instant::now();
    let mut a = Animator::default();
    a.start(Target::Osd, 0.0, 1.0, Duration::from_millis(100), t0);
    a.start(Target::Osd, 0.4, 0.0, Duration::from_millis(100), t0);
    assert_eq!(a.tick(t0).len(), 1);
    a.start(Target::Glyph, 0.0, 1.0, Duration::ZERO, t0);
    a.start(Target::ViewReset, 0.0, 1.0, Duration::from_millis(250), t0);
    a.cancel(Target::ViewReset);
    let values = a.tick(t0);
    assert!(values.contains(&(Target::Glyph, 1.0)));
    assert!(
        values
            .iter()
            .any(|(t, v)| *t == Target::Osd && (*v - 0.4).abs() < 1e-6)
    );
    assert!(a.is_active(), "the OSD animation is still running");
    a.tick(t0 + Duration::from_secs(1));
    assert!(!a.is_active());
}
