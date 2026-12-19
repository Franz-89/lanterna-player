use super::*;

#[test]
fn displayed_size_needs_both_numbers() {
    assert_eq!(
        parse_displayed(Some("360"), Some("640"), None),
        Some((360, 640))
    );
    assert_eq!(parse_displayed(Some("0"), Some("640"), None), None);
    assert_eq!(parse_displayed(Some("x"), Some("640"), None), None);
    assert_eq!(parse_displayed(None, Some("640"), None), None);
}

#[test]
fn a_quarter_turn_swaps_the_displayed_size() {
    let size = |rotate| parse_displayed(Some("640"), Some("360"), Some(rotate));
    assert_eq!(size("0"), Some((640, 360)));
    assert_eq!(size("90"), Some((360, 640)));
    assert_eq!(size("180"), Some((640, 360)));
    assert_eq!(size("270"), Some((360, 640)));
    assert_eq!(size("junk"), Some((640, 360)));
    // The anamorphic width mpv reports is kept.
    assert_eq!(
        parse_displayed(Some("1280"), Some("360"), Some("0")),
        Some((1280, 360))
    );
}
