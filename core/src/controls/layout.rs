//! Where the controls of the bottom bar go: one row, whatever the bar.
//!
//! Left to right: previous, play / pause, next, the speaker with the slider that opens beside it, the elapsed
//! time, the seek bar with the room that is left, the total time, and the buttons of the right end. A picture
//! has no speaker, and its times and seek bar only while it is an animation with a length; a 3D model has neither.
//! When the bar gets
//! narrow the optional controls go one group after the other ([`leaving_order`]).
//!
//! The rectangles are local to the bar, in device-independent pixels, and not rounded: each app rounds in its
//! own pixels.

use super::WidgetId::{self, *};
use super::{BarMode, Rect};
use crate::theme::*;

/// A bar that misses its width by a rounding error still fits.
const ROUNDING: f32 = 0.01;
/// How far the pointer area of a slider reaches past each end of its track, for the knob.
const SLIDER_HIT_X: f32 = 6.0;

/// What the row depends on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutParams {
    /// The room for the bar.
    pub width: f32,
    pub mode: BarMode,
    /// The Picture-in-Picture button may be shown.
    pub pip_allowed: bool,
    /// The cast button may be shown.
    pub cast: bool,
    /// The compact bar: the transcript button may be shown.
    pub transcript: bool,
    /// Pictures: the motion button may be shown.
    pub motion: bool,
    /// Pictures: play / pause is shown.
    pub play_pause: bool,
    /// Pictures: the times and the seek bar are shown.
    pub timeline: bool,
    /// How far the volume slider has opened, 0 to 1.
    pub volume_open: f32,
    /// The widths of the two times, padding included ([`super::widest_times`]).
    pub elapsed_w: f32,
    pub total_w: f32,
}

impl Default for LayoutParams {
    fn default() -> Self {
        Self {
            width: BAR_MAX_W,
            mode: BarMode::Timeline,
            pip_allowed: true,
            cast: false,
            transcript: false,
            motion: false,
            play_pause: true,
            timeline: true,
            volume_open: 0.0,
            elapsed_w: 48.0,
            total_w: 56.0,
        }
    }
}

/// The controls a bar shows and where they are.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BarLayout {
    /// The width of the bar: all of its room, but a picture without a timeline and a 3D model get what their
    /// buttons need.
    pub width: f32,
    /// Left to right. A slider has the rectangle of its track.
    pub controls: Vec<(WidgetId, Rect)>,
}

/// The sizes of a row.
struct Metrics {
    pad: f32,
    button: f32,
    play: f32,
    group_gap: f32,
    volume: f32,
}

impl Metrics {
    fn of(mode: BarMode) -> Self {
        match mode {
            BarMode::Compact => Self {
                pad: AUDIO_BAR_PAD,
                button: AUDIO_BUTTON_SIZE,
                play: AUDIO_PLAY_SIZE,
                group_gap: AUDIO_GROUP_GAP,
                volume: AUDIO_VOLUME_W,
            },
            _ => Self {
                pad: BAR_PAD,
                button: BUTTON_SIZE,
                play: PLAY_SIZE,
                group_gap: BAR_GROUP_GAP,
                volume: BAR_VOLUME_W,
            },
        }
    }

    /// The space between two neighbours, or between the edge of the bar (`None`) and a control.
    fn gap(&self, left: Option<WidgetId>, right: Option<WidgetId>) -> f32 {
        let transport = |id| matches!(id, Previous | PlayPause | Next);
        match (left, right) {
            // The knob at either end of its track touches nothing.
            (Some(Seek), _) | (_, Some(Seek)) => self.pad + BAR_KNOB_HOVER_R,
            (None, _) | (_, None) => self.pad,
            (Some(Mute), Some(Volume)) => BAR_VOLUME_GAP,
            (_, Some(Mute | Elapsed)) | (Some(Total), _) => self.group_gap,
            (Some(a), Some(b)) if transport(a) && !transport(b) => self.group_gap,
            _ => BAR_BUTTON_GAP,
        }
    }
}

