use super::*;

#[test]
fn pip_is_400_wide_at_the_video_aspect() {
    assert_eq!(pip_size(16.0 / 9.0, 400, None), (400, 225));
    assert_eq!(pip_size(4.0 / 3.0, 400, None), (400, 300));
    assert_eq!(pip_size(1.0, 400, None), (400, 400));
}

#[test]
fn pip_width_never_goes_below_the_minimum() {
    assert_eq!(pip_size(16.0 / 9.0, 100, None), (240, 135));
    assert_eq!(pip_size(16.0 / 9.0, 240, None), (240, 135));
}

#[test]
fn portrait_pip_is_tall_but_fits_the_screen() {
    assert_eq!(pip_size(9.0 / 16.0, 400, None), (400, 711));
    // Capped to 864 px (80 % of 1080): still the same aspect, narrower.
    let (w, h) = pip_size(9.0 / 16.0, 400, Some(500));
    assert_eq!((w, h), (281, 500));
    // The cap never pushes the width below the minimum.
    let (w, _) = pip_size(9.0 / 16.0, 400, Some(100));
    assert_eq!(w, 240);
}

#[test]
fn absurd_aspects_are_clamped() {
    // Very wide videos keep a usable height (the picture is letterboxed).
    assert_eq!(pip_size(100.0, 400, None), (400, PIP_MIN_H));
    assert_eq!(pip_size(4.0, 400, None), (400, PIP_MIN_H));
    assert_eq!(pip_size(0.0, 400, None), (400, 1600));
}

#[test]
fn pip_remembers_the_normal_window_and_gives_it_back() {
    let mut pip = PipState::default();
    assert!(pip.saved_geometry().is_none());
    assert!(pip.begin((1280, 720), true));
    // A second enter changes nothing.
    assert!(!pip.begin((400, 225), false));
    // While on, the geometry to save is the normal one, never the compact one.
    assert_eq!(pip.saved_geometry(), Some(((1280, 720), true)));
    let back = pip.end().unwrap();
    assert_eq!((back.size, back.maximized), ((1280, 720), true));
    assert!(pip.saved_geometry().is_none());
    assert!(pip.end().is_none());
    assert!(pip.begin((900, 500), false));
    assert_eq!(pip.end().unwrap().size, (900, 500));
}

#[test]
fn each_pip_session_has_its_own_number() {
    let mut pip = PipState::default();
    let before = pip.session;
    pip.begin((900, 500), false);
    let during = pip.session;
    pip.end();
    pip.begin((900, 500), false);
    assert!(during != before && pip.session != during);
    // A settling that started in an earlier session sees the number change and stops.
    assert!(pip.session > during);
}
