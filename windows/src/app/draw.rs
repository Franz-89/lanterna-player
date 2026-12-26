//! Which panels are on screen and when they are redrawn.

use crate::app::App;
use crate::draw::Ui;

impl App {
    pub(crate) fn empty_visible(&self) -> bool {
        !self.has_media && !self.loading && !self.shutting_down
    }

    pub(crate) fn controls_wanted(&self) -> bool {
        (self.has_media || self.loading) && !self.shutting_down
    }

    pub(crate) fn redraw_all(&mut self) {
        self.sync_bar();
        self.sync_orient();
        let (title, empty) = (self.title.clone(), self.empty_visible());
        let t = if self.controls_visible {
            1.0
        } else {
            self.ui.as_ref().map_or(0.0, Ui::controls_t)
        };
        self.with_ui(|ui| {
            ui.set_title(&title)?;
            ui.set_empty_visible(empty)?;
            ui.set_controls(t)
        });
        self.dirty_bar = true;
        self.dirty_empty = true;
        self.dirty_settings = true;
        self.flush();
    }

    /// Draws what changed and commits the composition once.
    pub fn flush(&mut self) {
        // After a failed rebuild the retry timer decides when to try again.
        if self.rebuild_pending && self.rebuild_attempts == 0 {
            self.rebuild_ui();
        }
        self.sync_working();
        let Some(ui) = self.ui.as_ref() else { return };
        let mut result = Ok(());
        self.needs_commit |= ui.transcript_stale();
        let bar_visible = self.controls_visible || ui.controls_t() > 0.0;
        if self.dirty_bar && bar_visible {
            self.dirty_bar = false;
            result = result.and(ui.draw_bar());
            self.needs_commit = true;
        }
        if self.dirty_settings {
            self.dirty_settings = false;
            if ui.settings_open() {
                result = result.and(ui.draw_settings());
                self.needs_commit = true;
            }
        }
        if self.dirty_empty && self.empty_visible() {
            self.dirty_empty = false;
            result = result.and(ui.draw_empty());
            self.needs_commit = true;
        }
        if self.needs_commit {
            self.needs_commit = false;
            result = result.and(ui.commit());
        }
        if let Err(e) = result {
            self.gfx_failed(e);
        }
    }
}
