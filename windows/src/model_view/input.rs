//! What the pointer and the keys do to a 3D model: the drag that orbits or pans it, the wheel and the
//! pinch that zoom it at the pointer, and the commands of the Model key scope.

use crate::app::App;
use crate::input::Command;
use windows::Win32::Foundation::LPARAM;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::Input::Touch::{
    CloseGestureInfoHandle, GESTUREINFO, GetGestureInfo, HGESTUREINFO,
};

/// `GID_BEGIN` and `GID_ZOOM` of the gesture messages.
const GID_BEGIN: u32 = 1;
const GID_ZOOM: u32 = 3;

/// A mouse button that can drag the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Button {
    Left,
    Middle,
}

/// What a drag does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Gesture {
    /// Turns the model around its middle.
    Orbit,
    /// Moves the model in the view plane.
    Pan,
}

/// The left button orbits, the middle button pans, and Shift turns the left button into the middle one.
pub(crate) fn gesture_for(button: Button, shift: bool) -> Gesture {
    match (button, shift) {
        (Button::Left, false) => Gesture::Orbit,
        _ => Gesture::Pan,
    }
}

/// A drag in progress: what it does and where the pointer was last.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ModelDrag {
    pub gesture: Gesture,
    pub button: Button,
    pub last: (i32, i32),
}

/// Wheel notches of a wheel turn of `delta` (120 is one notch); a fine wheel gives fractions.
pub(crate) fn wheel_steps(delta: i32) -> f64 {
    f64::from(delta) / 120.0
}

/// The zoom factor of a pinch whose fingers were `before` apart and are `now`; `None` when either
/// distance is not usable.
pub(crate) fn pinch_factor(before: u64, now: u64) -> Option<f64> {
    (before > 0 && now > 0).then(|| now as f64 / before as f64)
}

/// True for the commands that do nothing for a model and show nothing: they belong to a video, a
/// picture or the sound.
pub(crate) fn is_inert(cmd: Command) -> bool {
    matches!(
        cmd,
        Command::TogglePause
            | Command::SeekSecs(_)
            | Command::SeekStep(_)
            | Command::SeekPercent(_)
            | Command::FrameOrMinute(_)
            | Command::FrameStep(_)
            | Command::SpeedStep(_)
            | Command::SpeedReset
            | Command::NextChapter
            | Command::PreviousChapter
            | Command::SkipIntro
            | Command::MarkIntro
            | Command::ToggleSubtitles
            | Command::CycleSubtitles
            | Command::CycleAudio
            | Command::SubtitleDelay(_)
            | Command::AudioDelay(_)
            | Command::ToggleClearerDialogue
            | Command::CycleRepeat
            | Command::RepeatAb
            | Command::ToggleFillScreen
            | Command::Screenshot
            | Command::ShowStatistics
            | Command::TogglePip
            | Command::ZoomView(_)
            | Command::ResetView
            | Command::ToggleSlideshow
            | Command::ImageToggleActualSize
            | Command::ImageZoom(_)
            | Command::ImageResetView
            | Command::ToggleMotion
            | Command::RotateStep(_)
    )
}

impl App {
    fn model_viewport(&self) -> (f64, f64) {
        let (w, h) = self.client();
        (f64::from(w.max(1)), f64::from(h.max(1)))
    }

    /// A button went down on the model: the drag starts at once. False when no model is open.
    pub(crate) fn model_press(&mut self, x: i32, y: i32, button: Button) -> bool {
        if !self.model_is_open() {
            return false;
        }
        let gesture = gesture_for(button, Self::mods().shift);
        // SAFETY: capturing the mouse for our own window.
        unsafe {
            SetCapture(self.hwnd);
        }
        if let Some(player) = self.engine.player() {
            player.model_begin_drag();
        }
        self.model_drag = Some(ModelDrag {
            gesture,
            button,
            last: (x, y),
        });
        // The drag stops the turntable: the bar follows.
        self.sync_bar();
        true
    }

    /// The pointer moved while the drag is on.
    pub(crate) fn model_drag_move(&mut self, x: i32, y: i32) {
        let Some(mut drag) = self.model_drag else {
            return;
        };
        let (dx, dy) = (f64::from(x - drag.last.0), f64::from(y - drag.last.1));
        drag.last = (x, y);
        self.model_drag = Some(drag);
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        let viewport = self.model_viewport();
        let now = self.model.now();
        if let Some(player) = self.engine.player() {
            match drag.gesture {
                Gesture::Orbit => player.model_orbit(dx, dy, viewport, now),
                Gesture::Pan => player.model_pan(dx, dy, viewport),
            }
        }
        self.model_changed();
    }

