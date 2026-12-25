//! The transcript panel under the compact audio player: the phrases of the file with their translation, the
//! playing one kept in view, and a footer with the state of the work and its buttons. [`footer`] says which parts
//! exist in each state and where they sit, [`rows`] holds the measured phrases, [`keys`] the focus.
//!
//! The list starts at the top of the panel and the footer is at its bottom. The panel never reads a clock: the
//! apps pass the time to [`TranscriptPanel::update`], [`TranscriptPanel::scroll_by`] and
//! [`TranscriptPanel::tick`]. Nor does it measure text: whatever can move the list or change its height takes
//! `measure(text, width)`, the height of wrapped text, and leaves the lines near the view measured.

use std::ops::Range;
use std::time::{Duration, Instant};

use super::clamp_scroll;
use crate::controls::Rect;
use crate::theme::AUDIO_PAD;
use crate::transcript::controller::{Controller, Status, Translation};
use crate::transcript::lines::Line;

mod footer;
mod keys;
mod rows;

pub use footer::{Label, Message, Notice};
pub use keys::{Outcome, PanelKey};

use footer::Footer;
use rows::Rows;

/// How long after the last scroll by hand the list follows the playing line again.
pub const RESUME_AFTER: Duration = Duration::from_secs(5);

/// The thumb of the scroll bar: how far from the right edge it starts, its width and its shortest length.
const THUMB_INSET: f32 = 10.0;
const THUMB_W: f32 = 3.0;
const THUMB_MIN_H: f32 = 12.0;
/// Where the playing line is put when it has to be brought into view: this share of the list is above it, so
/// that what comes next can be read.
const FOLLOW_AT: f32 = 0.25;
/// Sizes beyond this, and sizes that are no number, are not real ones.
const MAX_SIZE: f32 = 100_000.0;

/// The names of every text the panel asks for by itself, and of the ones an application puts on it: the words
/// for a failure, a cast and the spoken language, and what a screen reader is told when a run is done.
pub fn text_ids() -> &'static [&'static str] {
    &[
        "menu_speech_language",
        "speech_error_unavailable",
        "speech_language_auto",
        "statistics_copy",
        "transcript",
        "transcript_casting",
        "transcript_continue",
        "transcript_copied",
        "transcript_copy_failed",
        "transcript_done",
        "transcript_downloading",
        "transcript_empty",
        "transcript_failed",
        "transcript_no_speech",
        "transcript_not_local",
        "transcript_preparing",
        "transcript_retry",
        "transcript_same_language",
        "transcript_save",
        "transcript_save_failed",
        "transcript_saved",
        "transcript_start",
        "transcript_stop",
        "transcript_stop_translation",
        "transcript_stopped",
        "transcript_translate",
        "transcript_translating",
        "transcript_translation_done",
        "transcript_translation_failed",
        "transcript_translation_show",
        "transcript_unavailable",
        "transcript_working",
    ]
}

/// A part of the panel that takes the pointer or the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    /// The spoken language: the app opens its choices.
    Language,
    /// Transcribe, Continue or Try again.
    Start,
    Stop,
    Translate,
    StopTranslation,
    /// Shows or hides the translations.
    ShowTranslations,
    Copy,
    Save,
    Line(usize),
}

/// What the panel shows, as the controller has it at the moment.
pub struct View<'a> {
    pub status: Status,
    pub translation: Translation,
    /// Ordered by start.
    pub lines: &'a [Line],
    /// The line at the playback position.
    pub current: Option<usize>,
    /// The translations are to be shown.
    pub translations: bool,
    pub can_save: bool,
    /// Translate would do something now (`Controller::can_translate`).
    pub can_translate: bool,
    /// A transcription could start (`Controller::can_recognise`): the Language button is off when not.
    pub can_recognise: bool,
}

impl<'a> View<'a> {
    /// All that the panel shows, as `controller` has it: the one way for the apps to make a view.
    pub fn of(controller: &'a Controller) -> View<'a> {
        View {
            status: controller.status(),
            translation: controller.translation(),
            lines: controller.lines(),
            current: controller.current(),
            translations: controller.shows_translations(),
            can_save: controller.can_save(),
            can_translate: controller.can_translate(),
            can_recognise: controller.can_recognise(),
        }
    }
}

/// Whether the list goes after the playing line.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Following {
    On,
    /// Until this time; `None` until the next `update` or `tick` says what time it is.
    Paused(Option<Instant>),
}

