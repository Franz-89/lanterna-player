//! Mouse input: hover, clicks, drags and the wheel.

use crate::app::App;
use crate::app::{Drag, TIMER_CLICK, VideoPress};
use crate::draw::anim::Target;
use crate::draw::widgets::WidgetId;
use crate::input::Command;
use crate::panels::gear::gear_panel::GearPage;
use crate::theme;
use crate::window;
use lanterna_core::input::{WheelTarget, wheel_target};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetDoubleClickTime, ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SM_CXDRAG, SM_CYDRAG, SetTimer};

impl App {
    pub fn on_click_timer(&mut self) {
        // SAFETY: plain timer call.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_CLICK);
        }
        if self.has_media && self.profile.click_to_pause {
            self.execute(Command::TogglePause);
        }
    }

    fn track_leave(&mut self) {
        if !self.leave_tracked {
            self.leave_tracked = lanterna_kit::window::track_mouse_leave(self.hwnd).is_ok();
        }
    }

    pub fn on_mouse_leave(&mut self) {
        self.leave_tracked = false;
        self.mouse_inside = false;
        self.edit_pointer_left();
        if self.drag == Drag::None {
            self.set_hover(None);
            self.sync_volume_expand();
            self.sync_bar_tooltip();
            self.transcript_hover(None);
            self.update_tooltip();
        }
        self.flush();
    }

    pub(crate) fn hit(&self, x: i32, y: i32) -> Option<WidgetId> {
        self.ui.as_ref().and_then(|u| {
            u.hit(
                x,
                y,
                self.controls_visible && self.has_media,
                self.empty_visible(),
            )
        })
    }

    pub(crate) fn set_hover(&mut self, id: Option<WidgetId>) {
        if self.hover == id {
            return;
        }
        if let Some(old) = self.hover.take() {
            if let Some(w) = self.ui.as_mut().and_then(|u| u.widget_mut(old)) {
                w.hot = false;
            }
            self.animate(Target::Hover(old), 0.0, theme::HOVER_ANIM);
        }
        if let Some(new) = id {
            if let Some(w) = self.ui.as_mut().and_then(|u| u.widget_mut(new)) {
                w.hot = true;
            }
            self.animate(Target::Hover(new), 1.0, theme::HOVER_ANIM);
        }
        self.hover = id;
        self.dirty_bar = true;
        self.dirty_empty = true;
        self.sync_volume_expand();
        self.sync_bar_tooltip();
    }

    pub fn on_mouse_move(&mut self, x: i32, y: i32) {
        if (x, y) == self.mouse && self.mouse_inside {
            return;
        }
        self.mouse = (x, y);
        self.mouse_inside = true;
        self.track_leave();
        self.activity();
        if self.overlay_hides_bar() {
            self.transcript_hover(None);
            self.settings_hover(x, y);
            self.flush();
            return;
        }
        if self.editing() && self.edit_pointer_move(x, y) {
            self.flush();
            return;
        }
        match self.drag {
            Drag::Seek(track) => self.scrub_to(track, x, false),
            Drag::Volume => self.volume_to(x, true),
            Drag::None if self.model_drag.is_some() => self.model_drag_move(x, y),
            Drag::None if self.is_looking() => self.look_move(x, y),
            Drag::None if self.image_pan.is_some() => self.image_pan_move(x, y),
            Drag::None => {
                if let Some(p) = self.press {
                    let (tx, ty) = (
                        window::metric(self.hwnd, SM_CXDRAG).max(4),
                        window::metric(self.hwnd, SM_CYDRAG).max(4),
                    );
                    if (x - p.x).abs() > tx || (y - p.y).abs() > ty {
                        self.press = None;
                        if self.drag_looks_around() {
                            // 360 video: the drag turns the view, starting from the point of the press.
                            self.begin_look((p.x, p.y));
                            self.look_move(x, y);
                        } else if self.drag_pans_image() {
                            self.begin_image_pan((p.x, p.y));
                            self.image_pan_move(x, y);
                        } else if !self.win.fullscreen {
                            let mut pt = POINT { x, y };
                            // SAFETY: valid point for the conversion; releasing our own capture.
                            unsafe {
                                let _ = ClientToScreen(self.hwnd, &mut pt);
                                let _ = ReleaseCapture();
                            }
                            self.pending_window_drag = Some((pt.x, pt.y));
                        }
                    }
                }
                if self.pressed.is_none() {
                    let hit = self.hit(x, y);
                    self.set_hover(hit);
                    self.sync_volume_expand();
                    self.sync_bar_tooltip();
                    let on_orient = self.orient_hit(x, y);
                    self.set_orient_hot(on_orient);
                    self.transcript_hover(Some((x, y)));
                }
            }
        }
        self.update_tooltip();
        self.flush();
    }

    pub fn on_button_down(&mut self, x: i32, y: i32, double_click: bool) {
        // A flag left from an earlier press whose release never reached us (the window resized or the
        // capture was dropped) must not swallow this click.
        self.ignore_next_up = false;
        self.mouse = (x, y);
        self.mouse_inside = true;
        self.focus_clear();
        self.activity();
        self.sync_bar_tooltip();
        let taken = if self.editing() {
            self.edit_button_down(x, y, double_click)
        } else {
            self.settings_open && self.settings_button_down(x, y)
        };
        if taken {
            self.flush();
            return;
        }
        if let Some(id) = self.hit(x, y) {
            // SAFETY: capturing the mouse for our own window.
            unsafe {
                SetCapture(self.hwnd);
            }
            self.pressed = Some(id);
            if let Some(w) = self.ui.as_mut().and_then(|u| u.widget_mut(id)) {
                w.pressed = true;
            }
            self.dirty_bar = true;
            self.dirty_empty = true;
            match id {
                WidgetId::Seek => {
                    self.begin_scrub(x);
                }
                WidgetId::Volume if !self.passthrough_volume_notice() => {
                    self.drag = Drag::Volume;
                    self.volume_to(x, false);
                }
                _ => {}
            }
        } else if !self.win.is_compact()
            && self
                .ui
                .as_ref()
                .is_some_and(|u| self.controls_visible && self.has_media && u.over_bar(x, y))
        {
            // Padding of the bar: swallow the click.
        } else if self.transcript_press(x, y) {
            // The panel is not the player: a press there neither moves the window nor fills the screen.
        } else if self.orient_hit(x, y) {
            // SAFETY: capturing the mouse for our own window.
            unsafe {
                SetCapture(self.hwnd);
            }
            self.orient_pressed = true;
        } else if double_click {
            // SAFETY: plain timer call.
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_CLICK);
            }
            self.ignore_next_up = true;
            if self.win.is_pip() {
                self.leave_pip();
            } else {
                self.toggle_fullscreen();
            }
        } else if self.model_press(x, y, crate::model_view::input::Button::Left) {
            // The drag turns the model (or pans it with Shift); it never moves the window.
        } else {
            // SAFETY: capturing the mouse for our own window.
            unsafe {
                SetCapture(self.hwnd);
            }
            self.press = Some(VideoPress { x, y });
        }
        self.update_tooltip();
        self.flush();
    }

    pub fn on_button_up(&mut self, x: i32, y: i32) {
        // SAFETY: releasing our own capture.
        unsafe {
            let _ = ReleaseCapture();
        }
        let taken = if self.editing() {
            self.edit_button_up(x, y)
        } else {
            self.settings_button_up(x, y)
        };
        if taken {
            self.flush();
            return;
        }
        if self.transcript_release(x, y) {
            self.ignore_next_up = false;
            self.flush();
            return;
        }
        if std::mem::take(&mut self.orient_pressed) {
            if self.orient_hit(x, y) {
                self.reset_view();
            }
            self.flush();
            return;
        }
        self.model_drag_end();
        self.end_look(true);
        self.end_image_pan();
        let drag = std::mem::replace(&mut self.drag, Drag::None);
        let pressed = self.pressed.take();
        if let Some(id) = pressed {
            if let Some(w) = self.ui.as_mut().and_then(|u| u.widget_mut(id)) {
                w.pressed = false;
            }
            self.dirty_bar = true;
            self.dirty_empty = true;
        }
        match drag {
            Drag::Seek(track) => self.scrub_to(track, x, true),
            Drag::Volume => {}
            Drag::None => {
                if let Some(id) = pressed
                    && self.hit(x, y) == Some(id)
                {
                    self.activate(id);
                }
            }
        }
        if self.ignore_next_up {
            self.ignore_next_up = false;
            self.press = None;
        } else if self.press.take().is_some() && self.has_media && self.profile.click_to_pause {
            // A click on the video: toggle pause once the double-click time has passed without a second click.
            // SAFETY: plain timer call.
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_CLICK, GetDoubleClickTime(), None);
            }
        }
        let hit = self.hit(x, y);
        self.set_hover(hit);
        self.sync_volume_expand();
        self.sync_bar_tooltip();
        self.update_tooltip();
        self.flush();
    }

    pub fn on_capture_lost(&mut self) {
        if self.editing() {
            self.edit_capture_lost();
        } else {
            self.settings_capture_lost();
        }
        self.drag = Drag::None;
        self.sync_volume_expand();
        self.press = None;
        self.orient_pressed = false;
        self.model_drag_end();
        self.end_look(false);
        self.end_image_pan();
        self.transcript_capture_lost();
        if let Some(id) = self.pressed.take()
            && let Some(w) = self.ui.as_mut().and_then(|u| u.widget_mut(id))
        {
            w.pressed = false;
        }
        self.scrub = None;
        self.dirty_bar = true;
        self.dirty_empty = true;
        self.update_tooltip();
        self.flush();
    }

    /// `at` is where the wheel turned, in client pixels (not necessarily where the pointer last moved).
    pub fn on_wheel(&mut self, delta: i32, at: (i32, i32)) {
        self.mouse = at;
        self.activity();
        let taken = if self.editing() {
            self.edit_wheel(delta)
        } else {
            self.settings_open && self.settings_wheel(delta)
        };
        if taken || (!self.overlay_hides_bar() && self.transcript_wheel(delta, at)) {
            self.flush();
            return;
        }
        let over_volume = matches!(
            self.hit(at.0, at.1),
            Some(WidgetId::Mute | WidgetId::Volume)
        );
        let target = wheel_target(
            self.model_is_open(),
            self.is_360(),
            self.can_image_zoom_pan(),
            Self::mods().primary,
            over_volume,
        );
        match target {
            WheelTarget::Model => self.model_wheel(delta, at),
            WheelTarget::ImageZoom => self.zoom_image_by_wheel(delta, at),
            WheelTarget::Zoom => {
                let steps = self.wheel_rest.push(f64::from(delta));
                if steps != 0 {
                    // Wheel up (positive) zooms in.
                    self.zoom_view(f64::from(steps));
                }
            }
            WheelTarget::Volume => {
                let steps = self.wheel_rest.push(f64::from(delta));
                if steps != 0 {
                    self.execute(Command::VolumeStep(steps));
                }
            }
        }
        self.flush();
    }

    pub(crate) fn activate(&mut self, id: WidgetId) {
        match id {
            WidgetId::PlayPause => self.execute(Command::TogglePause),
            WidgetId::Previous => self.execute(Command::PreviousFile),
            WidgetId::Next => self.execute(Command::NextFile),
            WidgetId::Mute => self.execute(Command::ToggleMute),
            WidgetId::Subtitles => self.toggle_subtitles(),
            WidgetId::Transcript => self.toggle_audio_panel(),
            WidgetId::Zoom => self.execute(Command::ImageToggleActualSize),
            WidgetId::Rotate => self.execute(Command::RotateStep(1)),
            WidgetId::Slideshow => self.execute(Command::ToggleSlideshow),
            WidgetId::Motion => self.execute(Command::ToggleMotion),
            WidgetId::Info => self.execute(Command::ShowImageInfo),
            WidgetId::Edit => self.execute(Command::EditPicture),
            WidgetId::ResetView => self.execute(Command::ModelResetView),
            WidgetId::Turntable => self.execute(Command::ToggleTurntable),
            WidgetId::Wireframe => self.execute(Command::ToggleWireframe),
            WidgetId::Settings => {
                self.toggle_gear(GearPage::Root, self.focus == Some(WidgetId::Settings));
            }
            WidgetId::Pip => self.execute(Command::TogglePip),
            WidgetId::Cast => {
                self.search_before_menu(true);
                self.request_menu_from_button(WidgetId::Cast);
            }
            WidgetId::Fullscreen => self.execute(Command::ToggleFullscreen),
            WidgetId::Restore => self.leave_pip(),
            WidgetId::Close => self.request_close(),
            WidgetId::OpenFile => self.execute(Command::OpenFile),
            WidgetId::Convert => self.open_convert(),
            WidgetId::Recent(index) => self.open_recent(usize::from(index)),
            WidgetId::Elapsed | WidgetId::Total => {
                if self.view_duration() > 0.0 {
                    self.show_remaining = !self.show_remaining;
                    self.sync_bar();
                    self.update_tooltip();
                }
            }
            WidgetId::Skip => self.skip_now(),
            WidgetId::NextPlay => self.next_play_now(),
            WidgetId::Seek | WidgetId::Volume => {}
        }
    }
}
