//! Showing and hiding the controls and the mouse cursor.

use crate::app::App;
use crate::app::{Drag, TIMER_IDLE};
use crate::draw::anim::Target;
use crate::theme;
use std::time::{Duration, Instant};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

#[derive(Debug, Clone, Copy)]
pub(crate) struct AutoHideState {
    pub auto_hide: bool,
    pub controls_visible: bool,
    pub has_media: bool,
    pub paused: bool,
    pub eof_reached: bool,
    pub settings_open: bool,
    pub menu_open: bool,
    pub volume_expanded: bool,
}

pub(crate) fn can_auto_hide_with(s: AutoHideState) -> bool {
    s.auto_hide
        && s.controls_visible
        && s.has_media
        && !s.paused
        && !s.eof_reached
        && !s.settings_open
        && !s.menu_open
        && !s.volume_expanded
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

    fn can_auto_hide(&self) -> bool {
        can_auto_hide_with(AutoHideState {
            auto_hide: self.profile.auto_hide,
            controls_visible: self.controls_visible,
            has_media: self.has_media,
            paused: self.profile.play_pause && self.st.paused,
            eof_reached: self.st.eof_reached,
            settings_open: self.settings_open,
            menu_open: self.menu_open,
            volume_expanded: self.volume_expanded(),
        })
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
            || self.image_pan.is_some()
            || self.model_drag.is_some()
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controls::bottom_bar::BottomBar;
    use crate::controls::scrub::{
        VolumeExpandState, VolumeExpandStep, decide_volume_expand, is_volume_expanded,
    };

    #[test]
    fn auto_hide_tracks_volume_expand_lifecycle_to_exact_zero() {
        let mut bar = BottomBar::new();
        let can_hide = |b: &BottomBar, s: VolumeExpandState| {
            let expanded =
                is_volume_expanded(b.volume_expand_t(), s.expand_wanted, s.collapse_armed);
            can_auto_hide_with(AutoHideState {
                auto_hide: true,
                controls_visible: true,
                has_media: true,
                paused: false,
                eof_reached: false,
                settings_open: false,
                menu_open: false,
                volume_expanded: expanded,
            })
        };

        let mut state = VolumeExpandState {
            expand_wanted: false,
            collapse_armed: false,
        };
        assert!(can_hide(&bar, state));

        // Hover then leave before the first tick: expansion cancels cleanly and auto-hide works.
        let (s1, step) = decide_volume_expand(state, true, true, bar.volume_expand_t());
        assert_eq!(step, VolumeExpandStep::StartExpand);
        assert!(!can_hide(&bar, s1));
        let (s2, step) = decide_volume_expand(s1, false, true, bar.volume_expand_t());
        assert_eq!(step, VolumeExpandStep::CancelPendingExpand);
        assert!(can_hide(&bar, s2));

        // Hover, tick, leave, collapse through near-zero tolerance to exact 0.0: auto-hide resumes.
        let (s3, _) = decide_volume_expand(s2, true, true, bar.volume_expand_t());
        assert!(bar.set_volume_expand(0.5));
        let (s4, step) = decide_volume_expand(s3, false, true, bar.volume_expand_t());
        assert_eq!(step, VolumeExpandStep::ArmCollapseTimer);
        assert!(!can_hide(&bar, s4));
        state = VolumeExpandState {
            expand_wanted: false,
            collapse_armed: false,
        };
        assert!(bar.set_volume_expand(5e-5));
        assert!(!can_hide(&bar, state));
        assert!(bar.set_volume_expand(0.0));
        assert_eq!(bar.volume_expand_t(), 0.0);
        assert!(can_hide(&bar, state));

        assert!(!can_auto_hide_with(AutoHideState {
            auto_hide: false,
            controls_visible: true,
            has_media: true,
            paused: false,
            eof_reached: false,
            settings_open: false,
            menu_open: false,
            volume_expanded: false,
        }));
    }
}
