//! The photo editor of the compositor: the panel in the overlay slot, and the room of the picture beside it.

use std::cell::Cell;

use lanterna_core::panels::photo_edit::{EditPanel, PartId};

use super::picture::picture_width;
use crate::draw::gfx::Result;
use crate::draw::{SettingsUi, Ui};
use crate::panels::settings::settings_panel::{PanelKind, rows_panel};

/// The editor while its panel shows, also while it fades out.
pub struct EditUi {
    pub panel: EditPanel,
    /// The part whose name is shown beside it.
    pub(crate) tip: Option<PartId>,
    /// The crop frame is being dragged: the lines at the thirds show.
    pub(crate) framing: bool,
    /// The panel fades out: the picture is shown as always already, without the frame.
    pub(crate) closed: bool,
    pub(crate) crop_dirty: Cell<bool>,
}

impl Ui {
    /// Shows `panel` in the overlay slot.
    pub fn open_edit(&mut self, panel: EditPanel) -> Result<()> {
        let height = self.client_dip().1;
        self.replace_overlay(|_, t| SettingsUi {
            edit: Some(EditUi {
                panel,
                tip: None,
                framing: false,
                closed: false,
                crop_dirty: Cell::new(true),
            }),
            ..SettingsUi::bare(rows_panel(PanelKind::Settings, Vec::new(), height), t)
        })?;
        // The overlay slot had the height of another panel until now.
        self.sync_settings_height();
        Ok(())
    }

    pub fn edit_ref(&self) -> Option<&EditUi> {
        self.settings.as_ref()?.edit.as_ref()
    }

    pub fn edit_mut(&mut self) -> Option<&mut EditUi> {
        self.settings.as_mut()?.edit.as_mut()
    }

    /// Takes the panel out of a compositor that is about to go.
    pub fn take_edit(&mut self) -> Option<EditPanel> {
        self.settings.as_mut()?.edit.take().map(|e| e.panel)
    }

    /// The surface of the picture beside the panel, in pixels.
    pub fn picture_px(&self) -> (i32, i32) {
        (
            picture_width(self.client_px.0, self.scale),
            self.client_px.1,
        )
    }
}
