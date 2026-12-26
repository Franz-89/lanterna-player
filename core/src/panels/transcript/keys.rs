//! Clicks, keys and focus. The lines are one stop of Tab, before the buttons; the arrows, the page keys, Home
//! and End move among the lines, and moving there pauses the following as a scroll does.

use super::rows::starting_near;
use super::{Following, Part, Pin, TranscriptPanel};
use crate::controls::Rect;
use crate::panels::step_stop;
use crate::transcript::lines::Line;

/// Keys the panel reacts to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelKey {
    Line(isize),
    Page(isize),
    Home,
    End,
    Tab { backwards: bool },
    Activate,
    Escape,
}

/// What a click or a key asks of the app.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Outcome {
    None,
    /// Carry out a button.
    Do(Part),
    /// Play from this time, in seconds.
    Seek(f64),
    Close,
}

impl TranscriptPanel {
    /// A click on `part`: the focus follows it, without the ring. A click on a line also makes the list follow
    /// again, from the time the playback gets there.
    pub fn click(&mut self, part: Part) -> Outcome {
        if !self.enabled(part) {
            return Outcome::None;
        }
        self.focus = part;
        self.focus_visible = false;
        self.activate(part)
    }

    /// A press on `part` by a screen reader: what a click does, but the keys stay where they were.
    pub fn invoke(&mut self, part: Part) -> Outcome {
        let ring = self.focus_visible;
        let outcome = self.click(part);
        self.focus_visible = ring;
        outcome
    }

    fn activate(&mut self, part: Part) -> Outcome {
        match part {
            Part::Line(index) => match self.rows.line(index) {
                Some(line) => {
                    let start = line.start;
                    self.following = Following::On;
                    Outcome::Seek(start)
                }
                None => Outcome::None,
            },
            _ => Outcome::Do(part),
        }
    }

    /// A key. Space and Enter act only where the ring shows.
    pub fn key(&mut self, key: PanelKey, measure: &mut dyn FnMut(&str, f32) -> f32) -> Outcome {
        let last = self.len().checked_sub(1);
        let index = match key {
            PanelKey::Escape => return Outcome::Close,
            PanelKey::Activate => {
                return if self.focus_visible && self.enabled(self.focus) {
                    self.activate(self.focus)
                } else {
                    Outcome::None
                };
            }
            PanelKey::Tab { backwards } => {
                self.tab(backwards, measure);
                return Outcome::None;
            }
            PanelKey::Line(step) => self.selected().saturating_add_signed(step),
            PanelKey::Page(step) => self.paged(step),
            PanelKey::Home => 0,
            PanelKey::End => usize::MAX,
        };
        if let Some(last) = last {
            self.focus_part(Part::Line(index.min(last)), measure);
        }
        Outcome::None
    }

    /// Puts the keyboard focus on a part, shows the ring and brings a line into view. False when the part
    /// does not exist or cannot be used.
    pub fn focus_part(&mut self, part: Part, measure: &mut dyn FnMut(&str, f32) -> f32) -> bool {
        if !self.enabled(part) {
            return false;
        }
        self.focus = part;
        self.focus_visible = true;
        if let Part::Line(index) = part {
            self.reveal_focus(index, measure);
        }
        true
    }

    fn reveal_focus(&mut self, index: usize, measure: &mut dyn FnMut(&str, f32) -> f32) {
        let before = self.scroll;
        self.show_line(index);
        if before != self.scroll {
            self.following = Following::Paused(None);
        } else if self.current != Some(index) && self.max_scroll() > 0.0 {
            // The playing line must not take the list away from the one being read.
            self.following = Following::Paused(None);
        }
        self.settle(Some(Pin::Focus(index)), None, measure);
    }

    /// The line the keys start from: the focused one, else the playing one if it shows, else the first that
    /// shows.
    fn selected(&self) -> usize {
        if let Part::Line(index) = self.focus
            && self.focus_visible
        {
            return index;
        }
        let visible = self.visible_lines();
        match self.current {
            Some(current) if self.following == Following::On || visible.contains(&current) => {
                current
            }
            _ => visible.start,
        }
    }

