//! The video and playback preferences added in the 3.Q group of the Windows app: fill the screen,
//! rotation, the A-B repeat and shuffle (windows/src/panels/settings/preferences.rs is the model). The state is
//! the app's; mpv is driven through the controller, and the files' own memory (the rotation of a
//! file) lives in the core.

use std::rc::Rc;

use lanterna_core::settings::WindowSize;

use crate::app::state::Inner;
use crate::controls::model::AbLoop;
use crate::i18n;
use crate::i18n::Key;
use crate::platform::util::{fmt_time, rotated_size};
use crate::theme;

/// The playback message for the state of the A-B repeat after a press of B.
pub(super) fn ab_text(ab: AbLoop) -> String {
    match ab {
        AbLoop::Off => i18n::text(Key::AbCleared).to_owned(),
        AbLoop::Point(a) => i18n::text_with(Key::AbPoint, &[("a", &fmt_time(a))]),
        AbLoop::Range(a, b) => {
            i18n::text_with(Key::AbRange, &[("a", &fmt_time(a)), ("b", &fmt_time(b))])
        }
    }
}

impl Inner {
    /// A-B repeat needs a file with a length, and is not offered while a TV plays it.
    pub(crate) fn can_repeat_ab(&self) -> bool {
        let ready = {
            let s = self.s.borrow();
            s.wanted && s.loading == 0
        };
        ready
            && self.profile().ab_loop
            && !self.cast_active()
            && self.controller.state().duration > 0.0
    }

    /// Another file was asked for: the gate stays closed until each request has loaded or failed.
    pub(crate) fn begin_loading(self: &Rc<Self>) {
        // The gear panel describes the file that is being replaced.
        self.close_gear();
        // What a phone asked for was meant for the file that is going.
        self.forget_phone_commands();
        let mut s = self.s.borrow_mut();
        s.loading = s.loading.saturating_add(1);
        drop(s);
        self.speech_opening();
    }

    /// A request for another file came to nothing.
    pub(crate) fn end_loading_request(self: &Rc<Self>) {
        let mut s = self.s.borrow_mut();
        s.loading = s.loading.saturating_sub(1);
        drop(s);
        self.speech_open_refused();
    }

    /// Forgets the loop (and its marks on the bar) as another file is about to start.
    pub(crate) fn clear_ab_loop(self: &Rc<Self>) {
        if std::mem::take(&mut self.s.borrow_mut().ab_loop) != AbLoop::Off {
            self.sync_bar();
        }
    }

    /// B: the first press marks A at the current position, the second marks B and starts the loop,
    /// the third clears it.
    pub(crate) fn cycle_ab_loop(self: &Rc<Self>) {
        if !self.can_repeat_ab() {
            return;
        }
        let Some(path) = self.controller.media().map(|m| m.path) else {
            return;
        };
        let st = self.controller.state();
        // As on Windows: the last committed seek target while the player catches up, never the
        // pointer of a drag in progress.
        let position = {
            let mut s = self.s.borrow_mut();
            match s.seek_shown {
                // Still settling: the player has not reached the target yet.
                Some((t, at))
                    if at.elapsed() < theme::SEEK_SETTLE && (st.position - t).abs() > 0.75 =>
                {
                    t
                }
                Some(_) => {
                    s.seek_shown = None;
                    st.position
                }
                None => st.position,
            }
        }
        .clamp(0.0, st.duration);
        let old = self.s.borrow().ab_loop;
        let new = old.advance(position);
        self.s.borrow_mut().ab_loop = new;
        if new.range() != old.range() {
            self.controller.set_ab_loop(path, new.range());
        }
        self.sync_bar();
        self.osd(move || ab_text(new), theme::OSD_HOLD);
    }

    /// The player could not set the loop (another file took over): the marks go.
    pub(crate) fn ab_loop_refused(self: &Rc<Self>) {
        self.clear_ab_loop();
    }

    /// Z: the picture fills the window, cropping what does not fit.
    pub(crate) fn toggle_fill_screen(self: &Rc<Self>) {
        if !self.profile().fill_screen || self.is_360() || self.s.borrow().loading > 0 {
            return;
        }
        let enabled = {
            let mut s = self.s.borrow_mut();
            s.fill_screen = !s.fill_screen;
            s.fill_screen
        };
        self.controller.set_fill_screen(enabled);
        self.osd_key(
            if enabled {
                Key::FillScreenOn
            } else {
                Key::FillScreenOff
            },
            theme::OSD_HOLD,
        );
    }

    /// Turns the picture to `degrees` on top of the file's own rotation (from the Rotate menu).
    pub(crate) fn rotate_video(&self, degrees: u32) {
        if !self.profile().rotate || self.is_360() || self.s.borrow().loading > 0 {
            return;
        }
        self.controller.rotate(degrees);
    }

    /// Converts the open log recording with `choice` (from the Log colors menu).
    pub(crate) fn set_log_colors(&self, choice: lanterna_core::media::log_video::LogColors) {
        if let Some(loaded_at) = self.controller.media().map(|m| m.loaded_at) {
            self.set_log_colors_for(loaded_at, choice);
        }
    }

    /// The same for the load that reported `loaded_at` (a file dialog can return after another file began).
    pub(crate) fn set_log_colors_for(
        &self,
        loaded_at: std::time::Instant,
        choice: lanterna_core::media::log_video::LogColors,
    ) {
        if !self.profile().log_colors || self.s.borrow().loading > 0 {
            return;
        }
        self.controller.set_log_colors(loaded_at, choice);
    }

    /// The core turned the picture: the shapes that depend on it follow (the preview aspect, the
    /// compact window), and the message says how far it is turned.
    pub(crate) fn on_rotated(self: &Rc<Self>, degrees: u32, effective: u32) {
        {
            let mut s = self.s.borrow_mut();
            s.rotation = effective;
            let (w, h) = rotated_size(s.video_size, effective);
            if w > 0 && h > 0 {
                s.thumb_aspect = w as f32 / h as f32;
            }
        }
        // Under Custom the window is the user's: the compact window keeps its size too.
        if self.controller.settings().window_size != WindowSize::Custom {
            self.refit_pip();
        }
        self.osd(
            move || i18n::text_with(Key::OsdRotation, &[("degrees", &degrees.to_string())]),
            theme::OSD_HOLD,
        );
    }

    /// The menu entry: shuffle on or off for the playlist; the state is read back from the player.
    pub(crate) fn toggle_shuffle(self: &Rc<Self>) {
        let (wanted, loading, count, shuffled) = {
            let s = self.s.borrow();
            (
                s.wanted,
                s.loading,
                s.folder.map_or(0, |(_, count)| count),
                s.shuffled,
            )
        };
        if !wanted || loading > 0 || count < 2 {
            return;
        }
        let enabled = !shuffled;
        self.controller.set_shuffle(enabled);
        self.osd_key(
            if enabled {
                Key::ShuffleOn
            } else {
                Key::ShuffleOff
            },
            theme::OSD_HOLD,
        );
    }
}

#[cfg(test)]
mod tests;
