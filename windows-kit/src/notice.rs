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
        if self.has_icon() { theme::OSD_ICON + theme::OSD_ICON_GAP } else { 0.0 }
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
mod tests {
    use super::*;

    #[test]
    fn info_keeps_its_width_and_the_others_grow_by_the_icon() {
        let plain = pill_width(100.0, Severity::Info, 1000.0);
        assert_eq!(plain, 100.0 + 2.0 * theme::OSD_PAD_X + 4.0);
        for s in [Severity::Warning, Severity::Error] {
            assert_eq!(pill_width(100.0, s, 1000.0), plain + theme::OSD_ICON + theme::OSD_ICON_GAP);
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
        assert_eq!(text_width(w - Severity::Warning.icon_extent(), Severity::Info), 104.0);
    }

    #[test]
    fn the_long_plain_hold_sits_between_the_others() {
        assert!(theme::OSD_HOLD < theme::OSD_HOLD_LONG && theme::OSD_HOLD_LONG < theme::OSD_HOLD_NOTICE);
        assert_eq!(Severity::Info.hold().max(theme::OSD_HOLD_LONG), theme::OSD_HOLD_LONG);
        assert_eq!(Severity::Error.hold().max(theme::OSD_HOLD_LONG), theme::OSD_HOLD_NOTICE);
    }

    #[test]
    fn problems_stay_longer_than_changes() {
        assert_eq!(Severity::Info.hold(), theme::OSD_HOLD);
        assert_eq!(Severity::Warning.hold(), theme::OSD_HOLD_NOTICE);
        assert_eq!(Severity::Error.hold(), theme::OSD_HOLD_NOTICE);
        assert!(!Severity::Info.has_icon() && Severity::Error.has_icon());
    }
}
