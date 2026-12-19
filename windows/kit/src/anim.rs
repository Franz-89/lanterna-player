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
        self.items.push(Item { target, from, to, start: now, dur });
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
mod tests {
    use super::*;

    #[test]
    fn easing_is_monotonic_and_clamped() {
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert!(ease_out_cubic(0.5) > 0.5, "ease-out starts fast");
        assert_eq!(ease_out_cubic(-3.0), 0.0);
        assert_eq!(ease_out_cubic(9.0), 1.0);
        let mut last = 0.0;
        for i in 0..=20 {
            let v = ease_out_cubic(i as f32 / 20.0);
            assert!(v >= last);
            last = v;
        }
    }

    #[test]
    fn spatial_motion_settles_without_changing_opacity() {
        assert_eq!(settle(0.0), 0.0);
        assert_eq!(settle(1.0), 1.0);
        assert!(settle(0.95) > 1.0);
        assert!((0..=100).all(|i| settle(i as f32 / 100.0) <= 1.025));
    }

    #[test]
    fn animates_then_finishes_and_goes_idle() {
        let t0 = Instant::now();
        let mut a = Animator::default();
        assert!(!a.is_active());
        a.start(Target::Controls, 0.0, 1.0, Duration::from_millis(100), t0);
        assert!(a.is_active());
        let mid = a.tick(t0 + Duration::from_millis(50));
        assert_eq!(mid.len(), 1);
        assert!(mid[0].1 > 0.5 && mid[0].1 < 1.0);
        assert!(a.is_active());
        let end = a.tick(t0 + Duration::from_millis(100));
        assert_eq!(end, vec![(Target::Controls, 1.0)]);
        assert!(!a.is_active());
        assert!(a.tick(t0 + Duration::from_millis(200)).is_empty());
    }

    #[test]
    fn unchanged_opacity_needs_no_ticks() {
        let mut a = Animator::default();
        a.start(Target::Osd, 1.0, 1.0, Duration::from_millis(100), Instant::now());
        assert!(!a.is_active());
    }

    #[test]
    fn restarting_replaces_and_cancel_removes() {
        let t0 = Instant::now();
        let mut a = Animator::default();
        a.start(Target::Osd, 0.0, 1.0, Duration::from_millis(100), t0);
        a.start(Target::Osd, 0.4, 0.0, Duration::from_millis(100), t0);
        assert_eq!(a.tick(t0).len(), 1);
        a.start(Target::Glyph, 0.0, 1.0, Duration::ZERO, t0);
        a.start(Target::ViewReset, 0.0, 1.0, Duration::from_millis(250), t0);
        a.cancel(Target::ViewReset);
        let values = a.tick(t0);
        assert!(values.contains(&(Target::Glyph, 1.0)));
        assert!(values.iter().any(|(t, v)| *t == Target::Osd && (*v - 0.4).abs() < 1e-6));
        assert!(a.is_active(), "the OSD animation is still running");
        a.tick(t0 + Duration::from_secs(1));
        assert!(!a.is_active());
    }
}
