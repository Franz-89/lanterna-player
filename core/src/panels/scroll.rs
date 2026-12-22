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

/// Top and height of the scroll-bar thumb of a track starting at `top` and `viewport` tall, or `None` when
/// everything fits. `min_thumb` is the shortest thumb allowed (never more than the track).
pub fn scroll_thumb(
    top: f32,
    viewport: f32,
    scroll: f32,
    max_scroll: f32,
    min_thumb: f32,
) -> Option<(f32, f32)> {
    if max_scroll <= 0.0 {
        return None;
    }
    let h =
        (viewport * viewport / (viewport + max_scroll)).clamp(min_thumb.min(viewport), viewport);
    Some((top + (viewport - h) * scroll / max_scroll, h))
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

    #[test]
    fn thumb_is_absent_when_everything_fits() {
        assert_eq!(scroll_thumb(60.0, 300.0, 0.0, 0.0, 0.0), None);
    }

    #[test]
    fn thumb_is_proportional_and_follows_the_scroll() {
        // viewport 300, content 400: the thumb is 300 * 300 / 400 = 225 tall.
        let (y, h) = scroll_thumb(60.0, 300.0, 0.0, 100.0, 0.0).unwrap();
        assert_eq!((y, h), (60.0, 225.0));
        let (y, _) = scroll_thumb(60.0, 300.0, 100.0, 100.0, 0.0).unwrap();
        assert_eq!(y, 60.0 + 75.0);
        let (y, _) = scroll_thumb(60.0, 300.0, 50.0, 100.0, 0.0).unwrap();
        assert_eq!(y, 60.0 + 37.5);
    }

    #[test]
    fn thumb_honours_the_minimum_length() {
        let (_, h) = scroll_thumb(0.0, 100.0, 0.0, 10_000.0, 12.0).unwrap();
        assert_eq!(h, 12.0);
        // The minimum never exceeds the track.
        let (_, h) = scroll_thumb(0.0, 8.0, 0.0, 10_000.0, 12.0).unwrap();
        assert_eq!(h, 8.0);
    }
}
