//! The information panel of a picture: the glass panel of the settings with read-only rows (the
//! row model of the statistics panel; windows/src/panels/image_info.rs). The file is read on the
//! player's queue once when the panel opens and once for each picture that loads while it is open,
//! never on the main thread.

#[cfg(test)]
mod tests;

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use adw::prelude::*;
use lanterna_core::panels::image_info::image_info_rows;
use lanterna_core::{InfoRow, MediaProfile};

use crate::app::state::Inner;
use crate::input::text_of;
use crate::panels::panel::Panel;
use crate::panels::settings::{PanelKind, rows_panel};
use crate::panels::statistics::read_is_current;

/// The panel needs a kind of file that has details to show: a picture or a 3D model.
fn offered(has_media: bool, profile: MediaProfile) -> bool {
    has_media && profile.info
}

impl Inner {
    /// I and the bar's button: opens the panel for the open picture, or closes it.
    pub(crate) fn toggle_image_info(self: &Rc<Self>) {
        if self.image_info_showing() {
            self.close_panel();
        } else if self.image_info_offered() && !crate::pip::is_pip() {
            self.open_image_info();
        }
    }

    /// The panel is the one in the side slot. The token goes whenever the slot is closed or
    /// replaced, so it is also what the bar's button follows.
    pub(crate) fn image_info_showing(&self) -> bool {
        self.s.borrow().image_info_poll.is_some()
    }

    fn image_info_offered(&self) -> bool {
        let s = self.s.borrow();
        offered(s.wanted, s.profile)
    }

    fn open_image_info(self: &Rc<Self>) {
        if self.leave_editor_for(|i| i.open_image_info()) {
            return;
        }
        // The rows come with the first read: an empty panel for a moment, not rows of dashes.
        self.show_panel(|height| {
            Panel::Settings(rows_panel(
                PanelKind::ImageInfo,
                Vec::new(),
                height,
                &self.layer,
            ))
        });
        // Placed after `show_panel`, which has just ended any earlier panel's token.
        let token = Arc::new(AtomicBool::new(true));
        self.s.borrow_mut().image_info_poll = Some(Arc::clone(&token));
        self.sync_bar();
        self.controller.request_image_info(token);
    }

    /// The panel goes: a read still queued is skipped and a late one is dropped.
    pub(crate) fn stop_image_info(self: &Rc<Self>) {
        let token = self.s.borrow_mut().image_info_poll.take();
        if let Some(token) = token {
            token.store(false, Ordering::Relaxed);
            self.sync_bar();
        }
    }

    /// Another file loaded: the open panel follows to another picture (its rows stay until the new
    /// ones arrive) and closes for anything else.
    pub(crate) fn image_info_file_changed(self: &Rc<Self>) {
        let token = self.s.borrow().image_info_poll.clone();
        let Some(token) = token else { return };
        if self.image_info_offered() {
            self.controller.request_image_info(token);
        } else {
            self.close_panel();
        }
    }

    /// Rows arrived: they replace the ones on screen when they belong to the open panel and to the
    /// load that is open now.
    pub(crate) fn on_image_info(
        self: &Rc<Self>,
        token: &Arc<AtomicBool>,
        loaded_at: Option<Instant>,
        rows: Option<&[InfoRow]>,
    ) {
        let active = self
            .s
            .borrow()
            .image_info_poll
            .as_ref()
            .is_some_and(|open| Arc::ptr_eq(open, token));
        if !active {
            return;
        }
        let open = self.controller.media().map(|m| m.loaded_at);
        // None: no picture was loaded when the file was read, or another one loaded meanwhile.
        let Some(read) = rows.filter(|_| read_is_current(loaded_at, open)) else {
            return;
        };
        let rows = image_info_rows(read, &text_of);
        let changed = self.layer.with(|m| match &mut m.panel {
            Some(Panel::Settings(s)) if s.kind == PanelKind::ImageInfo && s.rows() != rows => {
                s.set_rows(rows);
                true
            }
            _ => false,
        });
        if changed {
            self.layer.queue_draw();
        }
    }
}
