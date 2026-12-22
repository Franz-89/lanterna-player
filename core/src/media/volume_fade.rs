//! The volume the sleep timer fades, and the volume to give back. Pure state; the apps ask the
//! player for the volumes it returns.

/// Volumes the fade asked for are told apart from the user's own within this much (volume is 0-100).
const SAME_VOLUME: f64 = 0.6;
/// How many of the volumes the fade asked for are remembered.
const SENT_KEPT: usize = 4;

/// Whether the volume may fade: not while casting, with passthrough audio or with nothing open.
pub fn fade_allowed(casting: bool, passthrough: bool, open: bool) -> bool {
    !casting && !passthrough && open
}

/// The fade of one file: the user's own volume while it is faded.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VolumeFade {
    base: Option<f64>,
    sent: Vec<f64>,
}

impl VolumeFade {
    /// The user's own volume while a fade is on, `None` when none is.
    pub fn base(&self) -> Option<f64> {
        self.base
    }

    pub fn is_fading(&self) -> bool {
        self.base.is_some()
    }

    /// One beat of the fade. Returns the volume to ask the player for, if any: `gain` times the
    /// user's own volume while the fade runs; the user's own volume back when it ends (`gain` of 1
    /// or more) or may not run (`allowed` false). A `current` volume the fade did not ask for is
    /// the user's own change, by whatever control: it becomes the volume to give back.
    pub fn drive(&mut self, gain: f64, allowed: bool, current: f64) -> Option<f64> {
        if gain >= 1.0 || !allowed {
            return self.restore(current);
        }
        if self.base.is_none() || self.user_changed(current) {
            self.base = Some(current);
            self.sent.clear();
        }
        let volume = self.base.unwrap_or(current) * gain;
        self.sent.push(volume);
        if self.sent.len() > SENT_KEPT {
            self.sent.remove(0);
        }
        Some(volume)
    }

    /// Ends the fade: the user's own volume to give back, if a fade was on. `current` is the volume
    /// the player has now: a change the user made since the last beat is not lost.
    pub fn restore(&mut self, current: f64) -> Option<f64> {
        if self.user_changed(current) {
            self.base = Some(current);
        }
        self.sent.clear();
        self.base.take()
    }

    /// Whether `current` is a volume the fade did not ask for.
    fn user_changed(&self, current: f64) -> bool {
        !self.sent.is_empty()
            && self
                .sent
                .iter()
                .all(|sent| (sent - current).abs() > SAME_VOLUME)
    }
}

#[cfg(test)]
mod tests;
