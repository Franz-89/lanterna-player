//! Steps of the speed and the volume, and the mouse wheel and touchpad scrolling that drives them.

/// Next speed for a step of `steps` quarter units, clamped to 0.25..=4.
pub fn stepped_speed(current: f64, steps: i32) -> f64 {
    let quarters = (current * 4.0).round() + f64::from(steps);
    (quarters / 4.0).clamp(0.25, 4.0)
}

/// Next volume for `steps` steps of `step` percent, clamped to 0..=`VOLUME_MAX`.
pub fn stepped_volume(current: f64, steps: i32, step: u32) -> f64 {
    (current + f64::from(steps) * f64::from(step)).clamp(0.0, lanterna_core::VOLUME_MAX)
}

/// Pixels of a smooth (touchpad) scroll that make one wheel step.
pub const SMOOTH_PIXELS_PER_STEP: f64 = 40.0;

/// Turns scroll deltas into whole steps: a mouse wheel notch is one step, a touchpad's smooth
/// scrolling accumulates until it adds up to one. Scrolling the other way drops what was left over.
#[derive(Debug, Default)]
pub struct WheelSteps {
    rest: f64,
}

impl WheelSteps {
    /// `delta` in steps (a notch is 1.0, positive is scrolling down). Returns the whole steps now
    /// due, positive for down.
    pub fn push(&mut self, delta: f64) -> i32 {
        if !delta.is_finite() || delta == 0.0 {
            return 0;
        }
        if self.rest != 0.0 && self.rest.signum() != delta.signum() {
            self.rest = 0.0;
        }
        self.rest += delta;
        let whole = self.rest.trunc();
        self.rest -= whole;
        whole as i32
    }

    /// The scroll ended: nothing carries over to the next one.
    pub fn reset(&mut self) {
        self.rest = 0.0;
    }
}

/// What a turn of the wheel does when no panel takes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WheelTarget {
    /// Zooms a 3D model at the pointer.
    Model,
    /// Zooms the 360 view.
    Zoom,
    /// Zooms a flat picture at the pointer.
    ImageZoom,
    /// Steps the volume.
    Volume,
}

/// Where a wheel turn goes: on a 3D model (`model`) it zooms at the pointer, over the volume
/// controls too; on a flat picture (`image_zoom`) it zooms at the pointer, with or
/// without Ctrl; flat video, and the speaker button or volume slider, change the volume; elsewhere
/// on a 360 video the wheel zooms, and Ctrl+wheel zooms even over those controls.
pub fn wheel_target(
    model: bool,
    is_360: bool,
    image_zoom: bool,
    ctrl: bool,
    over_volume_control: bool,
) -> WheelTarget {
    if model {
        WheelTarget::Model
    } else if is_360 && (ctrl || !over_volume_control) {
        WheelTarget::Zoom
    } else if image_zoom {
        WheelTarget::ImageZoom
    } else {
        WheelTarget::Volume
    }
}
