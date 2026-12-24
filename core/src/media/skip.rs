//! The "skip intro" behaviour for one file: when to offer the skip, when to do it by itself, and
//! how to undo it. Pure state; the app owns the clock and carries out the seeks.

use super::chapters::{ChapterKind, SkipSegment};
use crate::settings::SkipMode;

/// How long a range must have been playing before `Auto` mode skips it.
pub const AUTO_DELAY_MS: u64 = 3_000;

/// How long after an automatic skip the undo stays available.
pub const UNDO_WINDOW_MS: u64 = 8_000;

/// A range is entered a little before its start and left a little before its end, so a seek to
/// the exact chapter boundary still counts.
const EDGE: f64 = 0.5;

/// What the skip prompt of the window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SkipShown {
    #[default]
    Hidden,
    /// The button for a chapter of this kind.
    Offer(ChapterKind),
    /// The message and the undo button after an automatic skip.
    Undo(ChapterKind),
}

/// What the interface shows right now.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SkipView {
    /// The range to offer a skip button for.
    pub offer: Option<SkipSegment>,
    /// Automatic skip pending: milliseconds left before it happens.
    pub auto_in_ms: Option<u64>,
    /// An automatic skip just happened: the position the undo returns to.
    pub undo_to: Option<f64>,
    /// Seek here now: an automatic skip is due.
    pub seek_to: Option<f64>,
}

#[derive(Debug, Clone, Copy)]
struct Undo {
    to: f64,
    until_ms: u64,
}

#[derive(Debug, Clone, Default)]
pub struct SkipTracker {
    segments: Vec<SkipSegment>,
    mode: SkipMode,
    /// The range the position is in, and the clock reading when it entered.
    active: Option<(usize, u64)>,
    /// Ranges already skipped or undone: offered again only by hand (the button, never `Auto`).
    done: Vec<usize>,
    /// Ranges whose automatic skip was undone: the button is shown, nothing happens by itself.
    ask_only: Vec<usize>,
    undo: Option<Undo>,
    /// Playback is paused: the automatic skip does not wait.
    paused: bool,
    last_now: Option<u64>,
}

impl SkipTracker {
    pub fn new(segments: Vec<SkipSegment>, mode: SkipMode) -> Self {
        Self {
            segments,
            mode,
            ..Self::default()
        }
    }

    pub fn set_mode(&mut self, mode: SkipMode) {
        self.mode = mode;
    }

    pub fn mode(&self) -> SkipMode {
        self.mode
    }

    /// While paused the automatic skip waits: the time does not count towards its delay.
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// The prompts are not on screen: the time up to `now_ms` does not count towards the delay.
    pub fn hold(&mut self, now_ms: u64) {
        self.tick_clock(now_ms, true);
    }

    fn tick_clock(&mut self, now_ms: u64, hold: bool) {
        let last = self.last_now.replace(now_ms);
        if hold && let (Some(last), Some((i, at))) = (last, self.active) {
            self.active = Some((i, at + now_ms.saturating_sub(last)));
        }
    }

    /// Adds a range found later (an intro recognised by its sound). Ranges that overlap one the
    /// tracker already has are ignored, so chapters win.
    pub fn add_segment(&mut self, segment: SkipSegment) -> bool {
        if self
            .segments
            .iter()
            .any(|s| s.start < segment.end && segment.start < s.end)
        {
            return false;
        }
        self.segments.push(segment);
        true
    }

    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    pub fn segments(&self) -> &[SkipSegment] {
        &self.segments
    }

    fn index_at(&self, position: f64) -> Option<usize> {
        self.segments
            .iter()
            .position(|s| position >= s.start - EDGE && position < s.end - EDGE)
    }

    /// The range `position` is in, whatever the mode.
    pub fn segment_at(&self, position: f64) -> Option<SkipSegment> {
        self.index_at(position).map(|i| self.segments[i])
    }

    /// Looks at the playback `position` (seconds) at clock reading `now_ms`.
    pub fn update(&mut self, position: f64, now_ms: u64) -> SkipView {
        let mut view = SkipView::default();
        self.tick_clock(now_ms, self.paused);
        if self.undo.is_some_and(|u| now_ms >= u.until_ms) {
            self.undo = None;
        }
        view.undo_to = self.undo.map(|u| u.to);
        let Some(i) = self.index_at(position) else {
            self.active = None;
            return view;
        };
        let entered = match self.active {
            Some((j, at)) if j == i => at,
            _ => {
                self.active = Some((i, now_ms));
                now_ms
            }
        };
        if self.mode == SkipMode::Never || self.done.contains(&i) {
            return view;
        }
        let segment = self.segments[i];
        if self.mode == SkipMode::Auto && !self.ask_only.contains(&i) {
            let waited = now_ms.saturating_sub(entered);
            if waited >= AUTO_DELAY_MS {
                self.done.push(i);
                self.undo = Some(Undo {
                    to: segment.start,
                    until_ms: now_ms + UNDO_WINDOW_MS,
                });
                view.seek_to = Some(segment.end);
                view.undo_to = Some(segment.start);
                return view;
            }
            view.auto_in_ms = Some(AUTO_DELAY_MS - waited);
        }
        view.offer = Some(segment);
        view
    }

    /// The user asks to skip the range at `position`. The seek target, or `None` when the
    /// position is not in one.
    pub fn skip(&mut self, position: f64) -> Option<f64> {
        let i = self.index_at(position)?;
        if !self.done.contains(&i) {
            self.done.push(i);
        }
        self.undo = None;
        Some(self.segments[i].end)
    }

    /// The user undoes an automatic skip. Where to seek back to, or `None` with nothing to undo.
    /// That range is then only offered, not skipped by itself.
    pub fn undo(&mut self) -> Option<f64> {
        let undo = self.undo.take()?;
        if let Some(i) = self.segments.iter().position(|s| s.start == undo.to) {
            self.done.retain(|d| *d != i);
            self.ask_only.push(i);
        }
        Some(undo.to)
    }
}

/// Whether the next-episode button owns this chapter instead of the skip button. It does for
/// credits and preview at the end of the video whenever it is shown or the countdown may run
/// (`autoplay_eligible`), including in the lead before it shows and across several credits chapters.
pub fn end_skip_yields_to_next(
    segment: SkipSegment,
    duration: f64,
    next_shown: bool,
    autoplay_eligible: bool,
) -> bool {
    if !segment.kind.is_end() {
        return false;
    }
    if next_shown {
        return true;
    }
    autoplay_eligible && duration.is_finite() && duration > 0.0 && segment.start >= duration / 2.0
}

/// The undo of an automatic skip of an end chapter gives way to the next-episode button.
pub fn undo_yields_to_next(kind: ChapterKind, next_shown: bool) -> bool {
    kind.is_end() && next_shown
}

#[cfg(test)]
mod tests;
