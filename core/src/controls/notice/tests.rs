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

#[test]
fn a_short_notice_keeps_the_pill_height() {
    assert_eq!(pill_height(1), theme::OSD_PILL_H);
    assert_eq!(pill_height(0), theme::OSD_PILL_H);
    assert_eq!(text_top(1) * 2.0 + LINE_H, theme::OSD_PILL_H);
}

#[test]
fn every_line_adds_its_height_up_to_the_cap() {
    assert_eq!(pill_height(2), theme::OSD_PILL_H + LINE_H);
    assert_eq!(pill_height(3), theme::OSD_PILL_H + 2.0 * LINE_H);
    assert_eq!(pill_height(9), pill_height(MAX_LINES));
    assert_eq!(MAX_LINES, 3);
}

#[test]
fn the_text_block_is_centred_in_a_taller_pill() {
    for n in 1..=MAX_LINES {
        assert_eq!(text_top(n) * 2.0 + LINE_H * n as f32, pill_height(n));
    }
}

#[test]
fn the_status_pill_moves_down_by_the_extra_lines() {
    assert_eq!(extra_height(1), 0.0);
    assert_eq!(extra_height(3), 2.0 * LINE_H);
    assert_eq!(extra_height(7), extra_height(MAX_LINES));
}

#[test]
fn a_status_is_in_the_middle_or_below_the_notice() {
    let below = 20.0 + theme::OSD_PILL_H + 8.0;
    assert_eq!(status_top(720.0, 20.0, 0.0, false), 338.0);
    assert_eq!(status_top(160.0, 20.0, 0.0, false), below, "a low window");
    assert_eq!(status_top(720.0, 20.0, 24.0, true), below + 24.0);
}
