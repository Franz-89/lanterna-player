use super::*;

#[test]
fn tab_reaches_the_panel_past_the_last_stop_and_back_past_the_first() {
    assert!(leaves_the_bar(Some(4), 5, false));
    assert!(!leaves_the_bar(Some(3), 5, false));
    assert!(leaves_the_bar(Some(0), 5, true));
    assert!(!leaves_the_bar(Some(1), 5, true));
}

#[test]
fn without_a_ring_only_shift_tab_goes_to_the_panel() {
    assert!(leaves_the_bar(None, 5, true));
    assert!(!leaves_the_bar(None, 5, false));
}
