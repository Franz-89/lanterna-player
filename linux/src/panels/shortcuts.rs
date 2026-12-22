//! The keyboard shortcuts panel (F1, Ctrl+?): the bindings of `input::BINDINGS` listed by topic, with
//! the keys drawn as small key caps. It is the port of windows/src/panels/shortcuts/shortcuts_panel.rs, with the
//! same layout, sizes and scrolling. It takes the side slot of the settings and the about panel, but
//! is wider: the topics flow into as many columns as fit, and the rest scrolls. Like the other
//! panels it knows nothing about the window: the window feeds it the size and performs what it asks
//! for.

use std::collections::HashMap;

use super::panel::{draw_header, draw_scrollbar, highlight};
use super::settings::PanelKey;
use crate::controls::layout::Rect;
use crate::draw::paint::{Align, Font, Painter};
use crate::i18n;
use crate::input::{self, Binding, Topic};
use crate::theme;

pub use super::about::Scroll;

mod layout;

pub(crate) use layout::*;

/// What the panel asks the window to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    None,
    Close,
}

/// A shortcut line: the key caps of every binding that does the same thing, and what they do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Each alternative is one chord: `["Ctrl", "O"]`.
    pub alternatives: Vec<Vec<String>>,
    pub description: String,
    /// "Ctrl+O: Open file", for assistive technology.
    pub spoken: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub title: String,
    pub entries: Vec<Entry>,
}

/// Groups the table by topic, in display order. Bindings of a topic that do the same thing (same
/// description) share one entry: "Space / K". Only the bindings that can act on what is open are listed
/// (`KeyScope::listed`: while a 3D model is open the `Any` and `Model` ones, otherwise all but the
/// `Model` ones, without the ones a model ignores). Topics without bindings are left out.
pub fn groups_from(bindings: &[Binding], model_open: bool) -> Vec<Group> {
    struct Building {
        text: i18n::Key,
        shown: Vec<Vec<String>>,
        spoken: Vec<String>,
    }
    // The keys that turn the view orbit a model: they are listed with the model's own.
    let topic_of = |b: &Binding| {
        if model_open && b.topic == Topic::View360 {
            Topic::Model
        } else {
            b.topic
        }
    };
    let mut out = Vec::new();
    for topic in Topic::ALL {
        let mut building: Vec<Building> = Vec::new();
        for b in bindings.iter().filter(|b| {
            topic_of(b) == topic
                && b.scope.listed(model_open)
                && !(model_open && b.command.is_inert_for_model())
        }) {
            let at = building
                .iter()
                .position(|e| e.text == b.text)
                .unwrap_or_else(|| {
                    building.push(Building {
                        text: b.text,
                        shown: Vec::new(),
                        spoken: Vec::new(),
                    });
                    building.len() - 1
                });
            let (shown, spoken) = (input::caps(b, false), input::caps(b, true).join("+"));
            let entry = &mut building[at];
            // The numpad twins of Ctrl+Plus and Ctrl+Minus look the same: list them once.
            if !entry.shown.contains(&shown) {
                entry.shown.push(shown);
            }
            if !entry.spoken.contains(&spoken) {
                entry.spoken.push(spoken);
            }
        }
        if building.is_empty() {
            continue;
        }
        let entries = building
            .into_iter()
            .map(|e| {
                let description = i18n::text(e.text).to_string();
                let keys = e.spoken.join(i18n::shortcuts_spoken_or());
                Entry {
                    alternatives: e.shown,
                    spoken: i18n::shortcut_spoken(&keys, &description),
                    description,
                }
            })
            .collect();
        out.push(Group {
            title: topic.title().to_string(),
            entries,
        });
    }
    out
}

/// What assistive technology sees: a heading or a shortcut, with its place on screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub name: String,
    pub is_title: bool,
    /// Panel-local, scrolled.
    pub rect: Rect,
}

