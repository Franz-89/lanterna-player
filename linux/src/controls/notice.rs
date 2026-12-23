//! The icon of a notice over the video. The rules of the notices are the core's.

use gtk::gsk;
use gtk::prelude::*;

pub use lanterna_core::controls::notice::*;

use super::layout::Rect;
use crate::draw::paint::{Painter, line, rgba};
use crate::theme;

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
