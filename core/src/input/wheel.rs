//! The notches of a wheel.

/// Turns the reports of a wheel or a touchpad into whole steps: what is smaller than a step adds up until it makes
/// one. Turning the other way drops what was left over.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WheelSteps {
    /// What one step is in the unit of the reports.
    step: f64,
    rest: f64,
}

impl WheelSteps {
    /// For a device that reports `step` for one notch.
    pub const fn new(step: f64) -> Self {
        Self { step, rest: 0.0 }
    }

    /// Adds a report and gives the whole steps now complete, with its sign.
    pub fn push(&mut self, delta: f64) -> i32 {
        if !delta.is_finite() || delta == 0.0 {
            return 0;
        }
        if self.rest != 0.0 && self.rest.signum() != delta.signum() {
            self.rest = 0.0;
        }
        self.rest += delta;
        let whole = (self.rest / self.step).trunc();
        self.rest -= whole * self.step;
        whole as i32
    }

    /// The gesture is over: nothing of it counts for the next one.
    pub fn reset(&mut self) {
        self.rest = 0.0;
    }
}

#[cfg(test)]
mod tests;