/// What the list is being brought to show, to be done again once the rows around it are measured.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Pin {
    Start,
    End,
    /// The line with the keyboard, moved to as little as needed.
    Focus(usize),
    /// The playing line.
    Current,
}

/// The line that stays put through a change: its start time and how far under the top of the list it starts.
type Anchor = (f64, f32);

/// Where the playing line shows: its start, its place under the top of the list, its height and the list's.
type Place = (f64, f64, f32, f32);

pub struct TranscriptPanel {
    pub width: f32,
    pub height: f32,
    pub focus: Part,
    pub focus_visible: bool,
    pub hot: Option<Part>,
    pub pressed: Option<Part>,
    rows: Rows,
    footer: Footer,
    /// The notice that shows, and until when.
    notice: Option<(Notice, Instant)>,
    current: Option<usize>,
    following: Following,
    /// In the coordinates of the rows as they are, measured or estimated.
    scroll: f32,
}

fn size(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, MAX_SIZE)
    } else {
        0.0
    }
}

impl TranscriptPanel {
    pub fn new(width: f32, height: f32) -> TranscriptPanel {
        let width = size(width);
        TranscriptPanel {
            width,
            height: size(height),
            focus: Part::Line(0),
            focus_visible: false,
            hot: None,
            pressed: None,
            rows: Rows::new(width),
            footer: Footer::default(),
            notice: None,
            current: None,
            following: Following::On,
            scroll: 0.0,
        }
    }

    /// Takes what there is to show. `measure(text, width)` gives the height of wrapped text; it is asked only
    /// for the lines near the view, and once for each text while the width stays the same.
    pub fn update(
        &mut self,
        view: View<'_>,
        now: Instant,
        measure: &mut dyn FnMut(&str, f32) -> f32,
    ) {
        let resumed = self.advance(now);
        let before = self.place();
        self.expire(now);
        let was = self.footer.rect(self.focus);
        let current = view.current.filter(|i| *i < view.lines.len());
        let first_change = self.rows.first_change(view.lines, view.translations);
        // At the top with nothing playing yet, lines added before the first stay in sight.
        let keep = self.following != Following::On || current.is_some();
        let anchor = first_change.filter(|_| keep).and_then(|_| self.anchor());
        if let Some(from) = first_change {
            self.follow_lines(view.lines, from);
            self.rows.replace(view.lines, view.translations, from);
        }
        self.current = current;
        let footer = Footer::new(&view);
        // A failure that has just happened must be said: no notice stays over it.
        if footer.new_failure_since(&self.footer) {
            self.notice = None;
        }
        self.footer = footer;
        self.footer
            .set_notice(self.notice.map(|(notice, _)| notice));
        self.footer.lay_out(self.width, self.height);
        self.restore(anchor);
        self.mend_focus(was);
        self.settle_and_follow(before.filter(|_| !resumed), anchor, measure);
    }

    /// The panel changed size.
    pub fn set_size(&mut self, width: f32, height: f32, measure: &mut dyn FnMut(&str, f32) -> f32) {
        let (width, height) = (size(width), size(height));
        if width == self.width && height == self.height {
            return;
        }
        let before = self.place();
        let anchor = self.anchor();
        let was = self.footer.rect(self.focus);
        self.width = width;
        self.height = height;
        self.rows.set_width(width);
        self.footer.lay_out(width, height);
        self.restore(anchor);
        self.mend_focus(was);
        self.settle_and_follow(before, anchor, measure);
    }

    /// The fonts or the scale changed: heights are measured again.
    pub fn forget_heights(&mut self, measure: &mut dyn FnMut(&str, f32) -> f32) {
        let before = self.place();
        let anchor = self.anchor();
        self.rows.forget();
        self.settle_and_follow(before, anchor, measure);
    }

    /// The area in which the lines scroll; without lines, the area of the message.
    pub fn list_rect(&self) -> Rect {
        let width = (self.width - 2.0 * AUDIO_PAD).max(0.0);
        Rect::new(AUDIO_PAD, 0.0, width, self.footer.top(self.height))
    }

