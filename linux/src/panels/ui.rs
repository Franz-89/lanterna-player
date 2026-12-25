//! The side panel on the controls' side: opening and closing the settings and about panels, the
//! pointer and keyboard routing while one is open, persisting what the user changes, and keeping the
//! subtitles above the bar (windows/src/panels/settings/settings_ui.rs and about_ui.rs are the models).

use std::path::Path;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio};

use crate::app::state::Inner;
use crate::controls::layout;
use crate::controls::layout::Rect;
use crate::draw::anim::Target;
use crate::i18n;
use crate::input::{Key, text_of};
use crate::panels::about;
use crate::panels::about::AboutPanel;
use crate::panels::about::licences::discover_licences;
use crate::panels::about::licences::licence_bases;
use crate::panels::convert;
use crate::panels::gear;
use crate::panels::panel::Panel;
use crate::panels::playlist;
use crate::panels::settings;
use crate::panels::settings::{PanelKey, PanelKind};
use crate::panels::shortcuts;
use crate::panels::shortcuts::ShortcutsPanel;
use crate::theme;
use lanterna_core::Settings;
use lanterna_core::panels::{Scroll, WHEEL_STEP};

mod keyboard;
mod outcomes;
mod pointer;

/// Height of the header bar when it has not been measured yet.
const HEADER_FALLBACK: f32 = 47.0;

/// A clickable part of whichever panel is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PanelPart {
    Settings(settings::Part),
    About(about::Part),
    Shortcuts(shortcuts::Part),
    Playlist(playlist::Part),
    Gear(gear::Part),
    Convert(convert::Part),
}

fn open_path(path: &Path) {
    let uri = gio::File::for_path(path).uri();
    if let Err(e) = gio::AppInfo::launch_default_for_uri(&uri, gio::AppLaunchContext::NONE) {
        eprintln!("lanterna: cannot open {}: {e}", path.display());
    }
}

impl Inner {
    pub(crate) fn panel_open(&self) -> bool {
        self.s.borrow().panel_open
    }

    /// Where the panel sits when fully shown, in layer coordinates.
    pub(crate) fn panel_at(&self) -> Rect {
        let (w, h) = (self.layer.width() as f32, self.layer.height() as f32);
        self.layer.read(|m| m.panel_rect(w, h))
    }

    /// Top of the panel: below the header bar while that is on screen.
    pub(super) fn panel_top(&self) -> f32 {
        if self.window.is_fullscreen() {
            return 0.0;
        }
        let h = self.header.height() as f32;
        if h > 1.0 { h } else { HEADER_FALLBACK }
    }

    /// Brings the bar width and the panel height in line with the layer after any change.
    pub(crate) fn sync_panel_geometry(&self) {
        let (w, h) = (self.layer.width() as f32, self.layer.height() as f32);
        let top = self.panel_top();
        self.layer.with(|m| {
            m.panel_top = top;
            m.sync_geometry(w, h);
        });
    }

    // ------------------------------------------------------------------ opening and closing

    /// Closes the panel when it is the one `is_shown` recognises, otherwise runs `open`.
    pub(crate) fn toggle_panel(
        self: &Rc<Self>,
        is_shown: impl FnOnce(&Panel) -> bool,
        open: impl FnOnce(&Rc<Self>),
    ) {
        let showing =
            self.panel_open() && self.layer.read(|m| m.panel.as_ref().is_some_and(is_shown));
        if showing {
            self.close_panel();
        } else {
            open(self);
        }
    }

    pub(crate) fn toggle_settings(self: &Rc<Self>) {
        self.toggle_panel(
            |p| matches!(p, Panel::Settings(s) if s.kind == PanelKind::Settings),
            Self::open_settings,
        );
    }

