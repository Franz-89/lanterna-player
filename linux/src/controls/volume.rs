//! The volume slider: the two-part track (normal volume, then the amber boost to 130 %) with the
//! gap and the snap at 100 %, and when the slider opens or closes. Pure maths, no GTK; the same
//! numbers as windows/src/controls/bottom_bar.rs and scrub.rs.

use super::layout::Rect;
use crate::theme;
use lanterna_core::VOLUME_MAX;

/// The local volume slider's 100 % mark in its logical range.
pub const NORMAL_VOLUME: f32 = 100.0;
/// Where 100 % sits in the logical 0..130 range, 0..1.
pub const NORMAL_FRACTION: f32 = NORMAL_VOLUME / VOLUME_MAX as f32;

/// How close, in percentage points, a drag has to come to 100 % to stay there.
const SNAP: f32 = 3.0;

/// The geometry of a local volume track: where the normal part ends and the boost part starts.
pub struct VolumeTrack {
    pub normal_end: f32,
    pub boost_start: f32,
}

impl VolumeTrack {
    /// For a track `width` wide; the gap shrinks with it while the slider is still opening.
    pub fn new(width: f32) -> Self {
        let gap = (theme::CHAPTER_GAP / width.max(theme::CHAPTER_GAP)).min(0.25);
        let normal_end = (1.0 - gap) * NORMAL_FRACTION;
        Self {
            normal_end,
            boost_start: normal_end + gap,
        }
    }

    /// Where the knob sits, 0..1 along the track, for a logical value 0..1 of the 0..130 range.
    pub fn knob(&self, value: f32) -> f32 {
        if value < NORMAL_FRACTION {
            self.normal_end * value / NORMAL_FRACTION
        } else if value > NORMAL_FRACTION {
            self.boost_start
                + (1.0 - self.boost_start) * (value - NORMAL_FRACTION) / (1.0 - NORMAL_FRACTION)
        } else {
            (self.normal_end + self.boost_start) / 2.0
        }
    }

    /// The volume, in percent, for a pointer at `fraction` (0..1) along the track. The gap is 100;
    /// while `dragging` the knob also stays at 100 within 3 points of it.
    pub fn volume(&self, fraction: f32, dragging: bool) -> f64 {
        let v = if fraction < self.normal_end {
            NORMAL_VOLUME * (fraction / self.normal_end)
        } else if fraction > self.boost_start {
            NORMAL_VOLUME
                + (VOLUME_MAX as f32 - NORMAL_VOLUME)
                    * ((fraction - self.boost_start) / (1.0 - self.boost_start))
        } else {
            NORMAL_VOLUME
        };
        if dragging && (v - NORMAL_VOLUME).abs() <= SNAP {
            f64::from(NORMAL_VOLUME)
        } else {
            f64::from(v.round())
        }
    }

    /// The notch across the knob when it overlaps the gap at 100 %, so the boundary of the boost
    /// stays visible; it never changes what the pointer hits.
    pub fn split_notch(&self, track: Rect, played_x: f32, cy: f32, knob_r: f32) -> Option<Rect> {
        let gap_x0 = track.x + track.w * self.normal_end;
        let gap_x1 = track.x + track.w * self.boost_start;
        (gap_x1 > gap_x0 && played_x + knob_r > gap_x0 && played_x - knob_r < gap_x1).then_some(
            Rect::new(gap_x0, cy - knob_r, gap_x1 - gap_x0, knob_r * 2.0),
        )
    }
}

/// What the slider has to do next to follow the pointer or the keyboard focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeExpandStep {
    None,
    StartExpand,
    CancelPendingExpand,
    ArmCollapseTimer,
    CollapseNow,
}

/// Whether the slider wants to be open, and whether its closing delay is running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VolumeExpandState {
    pub expand_wanted: bool,
    pub collapse_armed: bool,
}

/// The slider counts as open (so the bar does not hide) while it is, or is about to be, shown.
pub fn is_volume_expanded(expand_t: f32, expand_wanted: bool, collapse_armed: bool) -> bool {
    expand_t > 0.0 || expand_wanted || collapse_armed
}

/// The next state and step: `wanted` is true while the pointer or focus is on the speaker or the
/// slider, `expand_t` how far open it is now.
pub fn decide_volume_expand(
    state: VolumeExpandState,
    wanted: bool,
    controls_visible: bool,
    expand_t: f32,
) -> (VolumeExpandState, VolumeExpandStep) {
    let idle = VolumeExpandState::default();
    if wanted {
        let step = if state.expand_wanted {
            VolumeExpandStep::None
        } else {
            VolumeExpandStep::StartExpand
        };
        return (
            VolumeExpandState {
                expand_wanted: true,
                collapse_armed: false,
            },
            step,
        );
    }
    if expand_t <= 0.0 {
        let step = if state.expand_wanted || state.collapse_armed {
            VolumeExpandStep::CancelPendingExpand
        } else {
            VolumeExpandStep::None
        };
        return (idle, step);
    }
    if !controls_visible {
        let step = if state.expand_wanted || state.collapse_armed {
            VolumeExpandStep::CollapseNow
        } else {
            VolumeExpandStep::None
        };
        return (idle, step);
    }
    if state.expand_wanted && !state.collapse_armed {
        return (
            VolumeExpandState {
                expand_wanted: false,
                collapse_armed: true,
            },
            VolumeExpandStep::ArmCollapseTimer,
        );
    }
    (
        VolumeExpandState {
            expand_wanted: false,
            collapse_armed: state.collapse_armed,
        },
        VolumeExpandStep::None,
    )
}

#[cfg(test)]
mod tests;
