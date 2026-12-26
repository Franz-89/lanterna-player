use super::*;

#[test]
fn rows_that_fit_follow_the_height() {
    // 330 dip leaves room for two rows under the small lantern.
    assert_eq!(visible_rows(330.0, 5), 2);
    assert_eq!(visible_rows(330.0, 2), 2);
    assert_eq!(visible_rows(120.0, 5), 0);
    assert_eq!(visible_rows(800.0, 5), 5);
}

#[test]
fn the_block_always_fits_the_window_it_was_limited_for() {
    for height in [200.0, 330.0, 480.0, 1000.0] {
        let rows = visible_rows(height, 10);
        if rows > 0 {
            assert!(block_height(rows) <= height - WINDOW_MARGIN);
        }
    }
    assert_eq!(block_height(3), lantern_slot() + 134.0 + 3.0 * 46.0 + 6.0);
}

#[test]
fn the_buttons_share_one_line_in_the_middle() {
    assert_eq!(buttons(448.0, 154.0, 1), [(147.0, 154.0)]);
    assert_eq!(buttons(448.0, 154.0, 2), [(64.0, 154.0), (230.0, 154.0)]);
    // A narrow block shrinks them.
    assert_eq!(buttons(212.0, 154.0, 2), [(0.0, 100.0), (112.0, 100.0)]);
}
