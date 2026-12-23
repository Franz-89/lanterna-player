//! The information panel of a picture in the shared glass overlay. The file is read on the engine worker.

#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use lanterna_core::MediaProfile;
use lanterna_core::image::InfoRow;
use lanterna_core::panels::image_info::image_info_rows;

use crate::app::App;
use crate::input::text_of;
use crate::panels::overlay::OverlayKind;
use crate::panels::settings::settings_panel::PanelKind;
use crate::video::engine::CoreEvent;

/// The panel needs a file whose profile offers information (a picture or a 3D model).
fn offered(has_media: bool, profile: MediaProfile) -> bool {
    has_media && profile.info
}

/// A read is shown only while the panel it was made for is open and the picture it read is still
/// the one on screen; a read that finished after a newer load started is dropped.
fn is_current(
    open: Option<&Arc<AtomicBool>>,
    token: &Arc<AtomicBool>,
    shown: Option<&str>,
    read: &str,
) -> bool {
    open.is_some_and(|open| Arc::ptr_eq(open, token)) && shown == Some(read)
}

impl App {
    pub(crate) fn toggle_image_info(&mut self) {
        if self.image_info_poll.is_some() {
            self.close_settings();
        } else if offered(self.has_media, self.profile) && !self.win.is_pip() && self.ui.is_some() {
            if self.leave_editor_for(App::toggle_image_info) {
                return;
            }
            self.show_overlay(OverlayKind::ImageInfo, |app| {
                app.image_info_poll = Some(Arc::new(AtomicBool::new(true)));
                app.install_rows_panel(PanelKind::ImageInfo, Vec::new());
                app.request_image_info();
            });
        }
    }

    /// A panel that lists rows is open (statistics or the picture information).
    pub(crate) fn info_panel_open(&self) -> bool {
        self.statistics_poll.is_some() || self.image_info_poll.is_some()
    }

    pub(crate) fn stop_image_info(&mut self) {
        if let Some(token) = self.image_info_poll.take() {
            token.store(false, Ordering::Relaxed);
        }
    }

    /// A new file is loaded: the open panel follows to another picture and closes for anything else.
    pub(crate) fn image_info_loaded(&mut self) {
        if self.image_info_poll.is_none() {
            return;
        }
        if offered(self.has_media, self.profile) {
            self.request_image_info();
        } else {
            self.close_settings();
        }
    }

    fn request_image_info(&mut self) {
        let Some(token) = self.image_info_poll.clone().filter(|_| !self.shutting_down) else {
            return;
        };
        let Some(path) = self.info.as_ref().map(|i| i.path.clone()) else {
            return;
        };
        let events = Arc::clone(&self.events);
        self.engine.run_keyed("image info", move |player| {
            if token.load(Ordering::Relaxed) {
                let rows = player.image_info()?;
                events.push(CoreEvent::ImageInfo(Arc::clone(&token), path, rows));
            }
            Ok(())
        });
    }

    /// The rows of the picture at `path`; the rows on screen stay until these replace them.
    pub(crate) fn on_image_info(
        &mut self,
        token: &Arc<AtomicBool>,
        path: &str,
        rows: Option<Vec<InfoRow>>,
    ) {
        let shown = self.info.as_ref().map(|i| i.path.as_str());
        if !is_current(self.image_info_poll.as_ref(), token, shown, path) {
            return;
        }
        let Some(rows) = rows else {
            return;
        };
        let rows = image_info_rows(&rows, &text_of);
        if let Some(model) = self.settings_model()
            && model.rows() != rows
        {
            model.set_rows(rows);
            self.dirty_settings = true;
        }
    }
}