/// A row with a set of controls.
struct RowOf<'a> {
    metrics: &'a Metrics,
    elapsed_w: f32,
    total_w: f32,
    volume_w: f32,
}

impl RowOf<'_> {
    /// The width of `id`; the seek bar counts for the least it may get.
    fn width(&self, id: WidgetId) -> f32 {
        match id {
            PlayPause => self.metrics.play,
            Volume => self.volume_w,
            Elapsed => self.elapsed_w,
            Total => self.total_w,
            Seek => SEEK_MIN_W,
            _ => self.metrics.button,
        }
    }

    /// The width a bar with `shown` needs.
    fn needed(&self, shown: &[WidgetId]) -> f32 {
        let mut left = None;
        let mut width = 0.0;
        for &id in shown {
            // A closed slider takes no room at all.
            if id == Volume && self.volume_w <= 0.0 {
                continue;
            }
            width += self.metrics.gap(left, Some(id)) + self.width(id);
            left = Some(id);
        }
        width + self.metrics.gap(left, None)
    }
}

/// Everything the bar may show, left to right.
fn wanted(p: &LayoutParams) -> Vec<WidgetId> {
    let all: &[(WidgetId, bool)] = match p.mode {
        BarMode::Timeline => &[
            (Previous, true),
            (PlayPause, true),
            (Next, true),
            (Mute, true),
            (Volume, true),
            (Elapsed, true),
            (Seek, true),
            (Total, true),
            (Subtitles, true),
            (Settings, true),
            (Pip, p.pip_allowed),
            (Cast, p.cast),
            (Fullscreen, true),
        ],
        BarMode::Compact => &[
            (Previous, true),
            (PlayPause, true),
            (Next, true),
            (Mute, true),
            (Volume, true),
            (Elapsed, true),
            (Seek, true),
            (Total, true),
            (Transcript, p.transcript),
            (Cast, p.cast),
        ],
        BarMode::Picture => &[
            (Previous, true),
            (Next, true),
            (PlayPause, p.play_pause),
            (Elapsed, p.timeline),
            (Seek, p.timeline),
            (Total, p.timeline),
            (Zoom, true),
            (Rotate, true),
            (Edit, true),
            (Motion, p.motion),
            (Slideshow, true),
            (Info, true),
            (Settings, true),
            (Fullscreen, true),
        ],
        BarMode::Model => &[
            (Previous, true),
            (Next, true),
            (ResetView, true),
            (Turntable, true),
            (Wireframe, true),
            (Info, true),
            (Settings, true),
            (Fullscreen, true),
        ],
        BarMode::Pip => &[(Restore, true), (PlayPause, true), (Close, true)],
    };
    all.iter()
        .filter(|(_, on)| *on)
        .map(|(id, _)| *id)
        .collect()
}

/// The groups that leave a bar that is too narrow, first to last. What is in none of them always stays.
const fn leaving_order(mode: BarMode) -> &'static [&'static [WidgetId]] {
    match mode {
        BarMode::Timeline => &[&[Pip], &[Cast], &[Total], &[Previous, Next], &[Elapsed]],
        // The transcript button leaves last: nothing else on the bar closes its panel, and long
        // recordings, with their wide times, are what it is most for.
        BarMode::Compact => &[
            &[Cast],
            &[Total],
            &[Previous, Next],
            &[Elapsed],
            &[Mute, Volume],
            &[Transcript],
        ],
        BarMode::Picture => &[
            &[Total],
            &[Elapsed],
            &[Info],
            &[Motion],
            &[Edit],
            &[Rotate],
            &[Zoom],
            &[Previous, Next],
        ],
        BarMode::Model => &[
            &[Info],
            &[Wireframe],
            &[Turntable],
            &[ResetView],
            &[Settings],
            &[Previous, Next],
        ],
        BarMode::Pip => &[],
    }
}

