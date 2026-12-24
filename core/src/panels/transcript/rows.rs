//! The phrases of the panel with their heights. Measuring text is slow in the apps, so a row is measured only
//! when it comes near the view ([`Rows::cover`]); until then its height is estimated from the length of its
//! words. Measured heights are kept by text while the width stays the same, and the tops are cumulative, so
//! that what shows is found by binary search.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use crate::controls::Rect;
use crate::theme::{AUDIO_PAD, TIME_W};
use crate::transcript::lines::Line;

/// Space above and below the words of a row.
const ROW_PAD: f32 = 6.0;
/// Between a phrase and its translation.
const TRANSLATION_GAP: f32 = 2.0;
/// The height of one line of text: the shortest a text is, and the height of the time.
const MIN_TEXT_H: f32 = 18.0;
/// No phrase wraps to more than this.
const MAX_TEXT_H: f32 = 4000.0;
/// How wide a character is taken to be when a height is estimated; one of a wide script counts as two.
const ESTIMATED_CHAR_W: f32 = 6.5;
/// Rows are measured this far above and below the view, and never less than the height of the view: a
/// scroll of one page or less moves only among measured rows.
const MARGIN: f32 = 200.0;
/// Heights of texts that are gone are dropped once they are this many more than the others.
const SPARE_HEIGHTS: usize = 64;

#[derive(Clone, Copy)]
struct Heights {
    text: f32,
    translation: Option<f32>,
    /// Measured at the present width and fonts, not estimated.
    measured: bool,
}

impl Heights {
    fn row(self) -> f32 {
        let translation = self.translation.map_or(0.0, |h| TRANSLATION_GAP + h);
        2.0 * ROW_PAD + self.text + translation
    }
}

pub(super) struct Rows {
    lines: Vec<Line>,
    heights: Vec<Heights>,
    /// The top of each row in the scrolled content, and the height of all of them at the end.
    tops: Vec<f64>,
    translations: bool,
    /// The width of the words, and the heights measured at it.
    text_w: f32,
    measured: HashMap<String, f32>,
    /// The lines whose height was estimated or looked up again, since the start.
    #[cfg(test)]
    pub(super) touched: usize,
}

/// `y`, where a row `height` tall starts over the view, kept so that the view starts inside the row.
pub(super) fn inside(y: f32, height: f32) -> f32 {
    if y > -height {
        y
    } else {
        (1.0 - height).min(0.0)
    }
}

/// The line whose start is closest to `time`, the earlier of two as close. `lines` are ordered by start.
pub(super) fn starting_near(lines: &[Line], time: f64) -> Option<usize> {
    let after = lines.partition_point(|line| line.start <= time);
    let before = after.checked_sub(1);
    let distance = |i: usize| lines.get(i).map(|line| (line.start - time).abs());
    match (before, before.and_then(distance), distance(after)) {
        (Some(before), Some(to_before), Some(to_after)) if to_before <= to_after => Some(before),
        (_, _, Some(_)) => Some(after),
        (before, _, None) => before,
    }
}

fn text_width(panel_w: f32) -> f32 {
    (panel_w - 2.0 * AUDIO_PAD - TIME_W).max(0.0)
}

pub(super) fn time_in(row: Rect) -> Rect {
    Rect::new(row.x, row.y + ROW_PAD, TIME_W.min(row.w), MIN_TEXT_H)
}

/// The scripts whose characters are about as wide as they are tall.
fn is_wide(c: char) -> bool {
    matches!(
        u32::from(c),
        0x1100..=0x115F
            | 0x2E80..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x20000..=0x3FFFD
    )
}

fn estimate(text: &str, width: f32) -> f32 {
    let units: usize = text.chars().map(|c| 1 + usize::from(is_wide(c))).sum();
    let per_line = (width / ESTIMATED_CHAR_W).max(1.0);
    let lines = (units as f32 / per_line).ceil().max(1.0);
    (lines * MIN_TEXT_H).min(MAX_TEXT_H)
}

