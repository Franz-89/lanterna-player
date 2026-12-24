//! Picture-in-Picture: the same window restyled as a compact, borderless player (mirrors
//! `windows/src/pip/app_pip.rs`). The window itself (size, header bar, what to give back) is in
//! `crate::window`; this is the controls' side: the compact bar, the panels, the hint.
//!
//! Wayland lets an app neither place its window nor keep it above the others, so unlike on
//! Windows the window stays where the compositor puts it and is not on top: the first time per
//! session an OSD says how to get that from the window menu of GNOME. (On X11, keeping a window
//! above would need Xlib calls GTK 4 does not offer; the same hint applies there.)

use std::rc::Rc;

use gtk::prelude::*;

use crate::app::state::Inner;
use crate::audio_mode;
use crate::pip;
use crate::{i18n, theme};

impl Inner {
    /// Display aspect ratio of the video (width / height), honouring the aspect chosen in the menu.
    fn display_aspect(&self) -> f32 {
        let s = self.s.borrow();
        if let Some(r) = s.aspect.ratio() {
            return r as f32;
        }
        match crate::platform::util::rotated_size(s.video_size, s.rotation) {
            (w, h) if w > 0 && h > 0 => w as f32 / h as f32,
            _ => 16.0 / 9.0,
        }
    }

    pub(crate) fn toggle_pip(self: &Rc<Self>) {
        if pip::is_pip() {
            self.leave_pip();
        } else {
            self.enter_pip();
        }
    }

    fn enter_pip(self: &Rc<Self>) {
        if !self.s.borrow().wanted || pip::is_pip() {
            return;
        }
        if self.leave_editor_for(|i| i.enter_pip()) {
            return;
        }
        self.close_panel();
        self.focus_clear();
        pip::enter_pip(&self.window, &self.header, self.display_aspect());
        self.pip_changed(true);
        let first = !std::mem::replace(&mut self.s.borrow_mut().pip_hint_shown, true);
        if first {
            self.osd(
                || i18n::pip_keep_on_top_hint().to_owned(),
                theme::OSD_HOLD_LONG,
            );
        }
    }

    pub(crate) fn leave_pip(self: &Rc<Self>) {
        if !pip::is_pip() {
            return;
        }
        pip::leave_pip(&self.window, &self.header);
        self.pip_changed(false);
    }

    /// An audio file opens while the compact video window is on: it ends without giving the window
    /// back (the audio window does, later, from the same saved geometry).
    pub(crate) fn leave_pip_for_audio(self: &Rc<Self>) {
        if !pip::is_pip() {
            return;
        }
        audio_mode::pip_into_audio(&self.window, &self.header);
        self.pip_changed(false);
    }

    /// The video changed shape (a new file, another aspect from the menu): the compact window
    /// keeps its width and follows.
    pub(crate) fn refit_pip(&self) {
        // Audio only has no shape to follow.
        if pip::is_pip() && self.s.borrow().video_size != (0, 0) {
            pip::refit_pip(&self.window, self.display_aspect());
        }
    }

    fn pip_changed(self: &Rc<Self>, on: bool) {
        self.layer.with(|m| {
            m.pip = on;
            m.bar.set_pip(on);
        });
        self.set_hot(None);
        self.hide_tooltip();
        self.sync_orient();
        self.apply_controls();
        self.sync_bar();
        self.sync_subtitle_inset();
        self.activity();
        self.layer.queue_draw();
    }
}
