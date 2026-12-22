//! Showing and fading the on-screen display.

use crate::app::{App, TIMER_OSD};
use crate::controls::osd::Osd;
use crate::draw::anim::Target;
use crate::theme;
use std::time::Duration;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

impl App {
    /// Shows a notice; warnings and errors stay longer than plain changes.
    pub(crate) fn osd(&mut self, message: impl Into<Osd>) {
        let message = message.into();
        let hold = message.severity().hold();
        self.osd_for(message, hold);
    }

    /// Like [`App::osd`], staying visible for `hold` before fading out.
    pub(crate) fn osd_for(&mut self, message: impl Into<Osd>, hold: Duration) {
        let message = message.into();
        // The pill is not in the UI Automation tree: a screen reader hears the text through a notification.
        self.uia_announce(&message.text());
        self.osd_message = Some(message);
        self.refresh_osd();
        self.animate(Target::Osd, 1.0, theme::OSD_FADE_IN);
        let hold = (theme::OSD_FADE_IN + hold).as_millis() as u32;
        // SAFETY: plain timer call; re-arming restarts the hold.
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_OSD, hold, None);
        }
        self.flush();
    }

    pub(crate) fn refresh_osd(&mut self) {
        if let Some(message) = &self.osd_message {
            let (text, severity) = (message.text(), message.severity());
            self.with_ui(|ui| ui.set_osd(&text, severity));
        }
    }

    pub fn on_osd_timer(&mut self) {
        // SAFETY: plain timer call.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_OSD);
        }
        self.animate(Target::Osd, 0.0, theme::OSD_FADE_OUT);
    }

    pub(crate) fn pop_glyph(&mut self, playing: bool) {
        if !self.profile.picture {
            return;
        }
        self.with_ui(|ui| ui.draw_glyph(playing));
        self.glyph_progress = 0.0;
        self.with_ui(|ui| ui.set_glyph_progress(0.0));
        self.animate(Target::Glyph, 1.0, theme::GLYPH_ANIM);
    }
}