/// Places the controls of a bar.
pub fn bar_layout(p: &LayoutParams) -> BarLayout {
    let center = p.mode.height() / 2.0;
    let boxed = |x: f32, w: f32, h: f32| Rect::new(x, center - h / 2.0, w, h);
    if p.mode == BarMode::Pip {
        // Restore and close at the ends, play / pause in the middle.
        return BarLayout {
            width: p.width,
            controls: vec![
                (Restore, boxed(PIP_BAR_PAD, BUTTON_SIZE, BUTTON_SIZE)),
                (
                    PlayPause,
                    boxed((p.width - PLAY_SIZE) / 2.0, PLAY_SIZE, PLAY_SIZE),
                ),
                (
                    Close,
                    boxed(
                        p.width - PIP_BAR_PAD - BUTTON_SIZE,
                        BUTTON_SIZE,
                        BUTTON_SIZE,
                    ),
                ),
            ],
        };
    }

    let metrics = Metrics::of(p.mode);
    let mut row = RowOf {
        metrics: &metrics,
        elapsed_w: p.elapsed_w.max(BAR_ELAPSED_MIN_W),
        total_w: p.total_w.max(BAR_TOTAL_MIN_W),
        // The room of the open slider is kept while it is closed, so opening it takes nothing away.
        volume_w: metrics.volume,
    };
    let mut shown = wanted(p);
    for group in leaving_order(p.mode) {
        if row.needed(&shown) <= p.width + ROUNDING {
            break;
        }
        // Mute gives way only to the transcript button: without one it stays.
        if group.contains(&Mute) && !shown.contains(&Transcript) {
            continue;
        }
        shown.retain(|id| !group.contains(id));
    }

    row.volume_w = 0.0;
    let closed = row.needed(&shown);
    let room = (p.width - closed - BAR_VOLUME_GAP).max(0.0);
    row.volume_w = (metrics.volume * p.volume_open.clamp(0.0, 1.0)).min(room);
    if row.volume_w <= 0.0 {
        shown.retain(|id| *id != Volume);
    }

    let width = if shown.contains(&Seek) {
        p.width
    } else {
        closed.min(p.width)
    };
    let height = |id: WidgetId| match id {
        Seek => SEEK_TRACK_H,
        Volume => VOLUME_TRACK_H,
        Elapsed | Total => TIME_BOX_H,
        _ => row.width(id),
    };
    let seek = shown.iter().position(|id| *id == Seek);
    let (before, after) = match seek {
        Some(i) => (&shown[..i], &shown[i + 1..]),
        None => (&shown[..], &[][..]),
    };
    let mut controls = Vec::with_capacity(shown.len());
    let mut x = 0.0;
    let mut left = None;
    for &id in before {
        x += metrics.gap(left, Some(id));
        let w = row.width(id);
        // A slider that has only just started to open pushes the others but is too short to be drawn.
        if id != Volume || w >= BAR_VOLUME_MIN_W {
            controls.push((id, boxed(x, w, height(id))));
        }
        x += w;
        left = Some(id);
    }
    if seek.is_some() {
        // The right end is placed from the edge: the seek bar gets what is between the two.
        let first = controls.len();
        let mut end = width;
        let mut right = None;
        for &id in after.iter().rev() {
            let w = row.width(id);
            end -= metrics.gap(Some(id), right) + w;
            controls.push((id, boxed(end, w, height(id))));
            right = Some(id);
        }
        let start = x + metrics.gap(left, Some(Seek));
        let w = (end - metrics.gap(Some(Seek), right) - start).max(0.0);
        controls.push((Seek, boxed(start, w, height(Seek))));
        controls[first..].reverse();
    }
    BarLayout { width, controls }
}

