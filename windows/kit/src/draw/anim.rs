//! Time-driven animations. The owner arms a UI timer only while [`Animator::is_active`] is true,
//! so an idle player has no periodic wake-ups.

use std::time::{Duration, Instant};

use super::widgets::WidgetId;

/// What an animation drives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// Opacity (and slide) of the top and bottom bars: 0 hidden, 1 shown.
    Controls,
    /// Opacity of the OSD pill.
    Osd,
    /// Progress 0..1 of the centre play/pause glyph (scale up and fade out).
    Glyph,
    /// Opacity and slide of the settings overlay: 0 hidden, 1 shown.
    Settings,
    /// Hover amount 0..1 of a widget.
    Hover(WidgetId),
    /// Inline volume slider expand/collapse progress 0..1.
    VolumeExpand,
    /// Progress 0..1 of the return of a 360 view to its initial direction.
    ViewReset,
}

/// Cubic ease-out: fast start, gentle stop.
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Ease-out with a short, damped return. Input is already cubic-out; keep
/// opacity monotonic and apply this only to spatial properties.
pub fn settle(progress: f32) -> f32 {
    let p = progress.clamp(0.0, 1.0);
    p + 1.55 * p.powi(3) * (1.0 - p)
}

/// A repeating 0…1 pulse that rests gently at both ends.
pub fn pulse(elapsed: Duration, period: Duration) -> f32 {
    let turns = elapsed.as_secs_f32() / period.as_secs_f32();
    (1.0 - (std::f32::consts::TAU * turns.fract()).cos()) * 0.5
}

#[derive(Debug, Clone, Copy)]
struct Item {
    target: Target,
    from: f32,
    to: f32,
    start: Instant,
    dur: Duration,
}

impl Item {
    fn value_at(&self, now: Instant) -> (f32, bool) {
        if self.dur.is_zero() {
            return (self.to, true);
        }
        let t = now.saturating_duration_since(self.start).as_secs_f32() / self.dur.as_secs_f32();
        let v = self.from + (self.to - self.from) * ease_out_cubic(t);
        (v, t >= 1.0)
    }
}

#[derive(Debug, Default)]
pub struct Animator {
    items: Vec<Item>,
}

impl Animator {
    /// Starts (or retargets) the animation of `target`.
    pub fn start(&mut self, target: Target, from: f32, to: f32, dur: Duration, now: Instant) {
        self.items.retain(|i| i.target != target);
        // Repeated OSD messages at full opacity only restart the hold in App.
        // Settings still need their completion notification to detach the panel.
        if from == to && target != Target::Settings {
            return;
        }
        let dur = if from == to { Duration::ZERO } else { dur };
        self.items.push(Item {
            target,
            from,
            to,
            start: now,
            dur,
        });
    }

    /// Stops the animation of `target` where it is, without reporting a final value.
    pub fn cancel(&mut self, target: Target) {
        self.items.retain(|i| i.target != target);
    }

    pub fn is_active(&self) -> bool {
        !self.items.is_empty()
    }

    /// Current value of every running animation. Finished ones report their end value once and are dropped.
    pub fn tick(&mut self, now: Instant) -> Vec<(Target, f32)> {
        let mut out = Vec::with_capacity(self.items.len());
        self.items.retain(|i| {
            let (v, done) = i.value_at(now);
            out.push((i.target, if done { i.to } else { v }));
            !done
        });
        out
    }
}

#[cfg(test)]
mod tests;
