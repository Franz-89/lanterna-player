//! The statistics panel: technical facts about the open file in the glass panel of the settings
//! (read-only rows and a copy button, like windows/src/panels/statistics.rs). The values are read
//! on the player's queue once a second while the panel is open, and never otherwise.

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::glib;
use lanterna_core::engine::player::PlaybackStatistics;
use lanterna_core::panels::statistics::{statistics_report, statistics_rows};

use crate::app::state::Inner;
use crate::i18n::{self, Key};
use crate::input::text_of;
use crate::panels::panel::Panel;
use crate::panels::settings::{PanelKind, rows_panel};

/// How often the values are read while the panel is open.
const REFRESH: Duration = Duration::from_secs(1);

/// The refresh of an open statistics panel: its timer, and the flag that cancels a read still in
/// the player's queue when the panel goes.
pub(crate) struct Poll {
    pub(crate) token: Arc<AtomicBool>,
    timer: glib::SourceId,
}

/// Whether a read (the statistics, the information of a picture) made for the load that began at
/// `read_for` belongs to the open file, the one that began at `open`. Compared by load, not by
/// path: the same file opened again is another load.
pub fn read_is_current(read_for: Option<Instant>, open: Option<Instant>) -> bool {
    read_for.is_some() && read_for == open
}

impl Inner {
    /// Whether the statistics panel is the one in the side slot.
    pub(crate) fn statistics_showing(&self) -> bool {
        self.panel_open()
            && self.layer.read(
                |m| matches!(&m.panel, Some(Panel::Settings(s)) if s.kind == PanelKind::Statistics),
            )
    }

    /// Ctrl+I and Video ▸ Statistics: opens the panel for the open file, or closes it.
    pub(crate) fn toggle_statistics(self: &Rc<Self>) {
        if self.statistics_showing() {
            self.close_panel();
        } else if self.s.borrow().wanted && !crate::pip::is_pip() {
            self.open_statistics();
        }
    }

    fn open_statistics(self: &Rc<Self>) {
        if self.leave_editor_for(|i| i.open_statistics()) {
            return;
        }
        self.show_panel(|height| {
            let rows = statistics_rows(None, &text_of);
            let kind = PanelKind::Statistics;
            Panel::Settings(rows_panel(kind, rows, height, &self.layer))
        });
        // Placed by `show_panel`, which has just stopped any earlier refresh.
        let token = Arc::new(AtomicBool::new(true));
        let weak = Rc::downgrade(self);
        let timer = glib::timeout_add_local(REFRESH, {
            let token = Arc::clone(&token);
            move || {
                let Some(inner) = weak.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                // The panel went without telling the refresh: the timer ends with it.
                if !token.load(Ordering::Relaxed) {
                    return glib::ControlFlow::Break;
                }
                inner.controller.request_statistics(Arc::clone(&token));
                glib::ControlFlow::Continue
            }
        });
        self.s.borrow_mut().statistics_poll = Some(Poll {
            token: Arc::clone(&token),
            timer,
        });
        self.controller.request_statistics(token);
    }

    /// Ends the refresh: no timer runs and a read still queued is skipped.
    pub(crate) fn stop_statistics_poll(&self) {
        let poll = self.s.borrow_mut().statistics_poll.take();
        if let Some(poll) = poll {
            poll.token.store(false, Ordering::Relaxed);
            poll.timer.remove();
        }
    }

    /// A snapshot arrived: it fills the rows when it belongs to the open panel and the open load.
    pub(crate) fn on_statistics(
        self: &Rc<Self>,
        token: &Arc<AtomicBool>,
        loaded_at: Option<Instant>,
        snapshot: Option<&PlaybackStatistics>,
    ) {
        let active = self
            .s
            .borrow()
            .statistics_poll
            .as_ref()
            .is_some_and(|poll| Arc::ptr_eq(&poll.token, token));
        if !active {
            return;
        }
        let open = self.controller.media().map(|m| m.loaded_at);
        let current = snapshot.filter(|_| read_is_current(loaded_at, open));
        self.set_statistics_rows(current);
    }

    /// Shows `snapshot`, or dashes, in the open panel; the screen is redrawn only when a value changed.
    fn set_statistics_rows(&self, snapshot: Option<&PlaybackStatistics>) {
        let rows = statistics_rows(snapshot, &text_of);
        let changed = self.layer.with(|m| match &mut m.panel {
            Some(Panel::Settings(s)) if s.kind == PanelKind::Statistics && s.rows() != rows => {
                s.set_rows(rows);
                true
            }
            _ => false,
        });
        if changed {
            self.layer.queue_draw();
        }
    }

    /// Another file loaded: the values of the old one go at once and the new ones are read now.
    pub(crate) fn statistics_file_changed(self: &Rc<Self>) {
        let token = self
            .s
            .borrow()
            .statistics_poll
            .as_ref()
            .map(|poll| Arc::clone(&poll.token));
        if let Some(token) = token {
            self.set_statistics_rows(None);
            self.controller.request_statistics(token);
        }
    }

    /// The copy button: the report on the clipboard, and a notice.
    pub(crate) fn copy_statistics(self: &Rc<Self>) {
        let text = self.layer.read(|m| match &m.panel {
            Some(Panel::Settings(s)) if s.kind == PanelKind::Statistics => {
                Some(statistics_report(s.rows(), &text_of, "\n"))
            }
            _ => None,
        });
        let Some(text) = text else { return };
        self.window.clipboard().set_text(&text);
        self.osd(
            || i18n::text(Key::StatisticsCopied).to_owned(),
            crate::theme::OSD_HOLD,
        );
    }
}

#[cfg(test)]
mod tests;