pub struct ShortcutsPanel {
    pub groups: Vec<Group>,
    pub width: f32,
    pub height: f32,
    pub scroll: f32,
    pub hot: Option<Part>,
    pub pressed: Option<Part>,
    pub focus_visible: bool,
    /// Whether the list is the one of a 3D model: it goes when the open file changes that.
    pub model_open: bool,
    layout: Layout,
    /// Widths measured once when the panel is built, so that a resize never needs a device.
    widths: HashMap<(Face, String), f32>,
}

impl ShortcutsPanel {
    /// The panel width for a client area `client_w` dip wide: as wide as the content wants, within the window.
    pub fn width_for(client_w: f32) -> f32 {
        (client_w - 2.0 * theme::SETTINGS_INSET).clamp(0.0, MAX_W)
    }

    pub fn new(width: f32, height: f32, measure: Measure, model_open: bool) -> ShortcutsPanel {
        let groups = groups_from(input::BINDINGS, model_open);
        let mut p = Self::with_groups(groups, width, height, measure);
        p.model_open = model_open;
        p
    }

    pub fn with_groups(
        groups: Vec<Group>,
        width: f32,
        height: f32,
        measure: Measure,
    ) -> ShortcutsPanel {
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
            groups,
            width,
            height,
            scroll: 0.0,
            hot: None,
            pressed: None,
            focus_visible: false,
            model_open: false,
            layout: Layout::default(),
            widths,
        };
        p.relayout();
        p
    }

    #[cfg(test)]
    fn columns(&self) -> usize {
        self.layout.columns
    }

    fn inner_w(&self) -> f32 {
        (self.width - 2.0 * theme::SETTINGS_PAD).max(0.0)
    }

    pub fn close_rect(&self) -> Rect {
        Rect::new(self.width - theme::SETTINGS_PAD - 36.0, 18.0, 36.0, 36.0)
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
        let top = theme::SETTINGS_HEADER_H + 4.0;
        for (col, range) in starts.iter().enumerate() {
            let x = theme::SETTINGS_PAD + col as f32 * (col_w + COL_GAP);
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
            #[cfg(test)]
            columns,
            placed,
            content_h: content + BOTTOM_PAD,
        };
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    #[cfg(test)]
    fn content_height(&self) -> f32 {
        self.layout.content_h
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
        self.scroll = (self.scroll + delta).clamp(0.0, self.max_scroll());
    }

    pub fn scroll_key(&mut self, s: Scroll) {
        let view = self.viewport_h();
        match s {
            Scroll::Line(d) => self.scroll_by(d as f32 * LINE),
            Scroll::Page(d) => self.scroll_by(d as f32 * (view - LINE).max(LINE)),
            Scroll::Home => self.scroll = 0.0,
            Scroll::End => self.scroll = self.max_scroll(),
        }
    }

    fn viewport_h(&self) -> f32 {
        (self.height - theme::SETTINGS_HEADER_H - 8.0).max(0.0)
    }

    /// True when a scrolled rectangle shows at least partly under the header.
    pub fn is_visible(&self, r: Rect) -> bool {
        r.bottom() > theme::SETTINGS_HEADER_H && r.y < self.height - 8.0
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

    /// The part under a panel-local point; the close button is fixed, the rest is not interactive.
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

    /// Handles a focus or activation key (the arrows scroll; Tab only shows the ring on the one stop).
    pub fn key(&mut self, key: PanelKey) -> Outcome {
        match key {
            PanelKey::Tab { .. } | PanelKey::Left | PanelKey::Right => self.focus_visible = true,
            PanelKey::Up => self.scroll_key(Scroll::Line(-1)),
            PanelKey::Down => self.scroll_key(Scroll::Line(1)),
            PanelKey::Activate => {
                self.focus_visible = true;
                return Outcome::Close;
            }
        }
        Outcome::None
    }

    // ------------------------------------------------------------------ drawing

    pub fn draw(&self, p: &Painter) {
        let w = self.width;
        let x = theme::SETTINGS_PAD;
        let head = theme::SETTINGS_HEADER_H;
        // The panel is wide, so far more of the picture lies behind it than behind the settings: a second
        // coat of the same tint keeps the text legible over bright video.
        p.fill_rrect(
            Rect::new(0.0, 0.0, w, self.height),
            theme::SETTINGS_RADIUS,
            theme::SETTINGS_BG.with_alpha(0.6),
        );
        let close_bg = highlight(
            self.hot == Some(Part::Close),
            self.pressed == Some(Part::Close),
        );
        draw_header(
            p,
            i18n::shortcuts_title(),
            Rect::new(x, 18.0, w - 2.0 * x - 44.0, 36.0),
            self.close_rect(),
            close_bg,
            self.focus_visible,
            Rect::new(x, head - 10.0, self.inner_w(), p.hairline),
        );

        let viewport = self.viewport_h();
        p.push_clip(Rect::new(0.0, head, w, viewport));
        self.draw_content(p);
        p.pop();

        // Scroll cues: a fade where more content waits, and a thin bar.
        if self.max_scroll() > 0.0 {
            let band = 6.0;
            for i in 0..5 {
                let a = 0.8 - 0.16 * i as f32;
                let k = i as f32 * band;
                if self.scroll < self.max_scroll() - 1.0 {
                    p.fill_rrect(
                        Rect::new(0.0, head + viewport - k - band, w, band),
                        0.0,
                        theme::SETTINGS_BG.with_alpha(a * 0.8),
                    );
                }
                if self.scroll > 1.0 {
                    p.fill_rrect(
                        Rect::new(0.0, head + k, w, band),
                        0.0,
                        theme::SETTINGS_BG.with_alpha(a * 0.8),
                    );
                }
            }
            draw_scrollbar(
                p,
                w - 9.0,
                head,
                viewport,
                self.scroll,
                self.max_scroll(),
                0.0,
            );
        }
    }

    fn draw_content(&self, p: &Painter) {
        for q in &self.layout.placed {
            let r = Rect {
                y: q.rect.y - self.scroll,
                ..q.rect
            };
            if !self.is_visible(r) {
                continue;
            }
            match (&q.entry, &q.parts) {
                (Some(e), Some(parts)) => {
                    self.draw_entry(p, r, &self.groups[q.group].entries[*e], parts)
                }
                _ => {
                    p.text(
                        &self.groups[q.group].title,
                        Rect::new(r.x, r.y, r.w, r.h - 4.0),
                        Align::Left,
                        Font::BODY,
                        theme::WARM,
                    );
                    p.fill_rrect(
                        Rect::new(r.x, r.bottom() - p.hairline - 2.0, r.w, p.hairline),
                        0.0,
                        theme::BUTTON_BORDER,
                    );
                }
            }
        }
    }

    fn draw_entry(&self, p: &Painter, r: Rect, e: &Entry, parts: &EntryLayout) {
        let at = |q: Rect| Rect::new(r.x + q.x, r.y + q.y, q.w, q.h);
        for (cap, rect) in &parts.chips {
            let k = at(*rect);
            p.fill_rrect(k, 6.0, theme::Color::white(0.12));
            p.stroke_rrect(k, 6.0, p.hairline, theme::BUTTON_BORDER);
            p.fill_rrect(
                Rect::new(k.x + 4.0, k.bottom() - 3.0, k.w - 8.0, 1.5),
                0.75,
                theme::Color::black(0.3),
            );
            p.text(
                cap,
                Rect::new(k.x, k.y - 1.0, k.w, k.h),
                Align::Center,
                Font::BUTTON,
                theme::TEXT,
            );
        }
        for s in &parts.slashes {
            let s = at(*s);
            p.text(
                "/",
                Rect::new(s.x + 4.0, s.y, s.w - 4.0, s.h),
                Align::Left,
                Font::NOTE,
                theme::TEXT_DIM,
            );
        }
        p.text(
            &e.description,
            at(parts.desc),
            Align::Left,
            Font::NOTE,
            theme::TEXT,
        );
    }
}

/// Splits `heights` into at most `columns` runs of consecutive groups, as even as possible (the
/// tallest column as short as it can be). Returns the group index ranges, one per column used.
fn partition(heights: &[f32], columns: usize) -> Vec<std::ops::Range<usize>> {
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
pub(crate) mod tests;
