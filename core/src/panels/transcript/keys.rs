//! Clicks, keys and focus. The lines are one stop of Tab, before the buttons; the arrows, the page keys, Home
//! and End move among the lines, and moving there pauses the following as a scroll does.

use super::rows::starting_near;
use super::{Following, Part, TranscriptPanel};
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
    pub fn key(&mut self, key: PanelKey) -> Outcome {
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
                self.tab(backwards);
                return Outcome::None;
            }
            PanelKey::Line(step) => self.selected().saturating_add_signed(step),
            PanelKey::Page(step) => self.paged(step),
            PanelKey::Home => 0,
            PanelKey::End => usize::MAX,
        };
        if let Some(last) = last {
            self.focus_part(Part::Line(index.min(last)));
        }
        Outcome::None
    }

    /// Puts the keyboard focus on a part, shows the ring and brings a line into view. False when the part
    /// does not exist or cannot be used.
    pub fn focus_part(&mut self, part: Part) -> bool {
        if !self.enabled(part) {
            return false;
        }
        self.focus = part;
        self.focus_visible = true;
        if let Part::Line(index) = part {
            self.reveal_focus(index);
        }
        true
    }

    /// The least movement that shows the line, its top before its end.
    fn reveal_focus(&mut self, index: usize) {
        let top = self.rows.top(index) as f32;
        let first = (top + self.rows.height(index) - self.list_rect().h).min(top);
        let scroll = self.scroll.clamp(first, top).clamp(0.0, self.max_scroll());
        if scroll != self.scroll {
            self.scroll = scroll;
            self.following = Following::Paused(None);
        } else if self.current != Some(index) && self.max_scroll() > 0.0 {
            // The playing line must not take the list away from the one being read.
            self.following = Following::Paused(None);
        }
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

    fn tab(&mut self, backwards: bool) {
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
            self.focus_part(part);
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

    /// Moves the focus off a part that is gone: to the button that took its place, else to the first stop.
    pub(super) fn mend_focus(&mut self) {
        if self.pressed.is_some_and(|part| !self.enabled(part)) {
            self.pressed = None;
        }
        if self.hot.is_some_and(|part| !self.enabled(part)) {
            self.hot = None;
        }
        if self.enabled(self.focus) {
            return;
        }
        const PLACES: [[Part; 3]; 2] = [
            [Part::Start, Part::Stop, Part::Language],
            [
                Part::Translate,
                Part::StopTranslation,
                Part::ShowTranslations,
            ],
        ];
        let successor = PLACES
            .iter()
            .find(|place| place.contains(&self.focus))
            .and_then(|place| place.iter().find(|part| self.enabled(**part)).copied());
        let line = match self.focus {
            Part::Line(index) => self
                .len()
                .checked_sub(1)
                .map(|last| Part::Line(index.min(last))),
            _ => None,
        };
        if let Some(part) = successor.or(line).or_else(|| self.stops().first().copied()) {
            self.focus = part;
        }
    }
}