    /// The number of lines.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.len() == 0
    }

    /// The phrase of a row, for drawing and for the screen reader.
    pub fn line(&self, index: usize) -> Option<&Line> {
        self.rows.line(index)
    }

    /// The line at the playback position.
    pub fn current(&self) -> Option<usize> {
        self.current
    }

    pub fn translations_shown(&self) -> bool {
        self.rows.translations()
    }

    /// The lines that show, whole or in part.
    pub fn visible_lines(&self) -> Range<usize> {
        let height = self.list_rect().h;
        if height <= 0.0 {
            return 0..0;
        }
        let top = f64::from(self.scroll);
        self.rows.between(top, top + f64::from(height))
    }

    /// Where a whole line sits, also outside the list; empty for an index past the end.
    pub fn line_rect(&self, index: usize) -> Rect {
        if index >= self.rows.len() {
            return Rect::new(0.0, 0.0, 0.0, 0.0);
        }
        let list = self.list_rect();
        let y = (self.rows.top(index) - f64::from(self.scroll)) as f32;
        Rect::new(list.x, list.y + y, list.w, self.rows.height(index))
    }

    /// Where the time of a line goes.
    pub fn time_rect(&self, index: usize) -> Rect {
        let row = self.line_rect(index);
        rows::time_in(row)
    }

    /// Where the words of a line go.
    pub fn text_rect(&self, index: usize) -> Rect {
        let row = self.line_rect(index);
        self.rows.text_in(row, index)
    }

    /// Where the translation of a line goes; `None` when it shows none.
    pub fn translation_rect(&self, index: usize) -> Option<Rect> {
        let row = self.line_rect(index);
        self.rows.translation_in(row, index)
    }

    /// The part of a line that shows in the list.
    fn visible_line_rect(&self, index: usize) -> Option<Rect> {
        let list = self.list_rect();
        let row = self.line_rect(index);
        let top = row.y.max(list.y);
        let bottom = row.bottom().min(list.bottom());
        (index < self.rows.len() && bottom > top)
            .then(|| Rect::new(row.x, top, row.w, bottom - top))
    }

    /// Where a part shows: `None` when it does not exist in this state, or is a line out of sight.
    pub fn part_rect(&self, part: Part) -> Option<Rect> {
        match part {
            Part::Line(index) => self.visible_line_rect(index),
            _ => self.footer.rect(part),
        }
    }

    /// False for a part that shows but cannot be used now, and for one that does not exist.
    pub fn enabled(&self, part: Part) -> bool {
        match part {
            Part::Line(index) => index < self.rows.len(),
            _ => self.footer.enabled(part),
        }
    }

    /// The buttons that exist, in reading order: they come after the lines.
    pub fn buttons(&self) -> impl Iterator<Item = Part> + '_ {
        self.footer.parts()
    }

    /// The id of the words on a button; `None` for a line and for a part that does not exist.
    pub fn label(&self, part: Part) -> Option<Label> {
        self.footer.label(part)
    }

    /// What the panel says about its state and where: over the list while there are no lines, else at the
    /// left of the first row of the footer.
    pub fn message(&self) -> Option<(Message, Rect)> {
        let message = self.footer.message()?;
        let rect = if self.is_empty() {
            self.list_rect()
        } else {
            self.footer.message_rect()?
        };
        Some((message, rect))
    }

    /// The lines the accessibility tree describes: the visible ones with `margin` on each side, the playing
    /// one and the one with the keyboard focus.
    pub fn described_lines(&self, margin: usize) -> Vec<usize> {
        let visible = self.visible_lines();
        let len = self.rows.len();
        let from = visible.start.saturating_sub(margin);
        let to = visible.end.saturating_add(margin).min(len);
        let mut lines: Vec<usize> = (from..to).collect();
        let focused = match self.focus {
            Part::Line(i) if self.focus_visible => Some(i),
            _ => None,
        };
        for extra in [self.current, focused].into_iter().flatten() {
            if extra < len && !lines.contains(&extra) {
                lines.push(extra);
            }
        }
        lines.sort_unstable();
        lines
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Part> {
        if let Some(part) = self.footer.hit(x, y) {
            return Some(part);
        }
        let list = self.list_rect();
        if !list.contains(x, y) {
            return None;
        }
        let at = f64::from(y - list.y) + f64::from(self.scroll);
        self.rows.at(at).map(Part::Line)
    }

    pub fn scroll(&self) -> f32 {
        self.scroll
    }

    pub fn max_scroll(&self) -> f32 {
        (self.rows.total() - f64::from(self.list_rect().h)).max(0.0) as f32
    }

    /// Shows what Copy or Save came to in the place of the message, until [`Self::tick`] finds its time over.
    /// A newer one replaces it.
    pub fn show_notice(
        &mut self,
        notice: Notice,
        now: Instant,
        measure: &mut dyn FnMut(&str, f32) -> f32,
    ) {
        let before = self.place();
        let anchor = self.anchor();
        let until = now.checked_add(notice.hold()).unwrap_or(now);
        self.set_notice(Some((notice, until)));
        self.restore(anchor);
        self.settle_and_follow(before, anchor, measure);
    }

    /// Another file is open: nothing of the one before stays. [`Self::update`] gives the new one.
    pub fn new_file(&mut self) {
        *self = TranscriptPanel::new(self.width, self.height);
    }

    fn set_notice(&mut self, notice: Option<(Notice, Instant)>) {
        let was = self.footer.rect(self.focus);
        self.notice = notice;
        self.footer.set_notice(notice.map(|(notice, _)| notice));
        self.footer.lay_out(self.width, self.height);
        self.mend_focus(was);
    }

    /// True when a notice was over and is gone.
    fn expire(&mut self, now: Instant) -> bool {
        let over = self.notice.is_some_and(|(_, until)| now >= until);
        if over {
            self.set_notice(None);
        }
        over
    }

    #[cfg(test)]
    fn touched(&self) -> usize {
        self.rows.touched
    }

    /// The thumb of the scroll bar, when the lines do not fit. It goes by the lines, not by their heights: where
    /// it starts is the share of lines above the view, so estimates that are refined never move it against a
    /// scroll.
    pub fn thumb(&self) -> Option<Rect> {
        let list = self.list_rect();
        if list.h <= 0.0 || self.max_scroll() <= 0.0 {
            return None;
        }
        let top = f64::from(self.scroll);
        let above = self.rows.rows_above(top);
        let through = self.rows.rows_above(top + f64::from(list.h));
        let len = self.rows.len() as f64;
        let h = (f64::from(list.h) * (through - above) / len) as f32;
        let h = h.clamp(THUMB_MIN_H.min(list.h), list.h);
        let beside = above + (len - through).max(0.0);
        let share = if beside > 0.0 { above / beside } else { 0.0 };
        let y = list.y + (list.h - h) * share as f32;
        Some(Rect::new(self.width - THUMB_INSET, y, THUMB_W, h))
    }

    /// The wheel or the touchpad: the list stops following for [`RESUME_AFTER`].
    pub fn scroll_by(
        &mut self,
        delta: f32,
        now: Instant,
        measure: &mut dyn FnMut(&str, f32) -> f32,
    ) {
        let max = self.max_scroll();
        if !delta.is_finite() || max <= 0.0 {
            return;
        }
        self.scroll = clamp_scroll(self.scroll, delta, max);
        // An end that is reached stays reached when the rows there turn out taller.
        let pin = if delta > 0.0 && self.scroll >= max {
            Some(Pin::End)
        } else if delta < 0.0 && self.scroll <= 0.0 {
            Some(Pin::Start)
        } else {
            None
        };
        self.following = Following::Paused(Some(resume_time(now)));
        self.settle(pin, None, measure);
    }

    /// True while a scroll by hand, or the keys, keep the list from following.
    pub fn paused(&self) -> bool {
        self.following != Following::On
    }

    /// True while something waits for the time to pass, a pause or a notice: keep calling [`Self::tick`].
    pub fn needs_tick(&self) -> bool {
        self.paused() || self.notice.is_some()
    }

    /// When [`Self::tick`] has something to do; `None` when nothing waits, and when the keys moved the list
    /// and the pause has no time yet: tick soon.
    pub fn next_tick(&self) -> Option<Instant> {
        let notice = self.notice.map(|(_, until)| until);
        match self.following {
            Following::On => notice,
            Following::Paused(None) => None,
            Following::Paused(Some(at)) => Some(notice.map_or(at, |until| until.min(at))),
        }
    }

    /// True when following resumed or a notice went: draw again.
    pub fn tick(&mut self, now: Instant, measure: &mut dyn FnMut(&str, f32) -> f32) -> bool {
        let before = self.place();
        let anchor = self.anchor();
        let resumed = self.advance(now);
        let expired = self.expire(now);
        // A list that grew back has less to scroll.
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
        if resumed {
            self.reveal_current();
            self.settle(Some(Pin::Current), None, measure);
        } else if expired {
            self.restore(anchor);
            self.settle_and_follow(before, anchor, measure);
        }
        resumed || expired
    }

    /// Ends a pause that is over, or dates one that began without a time.
    fn advance(&mut self, now: Instant) -> bool {
        match self.following {
            Following::Paused(None) => {
                self.following = Following::Paused(Some(resume_time(now)));
                false
            }
            Following::Paused(Some(at)) if now >= at => {
                self.following = Following::On;
                true
            }
            _ => false,
        }
    }

    fn place(&self) -> Option<Place> {
        let index = self.current?;
        let line = self.rows.line(index)?;
        Some((
            line.start,
            self.rows.top(index) - f64::from(self.scroll),
            self.rows.height(index),
            self.list_rect().h,
        ))
    }

    /// Measures the lines now in view, and only then brings the playing line into view if it, or its place,
    /// changed since `before`: an estimated height must not decide that it does not fit.
    fn settle_and_follow(
        &mut self,
        before: Option<Place>,
        anchor: Option<Anchor>,
        measure: &mut dyn FnMut(&str, f32) -> f32,
    ) {
        self.settle(None, anchor, measure);
        if self.following == Following::On && (before.is_none() || self.place() != before) {
            self.reveal_current();
            self.settle(Some(Pin::Current), None, measure);
        }
    }

    fn reveal_current(&mut self) {
        let Some(index) = self.current.filter(|i| *i < self.rows.len()) else {
            return;
        };
        let view = self.list_rect().h;
        let top = self.rows.top(index) as f32;
        let height = self.rows.height(index);
        if top >= self.scroll && top + height <= self.scroll + view {
            return;
        }
        let above = (view * FOLLOW_AT).min((view - height).max(0.0));
        self.scroll = (top - above).clamp(0.0, self.max_scroll());
    }

    /// The line that is to stay put: the playing one while it is followed and shows, else the first that
    /// shows.
    fn anchor(&self) -> Option<Anchor> {
        let index = self.anchor_row()?;
        let y = (self.rows.top(index) - f64::from(self.scroll)) as f32;
        Some((self.rows.line(index)?.start, y))
    }

    fn anchor_row(&self) -> Option<usize> {
        let playing = self
            .current
            .filter(|i| self.following == Following::On && self.visible_lines().contains(i));
        playing.or_else(|| self.rows.at(f64::from(self.scroll)))
    }

    fn restore(&mut self, anchor: Option<Anchor>) {
        if let Some((start, y)) = anchor
            && let Some(index) = rows::starting_near(self.rows.lines(), start)
        {
            // The row may have shrunk: the list stays inside it.
            let y = rows::inside(y, self.rows.height(index));
            self.scroll = (self.rows.top(index) - f64::from(y)) as f32;
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    /// Measures around the view, keeping in place what `pin` asks to be in sight, else `anchor`, else the line
    /// the list is at.
    fn settle(
        &mut self,
        pin: Option<Pin>,
        anchor: Option<Anchor>,
        measure: &mut dyn FnMut(&str, f32) -> f32,
    ) {
        let len = self.rows.len();
        let Some(last) = len.checked_sub(1) else {
            return;
        };
        let view = self.list_rect().h;
        let under_top =
            |panel: &Self, index: usize| (panel.rows.top(index) - f64::from(panel.scroll)) as f32;
        let pinned = match pin {
            Some(Pin::Start) => Some((0, 0.0)),
            Some(Pin::End) => Some((last, view - self.rows.height(last))),
            Some(Pin::Focus(index)) => Some((index.min(last), under_top(self, index.min(last)))),
            Some(Pin::Current) => self
                .current
                .filter(|i| *i < len)
                .map(|i| (i, under_top(self, i))),
            None => anchor.and_then(|(start, y)| {
                rows::starting_near(self.rows.lines(), start).map(|i| (i, y))
            }),
        };
        let mut at = pinned.or_else(|| self.anchor_row().map(|i| (i, under_top(self, i))));
        // A second turn only when an end of the list moved the view over rows not measured yet.
        while let Some((index, y)) = at {
            let (y, measured) = self.rows.cover(index, y, view, measure);
            self.scroll =
                ((self.rows.top(index) - f64::from(y)) as f32).clamp(0.0, self.max_scroll());
            match pin {
                Some(Pin::Start) => self.scroll = 0.0,
                Some(Pin::End) => self.scroll = self.max_scroll(),
                Some(Pin::Focus(line)) => self.show_line(line.min(last)),
                Some(Pin::Current) => self.reveal_current(),
                None => {}
            }
            at = self
                .anchor_row()
                .filter(|_| measured)
                .map(|i| (i, under_top(self, i)));
        }
    }

    /// The least movement that shows the line, its top before its end.
    fn show_line(&mut self, index: usize) {
        let top = self.rows.top(index) as f32;
        let first = (top + self.rows.height(index) - self.list_rect().h).min(top);
        self.scroll = self.scroll.clamp(first, top).clamp(0.0, self.max_scroll());
    }
}

fn resume_time(now: Instant) -> Instant {
    now.checked_add(RESUME_AFTER).unwrap_or(now)
}

#[cfg(test)]
mod tests;