    /// The button went up (or the capture was lost): the model coasts on if it was moving.
    pub(crate) fn model_drag_end(&mut self) {
        if self.model_drag.take().is_none() {
            return;
        }
        let now = self.model.now();
        if let Some(player) = self.engine.player() {
            player.model_release(now);
        }
        self.model_changed();
    }

    /// The middle button went down over the picture (not over a control or a panel).
    pub fn on_middle_down(&mut self, x: i32, y: i32) {
        if self.settings_open
            || self.hit(x, y).is_some()
            || self.model_drag.is_some()
            || self.drag != crate::app::Drag::None
            || self.press.is_some()
            || self.pressed.is_some()
        {
            return;
        }
        self.mouse = (x, y);
        self.activity();
        self.model_press(x, y, Button::Middle);
    }

    pub fn on_middle_up(&mut self) {
        if self.model_drag.is_some_and(|d| d.button == Button::Middle) {
            // SAFETY: releasing our own capture.
            unsafe {
                let _ = ReleaseCapture();
            }
            self.model_drag_end();
        }
    }

    /// The wheel zooms the model at the pointer.
    pub(crate) fn model_wheel(&mut self, delta: i32, at: (i32, i32)) {
        let viewport = self.model_viewport();
        if let Some(player) = self.engine.player() {
            player.model_zoom_steps(
                wheel_steps(delta),
                (f64::from(at.0), f64::from(at.1)),
                viewport,
            );
        }
        self.model_changed();
    }

    /// A touch gesture: a pinch zooms at the point between the fingers.
    pub fn on_gesture(&mut self, handle: LPARAM) -> bool {
        if !self.model_is_open() {
            return false;
        }
        let mut info = GESTUREINFO {
            cbSize: size_of::<GESTUREINFO>() as u32,
            ..Default::default()
        };
        let handle = HGESTUREINFO(handle.0 as *mut _);
        // SAFETY: `handle` comes from the gesture message being handled; `info` is sized for the call.
        let got = unsafe { GetGestureInfo(handle, &mut info) }.is_ok();
        // Only the pinch is ours; pan, rotate and tap go to the default handling, so touch keeps
        // working as everywhere else (the default handler also closes the handle).
        if !got || info.dwID != GID_ZOOM {
            return false;
        }
        if info.dwFlags & GID_BEGIN != 0 {
            self.pinch_distance = Some(info.ullArguments);
        } else if let Some(before) = self.pinch_distance.replace(info.ullArguments)
            && let Some(factor) = pinch_factor(before, info.ullArguments)
        {
            let mut at = windows::Win32::Foundation::POINT {
                x: i32::from(info.ptsLocation.x),
                y: i32::from(info.ptsLocation.y),
            };
            // SAFETY: converting a point of our own window.
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::ScreenToClient(self.hwnd, &mut at);
            }
            let viewport = self.model_viewport();
            if let Some(player) = self.engine.player() {
                player.model_zoom_factor(factor, (f64::from(at.x), f64::from(at.y)), viewport);
            }
            self.model_changed();
        }
        // SAFETY: the handle is closed once, here (the message is answered with 0).
        unsafe {
            let _ = CloseGestureInfoHandle(handle);
        }
        true
    }

    /// The commands of a model. True when `cmd` was handled (or has nothing to do for a model).
    pub(crate) fn model_command(&mut self, cmd: Command) -> bool {
        if !self.model_is_open() {
            return false;
        }
        if is_inert(cmd) {
            return true;
        }
        let centre = {
            let (w, h) = self.model_viewport();
            (w / 2.0, h / 2.0)
        };
        let viewport = self.model_viewport();
        let Some(player) = self.engine.player() else {
            return false;
        };
        let state = player.model_state();
        match cmd {
            Command::ModelZoom(steps) => {
                player.model_zoom_steps(f64::from(steps), centre, viewport)
            }
            Command::ModelResetView => player.model_reset(),
            Command::ToggleTurntable => {
                player.model_set_auto_rotate(!state.is_some_and(|s| s.auto_rotate));
            }
            Command::ToggleWireframe => {
                player.model_set_wireframe(!state.is_some_and(|s| s.wireframe));
            }
            Command::LookStep { yaw, pitch } => {
                player.model_key_orbit(f64::from(yaw), f64::from(pitch));
            }
            _ => return false,
        }
        self.model_changed();
        self.sync_bar();
        true
    }
}

#[cfg(test)]
mod tests;