fn height_of(
    measured: &mut HashMap<String, f32>,
    text: &str,
    width: f32,
    measure: &mut dyn FnMut(&str, f32) -> f32,
) -> f32 {
    if let Some(height) = measured.get(text) {
        return *height;
    }
    let height = measure(text, width);
    let height = if height.is_finite() {
        height.clamp(MIN_TEXT_H, MAX_TEXT_H)
    } else {
        MIN_TEXT_H
    };
    measured.insert(text.to_owned(), height);
    height
}

impl Rows {
    pub(super) fn new(panel_w: f32) -> Rows {
        Rows {
            lines: Vec::new(),
            heights: Vec::new(),
            tops: vec![0.0],
            translations: false,
            text_w: text_width(panel_w),
            measured: HashMap::new(),
            #[cfg(test)]
            touched: 0,
        }
    }

    pub(super) fn len(&self) -> usize {
        self.lines.len()
    }

    pub(super) fn lines(&self) -> &[Line] {
        &self.lines
    }

    pub(super) fn line(&self, index: usize) -> Option<&Line> {
        self.lines.get(index)
    }

    pub(super) fn translations(&self) -> bool {
        self.translations
    }

    pub(super) fn total(&self) -> f64 {
        self.tops.last().copied().unwrap_or(0.0)
    }

    pub(super) fn top(&self, index: usize) -> f64 {
        self.tops
            .get(index)
            .copied()
            .unwrap_or_else(|| self.total())
    }

    pub(super) fn height(&self, index: usize) -> f32 {
        self.heights.get(index).map_or(0.0, |h| h.row())
    }

    /// The first row that differs from what `lines` would give; `None` when nothing does.
    pub(super) fn first_change(&self, lines: &[Line], translations: bool) -> Option<usize> {
        if translations != self.translations {
            return Some(0);
        }
        let same = self
            .lines
            .iter()
            .zip(lines)
            .position(|(old, new)| old != new);
        same.or_else(|| {
            (self.lines.len() != lines.len()).then(|| self.lines.len().min(lines.len()))
        })
    }

    /// Takes `lines`, which are the ones held up to `from`. Nothing is measured: the rows that differ, or all
    /// of them when the translations change, get a height that is known or estimated.
    pub(super) fn replace(&mut self, lines: &[Line], translations: bool, from: usize) {
        let all = translations != self.translations;
        self.translations = translations;
        let held = self.lines.len().min(lines.len());
        let from = if all { 0 } else { from.min(held) };
        self.lines.truncate(held);
        self.heights.truncate(held);
        for (index, line) in lines.iter().enumerate().take(held).skip(from) {
            if all || self.lines[index] != *line {
                self.lines[index].clone_from(line);
                self.heights[index] = self.known_or_estimated(index);
            }
        }
        for line in &lines[held..] {
            self.lines.push(line.clone());
            let heights = self.known_or_estimated(self.lines.len() - 1);
            self.heights.push(heights);
        }
        self.add_up(from);
        self.prune();
    }

    pub(super) fn set_width(&mut self, panel_w: f32) {
        let text_w = text_width(panel_w);
        if text_w != self.text_w {
            self.text_w = text_w;
            self.measured.clear();
            for index in 0..self.heights.len() {
                self.heights[index] = self.known_or_estimated(index);
            }
            self.add_up(0);
        }
    }

    /// The fonts changed: what was measured stays as an estimate.
    pub(super) fn forget(&mut self) {
        self.measured.clear();
        for heights in &mut self.heights {
            heights.measured = false;
        }
    }

    fn known_or_estimated(&mut self, index: usize) -> Heights {
        #[cfg(test)]
        {
            self.touched += 1;
        }
        let line = &self.lines[index];
        let mut measured = true;
        let mut height = |text: &str| match self.measured.get(text) {
            Some(height) => *height,
            None => {
                measured = false;
                estimate(text, self.text_w)
            }
        };
        let text = height(&line.text);
        let translation = line
            .translation
            .as_deref()
            .filter(|_| self.translations)
            .map(height);
        Heights {
            text,
            translation,
            measured,
        }
    }

