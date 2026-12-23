//! The messages over the video: the pill of a notice, how serious it is (the icon beside it, how long it stays), and
//! the pill of a lasting status below it.

use std::time::Duration;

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

/// Width of the notice pill for a text `text_w` wide, never wider than `OSD_W` or the window (`client_w`).
pub fn pill_width(text_w: f32, severity: Severity, client_w: f32) -> f32 {
    (text_w.ceil() + 2.0 * theme::OSD_PAD_X + theme::OSD_PILL_SLACK + severity.icon_extent())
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

/// Height of one line of notice text, with room for tall scripts.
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

/// Where a status pill starts: in the middle of a video `area_h` tall, or right below the notice where that is taken.
/// `notice_top` is where a notice starts and `extra` what its lines add ([`extra_height`]). `compact` is a window with
/// room for one line under the other only (Picture-in-Picture, the audio window).
pub fn status_top(area_h: f32, notice_top: f32, extra: f32, compact: bool) -> f32 {
    let below = notice_top + theme::OSD_PILL_H + 8.0 + extra;
    if compact {
        below
    } else {
        ((area_h - theme::OSD_PILL_H) / 2.0).max(below)
    }
}

#[cfg(test)]
mod tests;
