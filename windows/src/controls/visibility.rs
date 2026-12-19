//! Showing and hiding the controls and the mouse cursor.

use crate::app::App;
use crate::app::{Drag, TIMER_IDLE};
use crate::draw::anim::Target;
use crate::theme;
use std::time::{Duration, Instant};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

impl App {
    pub(crate) fn show_cursor(&mut self) {
        if crate::window::wndproc::cursor_hidden() {
            crate::window::wndproc::set_cursor_hidden(self.hwnd, false);
        }
    }

    fn hide_cursor(&mut self) {
        if self.mouse_inside && !crate::window::wndproc::cursor_hidden() {
            crate::window::wndproc::set_cursor_hidden(self.hwnd, true);
        }
    }

    pub(crate) fn show_controls(&mut self) {
        if !self.controls_wanted() {
            return;
        }
        if self.win.audio {
            if !self.controls_visible || self.ui.as_ref().is_some_and(|u| u.controls_t() < 1.0) {
                self.controls_visible = true;
                self.dirty_bar = true;
                self.with_ui(|ui| ui.set_controls(1.0));
            }
            return;
        }
        if !self.controls_visible {
            self.controls_visible = true;
            self.dirty_bar = true;
            self.sync_sub_inset();
            self.animate(Target::Controls, 1.0, theme::FADE_IN);
        }
        self.schedule_idle();
    }

    pub(crate) fn hide_controls(&mut self) {
        if self.controls_visible {
            self.controls_visible = false;
            self.set_hover(None);
            self.update_tooltip();
            self.animate(Target::Controls, 0.0, theme::FADE_OUT);
        }
    }

    /// Any user activity: bring back the cursor and the controls and restart the idle countdown.
    pub fn activity(&mut self) {
        self.last_activity = Instant::now();
        self.show_cursor();
        self.show_controls();
        self.schedule_idle();
    }

    fn can_auto_hide(&self) -> bool {
        !self.win.audio
            && self.controls_visible
            && self.has_media
            && !self.st.paused
            && !self.st.eof_reached
            && !self.settings_open
            && !self.menu_open
    }

    fn pointer_on_controls(&self) -> bool {
        self.mouse_inside
            && self.controls_visible
            && self
                .ui
                .as_ref()
                .is_some_and(|u| u.over_bar(self.mouse.0, self.mouse.1))
    }

    pub(crate) fn schedule_idle(&mut self) {
        if self.win.audio {
            return;
        }
        // SAFETY: plain timer calls on our own window.
        unsafe {
            if self.can_auto_hide() {
                let remaining = theme::HIDE_AFTER
                    .saturating_sub(self.last_activity.elapsed())
                    .max(Duration::from_millis(30));
                SetTimer(
                    Some(self.hwnd),
                    TIMER_IDLE,
                    remaining.as_millis() as u32,
                    None,
                );
            } else {
                let _ = KillTimer(Some(self.hwnd), TIMER_IDLE);
            }
        }
    }

    pub fn on_idle_timer(&mut self) {
        if !self.can_auto_hide() {
            self.schedule_idle();
            return;
        }
        let busy = self.pointer_on_controls()
            || self.drag != Drag::None
            || self.pressed.is_some()
            || self.focus.is_some()
            || self.look.is_some()
            || self.orient_pressed;
        if busy || self.last_activity.elapsed() < theme::HIDE_AFTER {
            // Check again later; a pointer resting on the controls keeps them.
            let wait = if busy {
                500
            } else {
                theme::HIDE_AFTER
                    .saturating_sub(self.last_activity.elapsed())
                    .as_millis()
                    .max(30) as u32
            };
            // SAFETY: plain timer call.
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_IDLE, wait, None);
            }
            return;
        }
        self.hide_controls();
        self.hide_cursor();
        self.flush();
    }
}
