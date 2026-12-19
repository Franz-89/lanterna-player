use super::*;

#[test]
fn easing_is_monotonic_and_clamped() {
    assert_eq!(ease_out_cubic(0.0), 0.0);
    assert_eq!(ease_out_cubic(1.0), 1.0);
    assert!(ease_out_cubic(0.5) > 0.5);
    assert_eq!(ease_out_cubic(-3.0), 0.0);
    assert_eq!(ease_out_cubic(9.0), 1.0);
}

#[test]
fn animates_then_finishes_and_goes_idle() {
    let t0 = Instant::now();
    let mut a = Animator::default();
    assert!(!a.is_active());
    a.start(Target::Controls, 0.0, 1.0, Duration::from_millis(100), t0);
    assert!(a.is_active());
    let mid = a.tick(t0 + Duration::from_millis(50));
    assert!(mid[0].1 > 0.5 && mid[0].1 < 1.0);
    assert!(a.is_active());
    assert_eq!(
        a.tick(t0 + Duration::from_millis(100)),
        vec![(Target::Controls, 1.0)]
    );
    assert!(!a.is_active());
    assert!(a.tick(t0 + Duration::from_millis(200)).is_empty());
}

#[test]
fn unchanged_value_needs_no_ticks() {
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
    a.start(Target::Glyph, 0.0, 1.0, Duration::from_millis(100), t0);
    a.cancel(Target::Glyph);
    let values = a.tick(t0);
    assert_eq!(values.len(), 1);
    assert!((values[0].1 - 0.4).abs() < 1e-6);
}
