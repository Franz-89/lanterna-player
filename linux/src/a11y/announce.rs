//! What a screen reader is told when something happens without the focus moving: the on-screen
//! messages (volume, seek, track changes, errors). Same mapping as the macOS and Windows apps:
//! every announcement is queued after the speech in progress and never interrupts it (macOS posts
//! them all at medium priority, Windows as "ActionCompleted" notifications).

/// How urgent an announcement is (GTK's `GtkAccessibleAnnouncementPriority`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    Medium,
}

impl Priority {
    pub(crate) fn gtk(self) -> gtk::AccessibleAnnouncementPriority {
        match self {
            Priority::Medium => gtk::AccessibleAnnouncementPriority::Medium,
        }
    }
}

/// What to announce for an on-screen message with this text, if anything: nothing for an empty
/// message or while a slider is being dragged with the pointer (the messages then follow every
/// pixel, and the screen reader reads the slider's value on its own), otherwise the text with the one priority every message has (errors too, as on macOS,
/// so that an error never cuts off what is being read).
pub fn announcement(text: &str, slider_dragged: bool) -> Option<(String, Priority)> {
    let text = text.trim();
    (!text.is_empty() && !slider_dragged).then(|| (text.to_owned(), Priority::Medium))
}

/// The largest volume a screen reader may set: the player's limit while playing here, 100 while
/// the window controls a TV.
pub fn volume_max(casting: bool) -> f64 {
    if casting {
        100.0
    } else {
        lanterna_core::VOLUME_MAX
    }
}
