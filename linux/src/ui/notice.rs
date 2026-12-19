//! Severity of an on-screen notice: the icon beside it, the room the icon takes, how long it stays.
//! Same rules and picture as Windows (`windows/kit/src/notice.rs`, `Canvas::notice_icon`).

use std::time::Duration;

use gtk::gsk;
use gtk::prelude::*;

use super::layout::Rect;
use super::paint::{Painter, rgba};
use crate::theme::{self, Color};

/// How serious a notice is. `Info` keeps the plain look; the others carry an icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Severity {
    /// A setting changed or an action succeeded.
    #[default]
    Info,
    /// Something works, but degraded or only in part.
    Warning,
    /// An action failed.
    Error,
}

impl Severity {
    pub fn has_icon(self) -> bool {
        self != Severity::Info
    }

    /// How long a notice of this severity stays at full opacity. Problems are read, not glanced at.
    pub fn hold(self) -> Duration {
        match self {
            Severity::Info => theme::OSD_HOLD,
            Severity::Warning | Severity::Error => theme::OSD_HOLD_NOTICE,
        }
    }

    /// Width taken from the pill by the icon and the gap after it.
    pub fn icon_extent(self) -> f32 {
        if self.has_icon() {
            theme::OSD_ICON + theme::OSD_ICON_GAP
        } else {
            0.0
        }
    }
}

/// Width of the notice pill for a text `text_w` wide, never wider than `OSD_W` or the window
/// (`client_w`).
pub fn pill_width(text_w: f32, severity: Severity, client_w: f32) -> f32 {
    (text_w.ceil() + 2.0 * theme::OSD_PAD_X + 4.0 + severity.icon_extent())
        .min(theme::OSD_W)
        .min(client_w - 16.0)
        .max(1.0)
}

/// Room left for the text inside a pill `width` wide.
pub fn text_width(width: f32, severity: Severity) -> f32 {
    (width - 2.0 * theme::OSD_PAD_X - severity.icon_extent()).max(0.0)
}

/// Straight line with flat ends, as Direct2D draws it.
fn line(p: &Painter, a: (f32, f32), b: (f32, f32), width: f32, c: Color) {
    let path = gsk::PathBuilder::new();
    path.move_to(a.0, a.1);
    path.line_to(b.0, b.1);
    p.snap
        .append_stroke(&path.to_path(), &gsk::Stroke::new(width), &rgba(c));
}

/// The severity icon in the square `r`: an amber triangle for a warning, a red disc for an error.
/// The shapes differ so that the severity does not depend on colour alone.
pub fn draw_icon(p: &Painter, severity: Severity, r: Rect) {
    let (cx, d) = (r.x + r.w / 2.0, r.w.min(r.h));
    let cy = r.y + r.h / 2.0;
    let (fill, mark) = match severity {
        Severity::Info => return,
        Severity::Warning => (theme::NOTICE_WARNING, theme::NOTICE_WARNING_MARK),
        Severity::Error => (theme::NOTICE_ERROR, theme::NOTICE_ERROR_MARK),
    };
    // The mark: a stem from `y0` and a dot below it, together `span` tall.
    let exclaim = |y0: f32, span: f32, stem: f32| {
        let w = (d * 0.15).max(1.4);
        line(p, (cx, y0), (cx, y0 + span * stem), w, mark);
        p.fill_circle(cx, y0 + span * 0.88, w * 0.62, mark);
    };
    match severity {
        Severity::Error => {
            p.fill_circle(cx, cy, d / 2.0, fill);
            exclaim(cy - d * 0.27, d * 0.54, 0.60);
        }
        _ => {
            let (h, half) = (d * 0.92, d / 2.0);
            let top = cy - h / 2.0;
            let path = gsk::PathBuilder::new();
            path.move_to(cx, top);
            path.line_to(cx + half, top + h);
            path.line_to(cx - half, top + h);
            path.close();
            p.snap
                .append_fill(&path.to_path(), gsk::FillRule::Winding, &rgba(fill));
            exclaim(top + h * 0.34, h * 0.52, 0.60);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_keeps_its_width_and_the_others_grow_by_the_icon() {
        let plain = pill_width(100.0, Severity::Info, 1000.0);
        assert_eq!(plain, 100.0 + 2.0 * theme::OSD_PAD_X + 4.0);
        assert_eq!(
            plain,
            super::super::layout::osd_width(100.0, 1000.0),
            "the plain pill is the one the casting status uses"
        );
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
    }

    #[test]
    fn problems_stay_longer_than_changes() {
        assert_eq!(Severity::Info.hold(), theme::OSD_HOLD);
        assert_eq!(Severity::Warning.hold(), theme::OSD_HOLD_NOTICE);
        assert_eq!(Severity::Error.hold(), theme::OSD_HOLD_NOTICE);
        assert!(!Severity::Info.has_icon() && Severity::Error.has_icon());
    }
}
