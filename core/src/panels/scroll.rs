//! Scrolling arithmetic of the panels.

/// Distance of one notch of the wheel, and of one line key in a panel of rows.
pub const WHEEL_STEP: f32 = 48.0;

/// Keys that scroll a panel's content (besides the focus keys).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scroll {
    Line(i32),
    Page(i32),
    Home,
    End,
}

/// `scroll` moved by `delta`, kept within `0..=max`.
pub fn clamp_scroll(scroll: f32, delta: f32, max: f32) -> f32 {
    (scroll + delta).clamp(0.0, max)
}

/// Where a scroll key takes a panel at offset `scroll`: a line is `line` dip, a page is the viewport minus one
/// line (never less than one line).
pub fn scroll_key_offset(scroll: f32, key: Scroll, viewport: f32, max: f32, line: f32) -> f32 {
    match key {
        Scroll::Line(d) => clamp_scroll(scroll, d as f32 * line, max),
        Scroll::Page(d) => clamp_scroll(scroll, d as f32 * (viewport - line).max(line), max),
        Scroll::Home => 0.0,
        Scroll::End => max,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrolling_stays_within_the_content() {
        assert_eq!(clamp_scroll(10.0, 5.0, 100.0), 15.0);
        assert_eq!(clamp_scroll(10.0, -50.0, 100.0), 0.0);
        assert_eq!(clamp_scroll(90.0, 50.0, 100.0), 100.0);
        assert_eq!(clamp_scroll(0.0, 50.0, 0.0), 0.0);
    }

    #[test]
    fn line_and_page_keys_move_by_their_distance() {
        assert_eq!(
            scroll_key_offset(100.0, Scroll::Line(1), 300.0, 1000.0, 48.0),
            148.0
        );
        assert_eq!(
            scroll_key_offset(100.0, Scroll::Line(-1), 300.0, 1000.0, 48.0),
            52.0
        );
        // A page is the viewport less one line.
        assert_eq!(
            scroll_key_offset(100.0, Scroll::Page(1), 300.0, 1000.0, 48.0),
            352.0
        );
        assert_eq!(
            scroll_key_offset(400.0, Scroll::Page(-1), 300.0, 1000.0, 48.0),
            148.0
        );
    }

    #[test]
    fn a_short_viewport_still_pages_by_one_line() {
        assert_eq!(
            scroll_key_offset(0.0, Scroll::Page(1), 20.0, 1000.0, 48.0),
            48.0
        );
    }

    #[test]
    fn home_and_end_jump_to_the_ends() {
        assert_eq!(
            scroll_key_offset(500.0, Scroll::Home, 300.0, 1000.0, 48.0),
            0.0
        );
        assert_eq!(
            scroll_key_offset(500.0, Scroll::End, 300.0, 1000.0, 48.0),
            1000.0
        );
    }

    #[test]
    fn keys_do_not_leave_the_content() {
        assert_eq!(
            scroll_key_offset(990.0, Scroll::Page(1), 300.0, 1000.0, 48.0),
            1000.0
        );
        assert_eq!(
            scroll_key_offset(10.0, Scroll::Line(-1), 300.0, 1000.0, 48.0),
            0.0
        );
    }
}