    pub(crate) fn open_settings(self: &Rc<Self>) {
        if crate::pip::is_pip() {
            return;
        }
        if self.leave_editor_for(|i| i.open_settings()) {
            return;
        }
        self.speech_tell(crate::speech::Input::HardwareWanted);
        let rows = self.settings_rows(&self.controller.settings());
        self.show_panel(|height| {
            let kind = PanelKind::Settings;
            Panel::Settings(settings::rows_panel(kind, rows, height, &self.layer))
        });
    }

    fn settings_rows(&self, settings: &Settings) -> Vec<settings::Row> {
        let facts = settings::SettingsFacts {
            speech_bytes: self.speech_space(),
            models: &self.models_view_for(settings).facts(&text_of),
            // The package manager updates the app.
            updates: None,
            saves_beside_videos: crate::platform::sandbox::can_write_beside_videos(),
        };
        settings::settings_rows(settings, &facts, &text_of)
    }

    /// Builds the rows of the open settings panel again (the space the speech models use changed).
    pub(crate) fn refresh_settings_rows(self: &Rc<Self>) {
        if self.refresh_settings_rows_for(&self.controller.settings()) {
            self.layer.queue_draw();
        }
    }

    /// Builds the rows of the open settings panel again from `settings`; false when that panel is not showing.
    pub(crate) fn refresh_settings_rows_for(&self, settings: &Settings) -> bool {
        // The disk and the memory are read only when there is a panel to show them.
        let showing = self.layer.read(
            |m| matches!(&m.panel, Some(Panel::Settings(s)) if s.kind == PanelKind::Settings),
        );
        if !showing {
            return false;
        }
        let rows = self.settings_rows(settings);
        self.layer.with(|m| {
            if let Some(Panel::Settings(s)) = &mut m.panel
                && s.kind == PanelKind::Settings
            {
                s.set_rows(rows);
                true
            } else {
                false
            }
        })
    }

    /// F1 and Ctrl+?: opens the shortcuts panel, or closes it when it is the one showing.
    pub(crate) fn toggle_shortcuts(self: &Rc<Self>) {
        self.toggle_panel(|p| matches!(p, Panel::Shortcuts(_)), Self::open_shortcuts);
    }

    /// Another file loaded: an open shortcuts list that is not the one of its kind goes (the keys
    /// of a model and of the other files differ).
    pub(crate) fn shortcuts_file_changed(self: &Rc<Self>) {
        let model_open = self.model_open();
        let stale = self
            .layer
            .read(|m| matches!(&m.panel, Some(Panel::Shortcuts(p)) if p.model_open != model_open));
        if stale {
            self.close_panel();
        }
    }

    pub(super) fn open_shortcuts(self: &Rc<Self>) {
        if crate::pip::is_pip() {
            return;
        }
        if self.leave_editor_for(|i| i.open_shortcuts()) {
            return;
        }
        let width = ShortcutsPanel::width_for(self.layer.width() as f32);
        let model_open = self.model_open();
        self.show_panel(|height| {
            Panel::Shortcuts(shortcuts::shortcuts_panel(
                self.layer.upcast_ref(),
                width,
                height,
                model_open,
            ))
        });
    }

    pub(crate) fn open_about(self: &Rc<Self>) {
        if crate::pip::is_pip() {
            return;
        }
        if self.leave_editor_for(|i| i.open_about()) {
            return;
        }
        // Looked up once: the files do not change while the app runs.
        let cached = self.s.borrow().licences.clone();
        let found = cached.unwrap_or_else(|| discover_licences(&licence_bases()));
        let (has_folder, has_notices) = (found.folder.is_some(), found.notices.is_some());
        self.s.borrow_mut().licences = Some(found.clone());
        self.show_panel(|height| {
            Panel::About(AboutPanel::new(
                env!("CARGO_PKG_VERSION"),
                found.components,
                has_folder,
                has_notices,
                height,
            ))
        });
    }

