use super::*;

#[test]
fn info_keeps_its_width_and_the_others_grow_by_the_icon() {
    let plain = pill_width(100.0, Severity::Info, 1000.0);
    assert_eq!(plain, 100.0 + 2.0 * theme::OSD_PAD_X + 4.0);
    for s in [Severity::Warning, Severity::Error] {
        assert_eq!(
            pill_width(100.0, s, 1000.0),
            plain + theme::OSD_ICON + theme::OSD_ICON_GAP
        );
    }
}

#[test]
fn the_pill_stays_inside_the_window_and_the_maximum() {
    assert_eq!(pill_width(2000.0, Severity::Error, 1000.0), theme::OSD_W);
    assert_eq!(pill_width(2000.0, Severity::Warning, 300.0), 284.0);
    assert_eq!(pill_width(10.0, Severity::Error, 0.0), 1.0);
}

#[test]
fn text_gets_what_the_icon_leaves() {
    let w = pill_width(100.0, Severity::Warning, 1000.0);
    assert_eq!(text_width(w, Severity::Warning), 104.0);
    assert_eq!(text_width(40.0, Severity::Error), 0.0);
    assert_eq!(
        text_width(w - Severity::Warning.icon_extent(), Severity::Info),
        104.0
    );
}

#[test]
fn the_long_plain_hold_sits_between_the_others() {
    assert!(
        theme::OSD_HOLD < theme::OSD_HOLD_LONG && theme::OSD_HOLD_LONG < theme::OSD_HOLD_NOTICE
    );
    assert_eq!(
        Severity::Info.hold().max(theme::OSD_HOLD_LONG),
        theme::OSD_HOLD_LONG
    );
    assert_eq!(
        Severity::Error.hold().max(theme::OSD_HOLD_LONG),
        theme::OSD_HOLD_NOTICE
    );
}

#[test]
fn problems_stay_longer_than_changes() {
    assert_eq!(Severity::Info.hold(), theme::OSD_HOLD);
    assert_eq!(Severity::Warning.hold(), theme::OSD_HOLD_NOTICE);
    assert_eq!(Severity::Error.hold(), theme::OSD_HOLD_NOTICE);
    assert!(!Severity::Info.has_icon() && Severity::Error.has_icon());
}