    /// The line one list height away from the selected one, and at least one line away.
    fn paged(&self, pages: isize) -> usize {
        let from = self.selected();
        let Some(last) = self.len().checked_sub(1) else {
            return 0;
        };
        let target = self.rows.top(from) + pages as f64 * f64::from(self.list_rect().h);
        let index = self
            .rows
            .at(target.max(0.0))
            .unwrap_or(if pages < 0 { 0 } else { last });
        if index == from {
            from.saturating_add_signed(pages.signum())
        } else {
            index
        }
    }

    /// The stops of Tab: the lines as one, then the buttons that can be used.
    fn stops(&self) -> Vec<Part> {
        let line = (!self.is_empty()).then(|| Part::Line(self.selected()));
        line.into_iter()
            .chain(self.buttons().filter(|part| self.enabled(*part)))
            .collect()
    }

    /// Tab would go round: the focus, with its ring, is on the last stop, or on the first one going
    /// `backwards`. An application whose window has stops of its own takes the focus there instead.
    pub fn tab_leaves(&self, backwards: bool) -> bool {
        let stops = self.stops();
        let edge = if backwards {
            stops.first()
        } else {
            stops.last()
        };
        self.focus_visible && edge == Some(&self.focus)
    }

    fn tab(&mut self, backwards: bool, measure: &mut dyn FnMut(&str, f32) -> f32) {
        let stops = self.stops();
        let delta = if backwards { -1 } else { 1 };
        let next = if self.focus_visible && stops.contains(&self.focus) {
            step_stop(&stops, self.focus, delta)
        } else if backwards {
            stops.last().copied()
        } else {
            stops.first().copied()
        };
        if let Some(part) = next {
            self.focus_part(part, measure);
        }
    }

    /// Keeps the focus, the pointer and a press on the same lines when the lines from `from` on are replaced.
    pub(super) fn follow_lines(&mut self, lines: &[Line], from: usize) {
        let same = |index: usize| {
            index < from
                || self
                    .rows
                    .line(index)
                    .zip(lines.get(index))
                    .is_some_and(|(old, new)| old.start == new.start)
        };
        let gone = |part: Option<Part>| matches!(part, Some(Part::Line(i)) if !same(i));
        if gone(self.pressed) {
            self.pressed = None;
        }
        if gone(self.hot) {
            self.hot = None;
        }
        if let Part::Line(index) = self.focus
            && !same(index)
            && let Some(start) = self.rows.line(index).map(|line| line.start)
        {
            self.focus = Part::Line(starting_near(lines, start).unwrap_or(0));
        }
    }

    /// Moves the focus off a part that is gone or off: a button's goes to the one that takes its
    /// place, else to the button nearest to where it `was`; a line's to the line at its place.
    pub(super) fn mend_focus(&mut self, was: Option<Rect>) {
        if self.pressed.is_some_and(|part| !self.enabled(part)) {
            self.pressed = None;
        }
        if self.hot.is_some_and(|part| !self.enabled(part)) {
            self.hot = None;
        }
        if self.enabled(self.focus) {
            return;
        }
        let other = match self.focus {
            Part::Start => Some(Part::Stop),
            Part::Stop => Some(Part::Start),
            Part::Translate => Some(Part::StopTranslation),
            Part::StopTranslation => Some(Part::Translate),
            _ => None,
        };
        let next = match self.focus {
            Part::Line(index) => self
                .len()
                .checked_sub(1)
                .map(|last| Part::Line(index.min(last))),
            _ => other.filter(|part| self.enabled(*part)).or_else(|| {
                let was = was?;
                let away = |part: &Part| {
                    let r = self.footer.rect(*part).unwrap_or(was);
                    let dx = r.x + r.w / 2.0 - (was.x + was.w / 2.0);
                    let dy = r.y + r.h / 2.0 - (was.y + was.h / 2.0);
                    dx * dx + dy * dy
                };
                self.footer
                    .parts()
                    .filter(|part| self.enabled(*part))
                    .min_by(|a, b| away(a).total_cmp(&away(b)))
            }),
        };
        if let Some(part) = next.or_else(|| self.stops().first().copied()) {
            self.focus = part;
        }
    }
}
