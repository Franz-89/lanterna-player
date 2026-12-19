//! Severity of an on-screen notice: the icon beside it, the room the icon takes, how long it stays.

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

    /// Width taken from the pill by the icon and the gap after it, in dip.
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
    (text_w.ceil() + 2.0 * theme::OSD_PAD_X + 4.0 + severity.icon_extent())
        .min(theme::OSD_W)
        .min(client_w - 16.0)
        .max(1.0)
}

/// Room left for the text inside a pill `width` wide.
pub fn text_width(width: f32, severity: Severity) -> f32 {
    (width - 2.0 * theme::OSD_PAD_X - severity.icon_extent()).max(0.0)
}

#[cfg(test)]
mod tests;
