//! Picture-in-Picture: the same window restyled as a compact, borderless, always-on-top player.

use crate::app::App;

impl App {
    /// Display aspect ratio of the video (width / height), honouring a forced ratio.
    pub(crate) fn display_aspect(&self) -> f32 {
        if let Some(r) = self.aspect.ratio() {
            return r as f32;
        }
        match self.info.as_ref() {
            Some(i) if i.video_width > 0 && i.video_height > 0 => {
                let (w, h) = crate::app::video_dimensions(i);
                w as f32 / h as f32
            }
            _ => 16.0 / 9.0,
        }
    }

    pub(crate) fn toggle_pip(&mut self) {
        if self.win.is_pip() {
            self.leave_pip();
        } else {
            self.enter_pip();
        }
    }

    fn enter_pip(&mut self) {
        if !self.has_media || !self.profile.pip || self.win.is_pip() {
            return;
        }
        if self.leave_editor_for(App::enter_pip) {
            return;
        }
        if self.settings_open {
            self.close_settings();
        }
        if self.win.fullscreen {
            self.toggle_fullscreen();
        }
        self.focus_clear();
        let aspect = self.display_aspect();
        crate::pip::window::enter_pip(self.hwnd, &mut self.win, aspect);
        self.pip_changed(true);
    }

    pub(crate) fn leave_pip(&mut self) {
        if !self.win.is_pip() {
            return;
        }
        crate::pip::window::leave_pip(self.hwnd, &mut self.win);
        self.pip_changed(false);
    }

    fn pip_changed(&mut self, on: bool) {
        self.with_ui(|ui| ui.set_pip(on));
        self.set_hover(None);
        self.sync_orient();
        self.after_geometry_change();
        self.sync_bar();
        self.update_tooltip();
        self.activity();
        self.flush();
    }
}