/// The area of a slider that takes the pointer: taller than its track, and longer for the knob at its ends.
pub fn slider_hit_rect(track: Rect) -> Rect {
    let (_, center) = track.center();
    Rect::new(
        track.x - SLIDER_HIT_X,
        center - SLIDER_HIT_H / 2.0,
        track.w + 2.0 * SLIDER_HIT_X,
        SLIDER_HIT_H,
    )
}

fn hit_rect(id: WidgetId, rect: Rect) -> Rect {
    if id.is_slider() {
        slider_hit_rect(rect)
    } else {
        rect
    }
}

impl BarLayout {
    /// Where `id` is, while it is shown.
    pub fn rect(&self, id: WidgetId) -> Option<Rect> {
        self.controls
            .iter()
            .find(|(shown, _)| *shown == id)
            .map(|(_, rect)| *rect)
    }

    /// The control that takes a click at the point (local to the bar), of the ones `usable` accepts. What is
    /// drawn under the point comes before the larger area of a slider beside it, also when it is not usable.
    pub fn hit(&self, x: f32, y: f32, usable: impl Fn(WidgetId) -> bool) -> Option<WidgetId> {
        if let Some((id, _)) = self.controls.iter().find(|(_, r)| r.contains(x, y)) {
            return usable(*id).then_some(*id);
        }
        self.control_near(x, y, usable)
    }

    /// The control at the point that is shown but off, of the ones `off` accepts: its tooltip says why.
    pub fn hit_disabled(&self, x: f32, y: f32, off: impl Fn(WidgetId) -> bool) -> Option<WidgetId> {
        self.control_near(x, y, off)
    }

    fn control_near(&self, x: f32, y: f32, takes: impl Fn(WidgetId) -> bool) -> Option<WidgetId> {
        self.controls
            .iter()
            .rev()
            .find(|(id, r)| takes(*id) && hit_rect(*id, *r).contains(x, y))
            .map(|(id, _)| *id)
    }

    /// The point is on the speaker, on the open slider or between them: the slider stays open.
    pub fn on_volume(&self, x: f32, y: f32) -> bool {
        let Some(speaker) = self.rect(Mute) else {
            return false;
        };
        if speaker.contains(x, y) {
            return true;
        }
        self.rect(Volume).is_some_and(|track| {
            let slider = slider_hit_rect(track);
            let between = Rect::new(
                speaker.right(),
                speaker.y.min(slider.y),
                (slider.right() - speaker.right()).max(0.0),
                speaker.h.max(slider.h),
            );
            slider.contains(x, y) || between.contains(x, y)
        })
    }

    /// The controls Tab visits, left to right, of the ones `usable` accepts.
    pub fn focus_order(&self, usable: impl Fn(WidgetId) -> bool) -> Vec<WidgetId> {
        self.controls
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| usable(*id))
            .collect()
    }

    /// The controls a screen reader lists, left to right. The volume slider is among them, after the speaker,
    /// also while it is closed.
    pub fn reading_order(&self) -> Vec<WidgetId> {
        let mut order: Vec<WidgetId> = self.controls.iter().map(|(id, _)| *id).collect();
        if !order.contains(&Volume)
            && let Some(speaker) = order.iter().position(|id| *id == Mute)
        {
            order.insert(speaker + 1, Volume);
        }
        order
    }
}

/// `id` when it is `usable`, or the nearest control that is, in `order` (the one before it on a tie): where the
/// keyboard goes when the control it was on leaves.
pub fn nearest_usable(
    order: &[WidgetId],
    id: WidgetId,
    usable: impl Fn(WidgetId) -> bool,
) -> Option<WidgetId> {
    if usable(id) {
        return Some(id);
    }
    let origin = order.iter().position(|other| *other == id)?;
    order
        .iter()
        .enumerate()
        .filter(|(_, other)| usable(**other))
        .min_by_key(|&(i, _)| (i.abs_diff(origin), i > origin))
        .map(|(_, other)| *other)
}

#[cfg(test)]
mod tests;
