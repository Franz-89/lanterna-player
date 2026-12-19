use super::*;

#[test]
fn glyphs_render_as_light_shapes_with_alpha() {
    for g in [glyph::PLAY, glyph::PAUSE, glyph::PREVIOUS, glyph::NEXT] {
        let px = render_glyph(g, 24).expect("rendering");
        let covered = px.iter().filter(|p| **p >> 24 > 128).count();
        assert!(
            covered > 20 && covered < 24 * 24 / 2,
            "glyph {g:?} covers {covered} pixels"
        );
        assert!(
            px.iter().all(|p| p & 0x00FF_FFFF == 0x00FF_FFFF),
            "colour is white"
        );
    }
}

#[test]
fn progress_mapping() {
    assert_eq!(
        progress_for(true, false, false, 30.0, 120.0),
        Progress::Normal(250)
    );
    assert_eq!(
        progress_for(true, true, false, 30.0, 120.0),
        Progress::Paused(250)
    );
    assert_eq!(
        progress_for(true, false, false, 500.0, 120.0),
        Progress::Normal(1000)
    );
    assert_eq!(
        progress_for(true, false, false, -5.0, 120.0),
        Progress::Normal(0)
    );
    assert_eq!(
        progress_for(false, false, false, 30.0, 120.0),
        Progress::None
    );
    assert_eq!(
        progress_for(true, false, true, 120.0, 120.0),
        Progress::None
    );
    assert_eq!(progress_for(true, false, false, 30.0, 0.0), Progress::None);
    assert_eq!(
        progress_for(true, false, false, 30.0, f64::NAN),
        Progress::None
    );
}

#[test]
fn progress_gate_throttles_values_not_states() {
    let t0 = Instant::now();
    let ms = |n| t0 + Duration::from_millis(n);
    let mut g = ProgressGate::default();
    assert_eq!(g.next(Progress::Normal(10), t0), Some(Progress::Normal(10)));
    assert_eq!(g.next(Progress::Normal(10), ms(100)), None, "same value");
    assert_eq!(g.next(Progress::Normal(11), ms(200)), None, "too soon");
    assert_eq!(
        g.next(Progress::Paused(11), ms(210)),
        Some(Progress::Paused(11)),
        "state change is immediate"
    );
    assert_eq!(
        g.next(Progress::Paused(12), ms(600)),
        None,
        "too soon after the last send"
    );
    assert_eq!(
        g.next(Progress::Paused(12), ms(710)),
        Some(Progress::Paused(12))
    );
    assert_eq!(g.next(Progress::None, ms(720)), Some(Progress::None));
    g.reset();
    assert_eq!(
        g.next(Progress::None, ms(730)),
        Some(Progress::None),
        "resent after reset"
    );
}

#[test]
fn tooltips_are_truncated_and_terminated() {
    let t = tip(&"x".repeat(400));
    assert_eq!(t[258], u16::from(b'x'));
    assert_eq!(t[259], 0);
    assert_eq!(tip("ab")[..3], [97, 98, 0]);
}
