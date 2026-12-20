//! Severity of an on-screen notice: the icon beside it, the room the icon takes, how long it stays.
//! Same rules and picture as Windows (`windows/kit/src/theme/notice.rs`, `Canvas::notice_icon`).

use std::time::Duration;

use gtk::gsk;
use gtk::prelude::*;

use super::layout::Rect;
use crate::draw::paint::{Painter, line, rgba};
use crate::theme;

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

/// Most lines a notice wraps onto; the text past them ends in an ellipsis.
pub const MAX_LINES: usize = 3;

/// Height of one line of notice text, with room for tall scripts (dip).
pub const LINE_H: f32 = 24.0;

/// Height of a notice pill whose text takes `lines` lines (at least one, at most `MAX_LINES`).
/// One line gives exactly `OSD_PILL_H`; every further line adds `LINE_H`.
pub fn pill_height(lines: usize) -> f32 {
    let lines = lines.clamp(1, MAX_LINES);
    theme::OSD_PILL_H + LINE_H * (lines - 1) as f32
}

/// Height a pill of `lines` lines has beyond the one-line pill: how far the status pill below moves.
pub fn extra_height(lines: usize) -> f32 {
    pill_height(lines) - theme::OSD_PILL_H
}

/// Top of the text block inside a pill that holds `lines` lines: the padding above it is the
/// same as below it.
pub fn text_top(lines: usize) -> f32 {
    (pill_height(lines) - LINE_H * lines.clamp(1, MAX_LINES) as f32) / 2.0
}

/// Corner radius of the pill: fully round for one line, the same radius when it grows.
pub fn pill_radius() -> f32 {
    theme::OSD_PILL_H / 2.0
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
mod tests;