    /// True when the row had an estimated height.
    fn measure_row(&mut self, index: usize, measure: &mut dyn FnMut(&str, f32) -> f32) -> bool {
        if self.heights[index].measured {
            return false;
        }
        let line = &self.lines[index];
        let text = height_of(&mut self.measured, &line.text, self.text_w, measure);
        let translation = line
            .translation
            .as_deref()
            .filter(|_| self.translations)
            .map(|t| height_of(&mut self.measured, t, self.text_w, measure));
        self.heights[index] = Heights {
            text,
            translation,
            measured: true,
        };
        true
    }

    /// Measures the rows of a view `view` high in which the row `anchor` starts at `y`, and those a margin
    /// around it. Gives where `anchor` starts, which changes only to keep the view inside a row that turned out
    /// shorter, and whether anything was measured.
    pub(super) fn cover(
        &mut self,
        anchor: usize,
        y: f32,
        view: f32,
        measure: &mut dyn FnMut(&str, f32) -> f32,
    ) -> (f32, bool) {
        if anchor >= self.len() {
            return (y, false);
        }
        let mut first_measured = self.len();
        if self.measure_row(anchor, measure) {
            first_measured = anchor;
        }
        let y = inside(y, self.height(anchor));
        let margin = view.max(MARGIN);
        let mut bottom = y + self.height(anchor);
        let mut index = anchor + 1;
        while index < self.len() && bottom < view + margin {
            if self.measure_row(index, measure) {
                first_measured = first_measured.min(index);
            }
            bottom += self.height(index);
            index += 1;
        }
        let mut top = y;
        let mut index = anchor;
        while index > 0 && top > -margin {
            index -= 1;
            if self.measure_row(index, measure) {
                first_measured = first_measured.min(index);
            }
            top -= self.height(index);
        }
        let changed = first_measured < self.len();
        if changed {
            self.add_up(first_measured);
        }
        (y, changed)
    }

    /// The place of `y` of the scrolled content counted in rows, with the part of the row above it.
    pub(super) fn rows_above(&self, y: f64) -> f64 {
        match self.at(y) {
            Some(index) => {
                index as f64 + (y - self.top(index)) / f64::from(self.height(index).max(1.0))
            }
            None if y < 0.0 => 0.0,
            None => self.len() as f64,
        }
    }

    /// Adds up the tops again from the row `from`.
    fn add_up(&mut self, from: usize) {
        self.tops.truncate(from + 1);
        let mut top = self.total();
        for heights in &self.heights[from..] {
            top += f64::from(heights.row());
            self.tops.push(top);
        }
    }

    fn prune(&mut self) {
        if self.measured.len() <= 2 * self.lines.len() + SPARE_HEIGHTS {
            return;
        }
        let used: HashSet<&str> = self
            .lines
            .iter()
            .flat_map(|l| [Some(l.text.as_str()), l.translation.as_deref()])
            .flatten()
            .collect();
        self.measured.retain(|text, _| used.contains(text.as_str()));
    }

    /// The row at `y` of the scrolled content.
    pub(super) fn at(&self, y: f64) -> Option<usize> {
        let index = self.tops.partition_point(|top| *top <= y).checked_sub(1)?;
        (index < self.len()).then_some(index)
    }

    /// The rows with something between `top` and `bottom` of the scrolled content.
    pub(super) fn between(&self, top: f64, bottom: f64) -> Range<usize> {
        let len = self.len();
        let first = self.tops[1..].partition_point(|end| *end <= top);
        let end = self.tops[..len].partition_point(|start| *start < bottom);
        first.min(end)..end
    }

    pub(super) fn text_in(&self, row: Rect, index: usize) -> Rect {
        let height = self.heights.get(index).map_or(0.0, |h| h.text);
        let x = row.x + TIME_W.min(row.w);
        Rect::new(x, row.y + ROW_PAD, (row.w - TIME_W).max(0.0), height)
    }

    pub(super) fn translation_in(&self, row: Rect, index: usize) -> Option<Rect> {
        let height = self.heights.get(index)?.translation?;
        let text = self.text_in(row, index);
        Some(Rect::new(
            text.x,
            text.bottom() + TRANSLATION_GAP,
            text.w,
            height,
        ))
    }
}
