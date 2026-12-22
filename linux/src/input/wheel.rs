//! The steps of the mouse wheel and of touchpad scrolling.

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
