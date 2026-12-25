//! Opening and replacing the overlay that the settings, About, shortcuts and playlist panels share.

use crate::app::App;
use crate::draw::anim::Target;
use crate::draw::gfx::Result;
use crate::draw::{SettingsUi, Ui};
use crate::panels::settings::settings_panel::{PanelKind, Row, SettingsPanel, rows_panel};
use crate::theme;

/// The panel the overlay shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OverlayKind {
    Settings,
    About,
    Shortcuts,
    Playlist,
    Gear,
    Statistics,
    ImageInfo,
    PhoneRemote,
    PhotoEdit,
    Convert,
}

impl SettingsUi {
    /// An overlay with only `model` (the settings, or an empty one behind another panel), at animation progress `t`.
    pub(crate) fn bare(model: SettingsPanel, t: f32) -> SettingsUi {
        SettingsUi {
            model,
            about: None,
            shortcuts: None,
            playlist: None,
            gear: None,
            edit: None,
            convert: None,
            t,
        }
    }
}

impl Ui {
    /// Installs the overlay `build` makes from the one shown now (if any) and the current animation progress, so
    /// that a switch between panels keeps the fade where it is. Re-lays out when the content width changed.
    pub(crate) fn replace_overlay(
        &mut self,
        build: impl FnOnce(Option<SettingsUi>, f32) -> SettingsUi,
    ) -> Result<()> {
        let t = self.settings_t();
        let before = self.content_width_px();
        self.settings = Some(build(self.settings.take(), t));
        if self.content_width_px() != before {
            self.layout();
        } else {
            self.layout_prompts();
        }
        self.draw_settings()
    }
}

impl App {
    /// Switches the overlay to `kind` and runs the opening sequence the panels share: flags, held pointer press
    /// of the panel being replaced, focus, `open` (which installs the panel in the compositor), hover, tooltip,
    /// fade-in and redraw. `open` runs after the flags are set and the focus is cleared.
    pub(crate) fn show_overlay(&mut self, kind: OverlayKind, open: impl FnOnce(&mut App)) {
        if kind != OverlayKind::PhotoEdit && self.editing() {
            // Whoever opens another panel has asked about unsaved changes before.
            self.end_photo_edit(true);
        }
        self.release_gear_capture();
        self.stop_statistics_poll();
        self.stop_image_info();
        self.remote.panel_open = kind == OverlayKind::PhoneRemote;
        self.settings_open = true;
        self.about_open = kind == OverlayKind::About;
        self.shortcuts_open = kind == OverlayKind::Shortcuts;
        self.gear_open = kind == OverlayKind::Gear;
        if kind != OverlayKind::Gear {
            self.gear_status = None;
        }
        if kind == OverlayKind::Playlist {
            self.release_panel_capture();
            self.playlist_open = true;
        } else {
            self.release_playlist_capture();
            self.playlist_open = false;
        }
        if kind == OverlayKind::Convert {
            self.release_panel_capture();
            self.convert_open = true;
        } else {
            self.convert_panel_closed();
        }
        self.focus_clear();
        let now = self.series_now_ms();
        self.series.skip.hold(now);
        self.series.next.hold(now);
        self.series_hide_prompts();
        open(self);
        self.set_hover(None);
        self.update_tooltip();
        self.animate(Target::Settings, 1.0, theme::SETTINGS_FADE);
        self.dirty_settings = true;
        self.show_controls();
        crate::a11y::uia::raise_root_structure_changed(self.hwnd);
        self.notify_focus_changed();
        self.flush();
    }

    /// Tells assistive technology where the keyboard focus is after the overlay closed: the bar
    /// control that has it, or the window itself when none has.
    pub(crate) fn notify_overlay_closed(&mut self) {
        crate::a11y::uia::raise_root_structure_changed(self.hwnd);
        match self.uia_focus() {
            Some(id) => crate::a11y::uia::raise_focus_changed(self.hwnd, id),
            None => {
                crate::a11y::uia::raise_focus_changed(self.hwnd, crate::a11y::uia::ElemId::Root)
            }
        }
    }
}

impl App {
    /// Puts a panel of `rows` in the overlay slot. Runs inside the `open` step of
    /// `show_overlay`, for the panels that only list rows.
    pub(crate) fn install_rows_panel(&mut self, kind: PanelKind, rows: Vec<Row>) {
        self.with_ui(|ui| {
            let height = ui.settings_rect_px().h / ui.scale;
            let panel = rows_panel(kind, rows, height);
            ui.replace_overlay(|_, t| SettingsUi::bare(panel, t))
        });
    }
}
