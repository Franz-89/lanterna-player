//! The volume slider: its two-part track (the normal volume, then the boost above 100 %), and when it opens
//! beside the speaker and closes again.

use super::Rect;
use crate::theme::CHAPTER_GAP;
use crate::{VOLUME_MAX, volume_limit};

/// How close to 100 % a drag has to come to stay there, in percentage points.
const SNAP: f32 = 3.0;
/// The most of the track the gap at 100 % takes while the slider is still opening.
const GAP_MAX: f32 = 0.25;

/// The track of a volume slider. Positions are fractions of its width. The local volume goes past 100 %: a gap at
/// 100 % splits its track, so that the mark has a place of its own. A TV's stops there and has a plain track.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VolumeTrack {
    /// Where the normal part ends and the boost starts; `None` on a plain track.
    pub parts: Option<(f32, f32)>,
}

impl VolumeTrack {
    /// The track of a slider `width` wide.
    pub fn new(width: f32, casting: bool) -> Self {
        if casting {
            return Self { parts: None };
        }
        let gap = (CHAPTER_GAP / width.max(CHAPTER_GAP)).min(GAP_MAX);
        let normal_end = (1.0 - gap) * Self::normal();
        Self {
            parts: Some((normal_end, normal_end + gap)),
        }
    }

    /// Where 100 % is in the range of the local volume.
    fn normal() -> f32 {
        (volume_limit(true) / VOLUME_MAX) as f32
    }

    /// The most the slider can say, in percent.
    pub fn limit(&self) -> f64 {
        volume_limit(self.parts.is_none())
    }

    /// Where the knob is for a volume in percent.
    pub fn knob(&self, volume: f64) -> f32 {
        let value = (volume / self.limit()).clamp(0.0, 1.0) as f32;
        let Some((normal_end, boost_start)) = self.parts else {
            return value;
        };
        let normal = Self::normal();
        if value < normal {
            normal_end * value / normal
        } else if value > normal {
            boost_start + (1.0 - boost_start) * (value - normal) / (1.0 - normal)
        } else {
            (normal_end + boost_start) / 2.0
        }
    }

    /// The volume in percent for a pointer at `fraction` of the track. The gap is 100, and so is what a drag
    /// passes close to it.
    pub fn volume(&self, fraction: f32, dragging: bool) -> f64 {
        let fraction = fraction.clamp(0.0, 1.0);
        let Some((normal_end, boost_start)) = self.parts else {
            return (f64::from(fraction) * self.limit()).round();
        };
        let (normal, most) = (volume_limit(true) as f32, VOLUME_MAX as f32);
        let volume = if fraction < normal_end {
            normal * (fraction / normal_end)
        } else if fraction > boost_start {
            normal + (most - normal) * ((fraction - boost_start) / (1.0 - boost_start))
        } else {
            normal
        };
        if dragging && (volume - normal).abs() <= SNAP {
            f64::from(normal)
        } else {
            f64::from(volume.round())
        }
    }

    /// The notch drawn over the knob while it covers the gap, so that the mark of 100 % stays visible. The knob is
    /// at `knob_x` on `track`, in the same coordinates, with this radius.
    pub fn notch(&self, track: Rect, knob_x: f32, radius: f32) -> Option<Rect> {
        let (normal_end, boost_start) = self.parts?;
        let from = track.x + track.w * normal_end;
        let to = track.x + track.w * boost_start;
        let (_, center) = track.center();
        (to > from && knob_x + radius > from && knob_x - radius < to)
            .then(|| Rect::new(from, center - radius, to - from, radius * 2.0))
    }
}

/// What the slider beside the speaker does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeStep {
    /// Nothing.
    Keep,
    /// Start to open.
    Open,
    /// It was about to open and has no width yet: forget it.
    Cancel,
    /// Close after a moment ([`VolumeOpening::closes`] when it is over).
    CloseLater,
    CloseNow,
}

/// What keeps the slider beside the speaker open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VolumeOpening {
    /// The pointer or the keyboard is on it.
    pub wanted: bool,
    /// They left, and the moment before it closes runs.
    pub closing: bool,
}

impl VolumeOpening {
    /// Follows the pointer and the keyboard: `wanted` while one of them is on the speaker or the slider, `open`
    /// how far the slider has opened, 0 to 1.
    pub fn follow(&mut self, wanted: bool, controls_visible: bool, open: f32) -> VolumeStep {
        let before = *self;
        let pending = before.wanted || before.closing;
        let (after, step) = if wanted {
            let step = if before.wanted {
                VolumeStep::Keep
            } else {
                VolumeStep::Open
            };
            (
                Self {
                    wanted: true,
                    closing: false,
                },
                step,
            )
        } else if open <= 0.0 {
            let step = if pending {
                VolumeStep::Cancel
            } else {
                VolumeStep::Keep
            };
            (Self::default(), step)
        } else if !controls_visible {
            let step = if pending {
                VolumeStep::CloseNow
            } else {
                VolumeStep::Keep
            };
            (Self::default(), step)
        } else {
            let step = if before.wanted {
                VolumeStep::CloseLater
            } else {
                VolumeStep::Keep
            };
            (
                Self {
                    wanted: false,
                    closing: pending,
                },
                step,
            )
        };
        *self = after;
        step
    }

    /// The moment before it closes is over. Returns whether the slider closes now.
    pub fn closes(&mut self) -> bool {
        self.closing = false;
        !self.wanted
    }

    /// The slider is open or about to be: the controls do not hide under it.
    pub fn is_open(&self, open: f32) -> bool {
        open > 0.0 || self.wanted || self.closing
    }
}

#[cfg(test)]
mod tests;
