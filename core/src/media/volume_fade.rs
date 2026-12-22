//! The volume of the player split in two: the user's own, and the fade the sleep timer puts over
//! it. Pure state; the player owns one and writes the output volume to mpv.
//!
//! The user's volume is written only by the normal volume call (keys, wheel, slider, menu, media
//! keys, MPRIS, phone remote), so it is always known, with no guessing from what the player
//! reports. The fade has its own call that changes the output volume without touching it.

/// Whether the volume may fade: not while casting, with passthrough audio or with nothing open.
pub fn fade_allowed(casting: bool, passthrough: bool, open: bool) -> bool {
    !casting && !passthrough && open
}

/// The factor to ask the player for this beat: the fade's own while it may run, 1 (the user's
/// volume back) when casting or passthrough starts or the file closes.
pub fn gain_to_ask(gain: f64, allowed: bool) -> f64 {
    if allowed && !gain.is_nan() {
        gain.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VolumeFade {
    user: f64,
    gain: f64,
}

impl VolumeFade {
    pub fn new(user: f64) -> Self {
        Self { user, gain: 1.0 }
    }

    /// The user's own volume: what the controls show and what is saved.
    pub fn user(&self) -> f64 {
        self.user
    }

    /// The fade's factor, 1 when no fade is on.
    pub fn gain(&self) -> f64 {
        self.gain
    }

    pub fn is_fading(&self) -> bool {
        self.gain < 1.0
    }

    /// The volume the output plays at: the user's, scaled by the fade.
    pub fn output(&self) -> f64 {
        self.user * self.gain
    }

    /// The user chose a volume; a fade in progress scales from it at once. Returns the output.
    pub fn set_user(&mut self, user: f64) -> f64 {
        self.user = user;
        self.output()
    }

    /// The fade asks for `gain` times the user's volume; 1 or more (or not a number) ends it.
    /// Returns the output.
    pub fn set_gain(&mut self, gain: f64) -> f64 {
        self.gain = if gain.is_nan() {
            1.0
        } else {
            gain.clamp(0.0, 1.0)
        };
        self.output()
    }
}

#[cfg(test)]
mod tests;
