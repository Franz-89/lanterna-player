use super::*;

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
