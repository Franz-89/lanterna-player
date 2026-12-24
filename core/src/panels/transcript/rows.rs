//! The phrases of the panel with their measured heights. Heights are kept by text while the width stays the
//! same, and the tops are cumulative, so that what shows is found by binary search.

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
/// Heights of texts that are gone are dropped once they are this many more than the others.
const SPARE_HEIGHTS: usize = 64;

#[derive(Clone, Copy)]
struct Heights {
    text: f32,
    translation: Option<f32>,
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
    /// The rows are not measured at the present width and fonts.
    stale: bool,
    /// The lines measured again, or looked up again, since the start.
    #[cfg(test)]
    pub(super) touched: usize,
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
            stale: false,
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

    pub(super) fn is_stale(&self) -> bool {
        self.stale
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
        if self.stale || translations != self.translations {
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

    /// Takes `lines`, which are the ones held up to `from`. After it only the lines that differ are measured,
    /// unless the translations or the fonts changed.
    pub(super) fn replace(
        &mut self,
        lines: &[Line],
        translations: bool,
        from: usize,
        measure: &mut dyn FnMut(&str, f32) -> f32,
    ) {
        let all = self.stale || translations != self.translations;
        self.translations = translations;
        let held = self.lines.len().min(lines.len());
        let from = if all { 0 } else { from.min(held) };
        self.lines.truncate(held);
        self.heights.truncate(held);
        for (index, line) in lines.iter().enumerate().take(held).skip(from) {
            if all || self.lines[index] != *line {
                self.lines[index].clone_from(line);
                self.heights[index] = self.measure_line(index, measure);
            }
        }
        for line in &lines[held..] {
            self.lines.push(line.clone());
            let heights = self.measure_line(self.lines.len() - 1, measure);
            self.heights.push(heights);
        }
        self.add_up(from);
        self.stale = false;
        self.prune();
    }

    pub(super) fn set_width(&mut self, panel_w: f32, measure: &mut dyn FnMut(&str, f32) -> f32) {
        let text_w = text_width(panel_w);
        if text_w != self.text_w {
            self.text_w = text_w;
            self.forget();
        }
        if self.stale {
            for index in 0..self.heights.len() {
                self.heights[index] = self.measure_line(index, measure);
            }
            self.add_up(0);
            self.stale = false;
        }
    }

    pub(super) fn forget(&mut self) {
        self.measured.clear();
        self.stale = true;
    }

    fn measure_line(&mut self, index: usize, measure: &mut dyn FnMut(&str, f32) -> f32) -> Heights {
        #[cfg(test)]
        {
            self.touched += 1;
        }
        let line = &self.lines[index];
        let text = height_of(&mut self.measured, &line.text, self.text_w, measure);
        let translation = line
            .translation
            .as_deref()
            .filter(|_| self.translations)
            .map(|t| height_of(&mut self.measured, t, self.text_w, measure));
        Heights { text, translation }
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
