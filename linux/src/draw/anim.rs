//! Time-driven animations. The owner runs a frame-clock callback only while [`Animator::is_active`]
//! is true, so an idle player never wakes the interface up (mirrors windows/kit/src/draw/anim.rs).

use std::time::{Duration, Instant};

use crate::controls::layout::WidgetId;

/// What an animation drives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// Opacity (and slide) of the bar and the header: 0 hidden, 1 shown.
    Controls,
    /// Opacity of the OSD pill.
    Osd,
    /// Progress 0..1 of the centre play/pause glyph (scale up and fade out).
    Glyph,
    /// How far the side panel (settings or about) has slid in: 0 gone, 1 shown.
    Panel,
    /// Progress 0..1 of the animated return to the initial 360 view.
    ViewReset,
    /// Hover amount 0..1 of a widget.
    Hover(WidgetId),
    /// How far the volume slider has opened beside the speaker, 0..1.
    VolumeExpand,
}

/// Cubic ease-out: fast start, gentle stop.
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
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
        (
            self.from + (self.to - self.from) * ease_out_cubic(t),
            t >= 1.0,
        )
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
        if from == to {
            return;
        }
        self.items.push(Item {
            target,
            from,
            to,
            start: now,
            dur,
        });
    }

    /// Stops the animation of `target` where it is.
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