    /// Puts a panel in the side slot. From another panel it replaces it without a new animation.
    pub(crate) fn show_panel(self: &Rc<Self>, make: impl FnOnce(f32) -> Panel) {
        let was_open = std::mem::replace(&mut self.s.borrow_mut().panel_open, true);
        if was_open
            && self
                .layer
                .read(|m| matches!(m.panel, Some(Panel::Convert(_))))
        {
            self.convert_panel_left();
        }
        // Another panel takes the slot: the statistics stop being read and the picture
        // information is no longer the open panel.
        self.stop_statistics_poll();
        self.stop_image_info();
        self.focus_clear();
        self.set_hot(None);
        self.hide_tooltip();
        // The panel is open by now: nothing of the transcript stays hot, nor its tooltip.
        self.transcript_hover(None);
        self.s.borrow_mut().panel_pressed = None;
        let (w, h) = (self.layer.width() as f32, self.layer.height() as f32);
        let top = self.panel_top();
        let height = layout::panel_rect(w, h, top, theme::SETTINGS_W).h;
        self.layer.start_a11y();
        // Built before the layer is borrowed: a panel may read the layer to size itself.
        let panel = make(height);
        self.layer.with(|m| {
            m.panel_top = top;
            m.panel = Some(panel);
            m.panel_open = true;
        });
        // The buttons are under the panel: what they counted stands still.
        self.series_prompts_covered();
        if !was_open {
            self.animate(Target::Panel, 1.0, theme::SETTINGS_FADE);
        }
        self.sync_panel_geometry();
        self.show_controls();
        self.layer.queue_draw();
    }

    pub(crate) fn close_panel(self: &Rc<Self>) {
        if !std::mem::replace(&mut self.s.borrow_mut().panel_open, false) {
            return;
        }
        self.s.borrow_mut().panel_pressed = None;
        self.stop_statistics_poll();
        self.stop_image_info();
        // Closed from the keyboard, the gear panel hands the ring back to the gear button.
        let gear_ring = self
            .layer
            .read(|m| matches!(&m.panel, Some(Panel::Gear(g)) if g.focus_visible))
            && self.s.borrow().wanted
            && !crate::pip::is_pip()
            && self.profile().gear;
        self.s.borrow_mut().gear_status = None;
        let convert = self
            .layer
            .read(|m| matches!(m.panel, Some(Panel::Convert(_))));
        self.layer.with(|m| m.panel_open = false);
        if convert && self.convert_panel_left() && self.empty.is_shown() {
            self.empty.focus_convert();
        }
        if gear_ring {
            self.focus_gear_button();
        }
        self.animate(Target::Panel, 0.0, theme::SETTINGS_FADE);
        self.schedule_idle();
        self.layer.queue_draw();
        // The question waited for the panel to close.
        self.speech_surroundings_changed();
    }

    // ------------------------------------------------------------------ subtitles above the bar

    /// Sends the player the strip the subtitles must stay above: the bar's footprint while it is
    /// shown, following its fade, nothing once it is gone. Only a change is sent.
    pub(crate) fn sync_subtitle_inset(&self) {
        // Nothing is sent before the first frame: the first picture must not wait for it.
        if !self.s.borrow().ready {
            return;
        }
        let (wanted, t, pip) = self.layer.read(|m| (m.wanted, m.controls_t, m.pip));
        let scale = self.layer.scale_factor().max(1) as f32;
        let height_px = (self.layer.height() as f32 * scale).round() as u32;
        if height_px == 0 {
            return;
        }
        let inset = if wanted {
            layout::subtitle_inset_px(t, scale, pip)
        } else {
            None
        };
        // What mpv is told is a whole percentage: many steps of the fade give the same one.
        let pos = lanterna_core::subtitle_pos_for_inset(inset, height_px);
        let changed = std::mem::replace(&mut self.s.borrow_mut().sub_pos, pos) != pos;
        if changed {
            self.controller.set_subtitle_inset(inset, height_px);
        }
    }

    /// A new file replaces the player's state: send the inset again.
    pub(crate) fn forget_subtitle_inset(&self) {
        self.s.borrow_mut().sub_pos = layout::SUB_POS_DEFAULT;
    }
}
