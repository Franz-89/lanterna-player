//! The keyboard shortcuts panel: the keyboard table listed by topic, with the keys as small key caps. It is wider
//! than the other side panels: the topics flow into as many columns as fit, and the rest scrolls.

use std::collections::HashMap;
use std::ops::Range;

use super::{PanelKey, Scroll, WHEEL_STEP, clamp_scroll, close_rect, scroll_key_offset};
use super::{shows, viewport_height};
use crate::controls::Rect;
use crate::input::{ShortcutEntry as Entry, ShortcutGroup as Group};
use crate::theme::{SETTINGS_HEADER_H, SETTINGS_INSET, SETTINGS_PAD};

/// A clickable part of the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Close,
}

/// What the panel asks the application to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    None,
    Close,
}

/// Which font a width is asked for: the key caps or the descriptions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Face {
    Cap,
    Desc,
}

/// Measures a text for a face; the app passes its text engine, the tests a fake.
pub type Measure<'a> = &'a dyn Fn(&str, Face) -> f32;

const MAX_W: f32 = 1000.0;
const COL_MIN_W: f32 = 290.0;
const COL_GAP: f32 = 24.0;
const TITLE_H: f32 = 30.0;
const GROUP_GAP: f32 = 16.0;
const ENTRY_H: f32 = 30.0;
const CHIP_H: f32 = 22.0;
const CHIP_PAD: f32 = 7.0;
const CHIP_GAP: f32 = 4.0;
const SLASH_W: f32 = 16.0;
const LINE_H: f32 = 28.0;
const DESC_H: f32 = 24.0;
/// Least room between a description and the keys beside it.
const DESC_GAP: f32 = 14.0;
const BOTTOM_PAD: f32 = 16.0;

fn chip_w(cap: &str, measure: Measure) -> f32 {
    (measure(cap, Face::Cap).ceil() + 2.0 * CHIP_PAD).max(CHIP_H)
}

/// Where the parts of one entry sit, relative to the entry's rectangle.
#[derive(Debug, Clone, PartialEq)]
pub struct EntryLayout {
    pub chips: Vec<(String, Rect)>,
    /// Between two chords that do the same.
    pub slashes: Vec<Rect>,
    pub desc: Rect,
    pub height: f32,
}

/// The description on the left, the keys right-aligned to the column edge; when both do not fit on one
/// line the keys move to their own lines below the description, still right-aligned.
fn layout_entry(e: &Entry, col_w: f32, measure: Measure) -> EntryLayout {
    let widths: Vec<Vec<f32>> = e
        .alternatives
        .iter()
        .map(|ch| ch.iter().map(|c| chip_w(c, measure)).collect())
        .collect();
    let chord_w =
        |w: &Vec<f32>| w.iter().sum::<f32>() + CHIP_GAP * w.len().saturating_sub(1) as f32;
    let keys_w: f32 =
        widths.iter().map(chord_w).sum::<f32>() + SLASH_W * widths.len().saturating_sub(1) as f32;
    let desc_w = measure(&e.description, Face::Desc).ceil();
    let beside = desc_w + DESC_GAP + keys_w <= col_w;
    // Chords per line: all of them beside the description, else as many as fit the column.
    let mut lines: Vec<Vec<usize>> = vec![Vec::new()];
    let mut used = 0.0_f32;
    for (i, w) in widths.iter().enumerate() {
        let need = chord_w(w) + if used > 0.0 { SLASH_W } else { 0.0 };
        if !beside && used > 0.0 && used + need > col_w {
            lines.push(Vec::new());
            used = 0.0;
        }
        used += chord_w(w) + if used > 0.0 { SLASH_W } else { 0.0 };
        if let Some(line) = lines.last_mut() {
            line.push(i);
        }
    }
    let (top, row_h) = if beside {
        (0.0, ENTRY_H)
    } else {
        (DESC_H, LINE_H)
    };
    let (mut chips, mut slashes) = (Vec::new(), Vec::new());
    for (l, line) in lines.iter().enumerate() {
        let line_w: f32 = line.iter().map(|&i| chord_w(&widths[i])).sum::<f32>()
            + SLASH_W * line.len().saturating_sub(1) as f32;
        let (mut x, y) = (col_w - line_w, top + l as f32 * row_h);
        for (n, &i) in line.iter().enumerate() {
            if n > 0 {
                slashes.push(Rect::new(x, y, SLASH_W, row_h));
                x += SLASH_W;
            }
            for (j, cap) in e.alternatives[i].iter().enumerate() {
                if j > 0 {
                    x += CHIP_GAP;
                }
                let w = widths[i][j];
                chips.push((
                    cap.clone(),
                    Rect::new(x, y + (row_h - CHIP_H) / 2.0, w, CHIP_H),
                ));
                x += w;
            }
        }
    }
    if beside {
        EntryLayout {
            chips,
            slashes,
            desc: Rect::new(0.0, 0.0, col_w - keys_w - DESC_GAP, ENTRY_H),
            height: ENTRY_H,
        }
    } else {
        EntryLayout {
            chips,
            slashes,
            desc: Rect::new(0.0, 0.0, col_w, DESC_H),
            height: DESC_H + lines.len() as f32 * LINE_H + 4.0,
        }
    }
}

