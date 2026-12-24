//! Showing and hiding the controls and the mouse cursor.

use crate::app::App;
use crate::app::{Drag, TIMER_IDLE};
use crate::draw::anim::Target;
use crate::theme;
use lanterna_core::controls::{AutoHide, ControlsState};
use std::time::{Duration, Instant};
use windows::Win32::UI::WindowsAndMessaging::{
    KillTimer, SPI_GETSCREENREADER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetTimer,
    SystemParametersInfoW,
};
use windows::core::BOOL;

/// How often to look again while the controls are in use: a pointer that leaves them sends nothing.
const IN_USE_CHECK: Duration = Duration::from_millis(500);

/// Whether a screen reader says that it runs. NVDA and JAWS do; Narrator does not, and nothing documented tells.
fn screen_reader_runs() -> bool {
    let mut on = BOOL::default();
    // SAFETY: the parameter is a BOOL that outlives the call.
    let asked = unsafe {
        SystemParametersInfoW(
            SPI_GETSCREENREADER,
            0,
            Some((&raw mut on).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS::default(),
        )
    };
    asked.is_ok() && on.as_bool()
}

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
        if !self.profile.auto_hide {
            if !self.controls_visible || self.ui.as_ref().is_some_and(|u| u.controls_t() < 1.0) {
                self.controls_visible = true;
                self.dirty_bar = true;
                self.with_ui(|ui| ui.set_controls(1.0));
            }
            return;
        }
        if !self.controls_visible {
            self.controls_visible = true;
            self.sync_bar();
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
            self.sync_volume_expand();
            self.update_tooltip();
            self.uia_sync_bar_events();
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

    /// What the controls do now, by the rule of the core.
    fn auto_hide(&self) -> AutoHide {
        let in_use = self.volume_expanded()
            || self.pointer_on_controls()
            || self.drag != Drag::None
            || self.pressed.is_some()
            || self.focus.is_some()
            || self.look.is_some()
            || self.image_pan.is_some()
            || self.model_drag.is_some()
            || self.orient_pressed;
        ControlsState {
            visible: self.controls_visible,
            has_media: self.has_media,
            profile: self.profile,
            paused: self.st.paused,
            ended: self.st.eof_reached,
            something_open: self.settings_open || self.menu_open,
            screen_reader: screen_reader_runs(),
            in_use,
            idle: self.last_activity.elapsed(),
        }
        .auto_hide(theme::HIDE_AFTER)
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
        if !self.profile.auto_hide {
            return;
        }
        let wait = match self.auto_hide() {
            AutoHide::Stay => None,
            AutoHide::InUse => Some(IN_USE_CHECK),
            AutoHide::After(wait) => Some(wait),
            AutoHide::Hide => Some(Duration::from_millis(30)),
        };
        // SAFETY: plain timer calls on our own window.
        unsafe {
            if let Some(wait) = wait {
                SetTimer(Some(self.hwnd), TIMER_IDLE, wait.as_millis() as u32, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), TIMER_IDLE);
            }
        }
    }

    pub fn on_idle_timer(&mut self) {
        if self.auto_hide() != AutoHide::Hide {
            self.schedule_idle();
            return;
        }
        self.hide_controls();
        self.hide_cursor();
        self.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lanterna_core::controls::{VolumeOpening, VolumeStep};

    /// The controls may hide now, with only the volume slider deciding whether they are in use.
    fn can_hide(opening: &VolumeOpening, open: f32) -> bool {
        let state = ControlsState {
            visible: true,
            has_media: true,
            profile: lanterna_core::MediaProfile::default(),
            paused: false,
            ended: false,
            something_open: false,
            screen_reader: false,
            in_use: opening.is_open(open),
            idle: theme::HIDE_AFTER,
        };
        state.auto_hide(theme::HIDE_AFTER) == AutoHide::Hide
    }

    #[test]
    fn the_controls_stay_while_the_volume_slider_is_open_and_hide_again_at_exactly_zero() {
        let mut opening = VolumeOpening::default();
        assert!(can_hide(&opening, 0.0));

        // The pointer comes and leaves before the slider has any width: it is forgotten and the controls hide.
        assert_eq!(opening.follow(true, true, 0.0), VolumeStep::Open);
        assert!(!can_hide(&opening, 0.0));
        assert_eq!(opening.follow(false, true, 0.0), VolumeStep::Cancel);
        assert!(can_hide(&opening, 0.0));

        // The slider opens and the pointer leaves: the controls stay until it is closed all the way.
        opening.follow(true, true, 0.0);
        assert_eq!(opening.follow(false, true, 0.5), VolumeStep::CloseLater);
        assert!(!can_hide(&opening, 0.5));
        assert!(opening.closes());
        assert!(!can_hide(&opening, 5e-5));
        assert!(can_hide(&opening, 0.0));
    }
}