/// One placed line of the panel: a topic title or an entry.
#[derive(Debug, Clone)]
pub struct Placed {
    pub group: usize,
    /// `None` for the title of the group.
    pub entry: Option<usize>,
    /// Unscrolled.
    pub rect: Rect,
    pub parts: Option<EntryLayout>,
}

#[derive(Debug, Clone, Default)]
struct Layout {
    columns: usize,
    placed: Vec<Placed>,
    content_h: f32,
}

/// What assistive technology sees: a heading or a shortcut, with its place on screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub name: String,
    pub is_title: bool,
    /// Scrolled.
    pub rect: Rect,
}

pub struct ShortcutsPanel {
    /// Whether the list is the one of a 3D model: an app builds a new panel when the open file changes that.
    pub model_open: bool,
    pub groups: Vec<Group>,
    pub width: f32,
    pub height: f32,
    pub scroll: f32,
    pub hot: Option<Part>,
    pub pressed: Option<Part>,
    pub focus_visible: bool,
    layout: Layout,
    /// Widths measured once when the panel is built, so that a resize never needs the fonts.
    widths: HashMap<(Face, String), f32>,
}

impl ShortcutsPanel {
    /// The panel width for a window `client_w` wide: as wide as the content wants, within the window.
    pub fn width_for(client_w: f32) -> f32 {
        (client_w - 2.0 * SETTINGS_INSET).clamp(0.0, MAX_W)
    }

    /// Marks the panel as the one listing the keys of a 3D model.
    pub fn with_model_open(mut self, model_open: bool) -> ShortcutsPanel {
        self.model_open = model_open;
        self
    }

    pub fn new(groups: Vec<Group>, width: f32, height: f32, measure: Measure) -> ShortcutsPanel {
        let mut widths = HashMap::new();
        for e in groups.iter().flat_map(|g| &g.entries) {
            for cap in e.alternatives.iter().flatten() {
                widths
                    .entry((Face::Cap, cap.clone()))
                    .or_insert_with(|| measure(cap, Face::Cap));
            }
            widths
                .entry((Face::Desc, e.description.clone()))
                .or_insert_with(|| measure(&e.description, Face::Desc));
        }
        let mut p = ShortcutsPanel {
            model_open: false,
            groups,
            width,
            height,
            scroll: 0.0,
            hot: None,
            pressed: None,
            focus_visible: false,
            layout: Layout::default(),
            widths,
        };
        p.relayout();
        p
    }

    pub fn columns(&self) -> usize {
        self.layout.columns
    }

    fn inner_w(&self) -> f32 {
        (self.width - 2.0 * SETTINGS_PAD).max(0.0)
    }

    pub fn close_rect(&self) -> Rect {
        close_rect(self.width)
    }

    fn relayout(&mut self) {
        let inner = self.inner_w();
        let measure =
            |t: &str, f: Face| self.widths.get(&(f, t.to_string())).copied().unwrap_or(0.0);
        // A column is at least as wide as the longest description, so that no line is clipped.
        let longest = self
            .groups
            .iter()
            .flat_map(|g| &g.entries)
            .map(|e| measure(&e.description, Face::Desc).ceil())
            .fold(0.0, f32::max);
        let col_min = COL_MIN_W.max(longest + 2.0);
        let columns = (((inner + COL_GAP) / (col_min + COL_GAP)).floor() as usize)
            .clamp(1, self.groups.len().max(1));
        let col_w = ((inner - COL_GAP * (columns - 1) as f32) / columns as f32).max(0.0);
        // Height of each group: title, entries, and the gap below.
        let sizes: Vec<Vec<EntryLayout>> = self
            .groups
            .iter()
            .map(|g| {
                g.entries
                    .iter()
                    .map(|e| layout_entry(e, col_w, &measure))
                    .collect()
            })
            .collect();
        let heights: Vec<f32> = sizes
            .iter()
            .map(|s| TITLE_H + s.iter().map(|e| e.height).sum::<f32>() + GROUP_GAP)
            .collect();
        let starts = partition(&heights, columns);

        let mut placed = Vec::new();
        let mut content = 0.0_f32;
        let top = SETTINGS_HEADER_H + 4.0;
        for (col, range) in starts.iter().enumerate() {
            let x = SETTINGS_PAD + col as f32 * (col_w + COL_GAP);
            let mut y = top;
            for g in range.clone() {
                placed.push(Placed {
                    group: g,
                    entry: None,
                    rect: Rect::new(x, y, col_w, TITLE_H),
                    parts: None,
                });
                y += TITLE_H;
                for (e, parts) in sizes[g].iter().enumerate() {
                    placed.push(Placed {
                        group: g,
                        entry: Some(e),
                        rect: Rect::new(x, y, col_w, parts.height),
                        parts: Some(parts.clone()),
                    });
                    y += parts.height;
                }
                y += GROUP_GAP;
            }
            content = content.max(y);
        }
        self.layout = Layout {
            columns,
            placed,
            content_h: content + BOTTOM_PAD,
        };
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    pub fn content_height(&self) -> f32 {
        self.layout.content_h
    }

    /// The titles and the shortcuts in reading order, column by column.
    pub fn placed(&self) -> &[Placed] {
        &self.layout.placed
    }

    pub fn max_scroll(&self) -> f32 {
        (self.layout.content_h - self.height).max(0.0)
    }

    pub fn set_size(&mut self, width: f32, height: f32) {
        let changed = width != self.width;
        self.width = width;
        self.height = height;
        if changed {
            self.relayout();
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    pub fn scroll_by(&mut self, delta: f32) {
        self.scroll = clamp_scroll(self.scroll, delta, self.max_scroll());
    }

    pub fn scroll_key(&mut self, s: Scroll) {
        let view = viewport_height(self.height);
        self.scroll = scroll_key_offset(self.scroll, s, view, self.max_scroll(), WHEEL_STEP);
    }

    /// True when a scrolled rectangle shows at least partly under the header.
    pub fn is_visible(&self, r: Rect) -> bool {
        shows(r, self.height)
    }

    /// Titles and shortcuts in reading order (column by column), scrolled.
    pub fn items(&self) -> Vec<Item> {
        self.layout
            .placed
            .iter()
            .map(|p| {
                let rect = Rect {
                    y: p.rect.y - self.scroll,
                    ..p.rect
                };
                match p.entry {
                    None => Item {
                        name: self.groups[p.group].title.clone(),
                        is_title: true,
                        rect,
                    },
                    Some(e) => Item {
                        name: self.groups[p.group].entries[e].spoken.clone(),
                        is_title: false,
                        rect,
                    },
                }
            })
            .collect()
    }

    /// The part under a point; the close button is fixed, the rest is not interactive.
    pub fn hit(&self, x: f32, y: f32) -> Option<Part> {
        self.close_rect().contains(x, y).then_some(Part::Close)
    }

    pub fn part_rect(&self, part: Part) -> Rect {
        match part {
            Part::Close => self.close_rect(),
        }
    }

    /// Activates a part with the pointer.
    pub fn click(&mut self, part: Part) -> Outcome {
        self.focus_visible = false;
        match part {
            Part::Close => Outcome::Close,
        }
    }

    /// Handles a focus or activation key (the arrows scroll; Tab only shows the ring on the one stop;
    /// activating does nothing until the ring is visible).
    pub fn key(&mut self, key: PanelKey) -> Outcome {
        match key {
            PanelKey::Tab { .. } | PanelKey::Left | PanelKey::Right => self.focus_visible = true,
            PanelKey::Up => self.scroll_key(Scroll::Line(-1)),
            PanelKey::Down => self.scroll_key(Scroll::Line(1)),
            PanelKey::Activate if self.focus_visible => return Outcome::Close,
            PanelKey::Activate => {}
        }
        Outcome::None
    }
}

/// Splits `heights` into at most `columns` runs of consecutive groups, as even as possible (the
/// tallest column as short as it can be). Returns the group index ranges, one per column used.
fn partition(heights: &[f32], columns: usize) -> Vec<Range<usize>> {
    let total: f32 = heights.iter().sum();
    let tallest = heights.iter().copied().fold(0.0, f32::max);
    let mut limit = tallest.max(total / columns as f32);
    loop {
        let (mut ranges, mut start, mut sum) = (Vec::new(), 0, 0.0);
        for (i, h) in heights.iter().enumerate() {
            if sum + h > limit + 0.01 && i > start {
                ranges.push(start..i);
                start = i;
                sum = 0.0;
            }
            sum += h;
        }
        ranges.push(start..heights.len());
        if ranges.len() <= columns {
            return ranges;
        }
        limit += 4.0;
    }
}

#[cfg(test)]
mod tests;
