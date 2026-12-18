//! The keyboard shortcuts panel (F1, Ctrl+?): the bindings of `input::BINDINGS` listed by topic, with
//! the keys drawn as small key caps. It is the port of windows/src/ui/shortcuts_panel.rs, with the
//! same layout, sizes and scrolling. It takes the side slot of the settings and the about panel, but
//! is wider: the topics flow into as many columns as fit, and the rest scrolls. Like the other
//! panels it knows nothing about the window: the window feeds it the size and performs what it asks
//! for.

use std::collections::HashMap;

use super::layout::Rect;
use super::model::Icon;
use super::paint::{Align, Font, Painter};
use super::settings::PanelKey;
use crate::input::{self, Binding, Topic};
use crate::strings;
use crate::theme;

pub use super::about::Scroll;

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
/// description) share one entry: "Space / K". Topics without bindings are left out.
pub fn groups_from(bindings: &[Binding]) -> Vec<Group> {
    struct Building {
        text: strings::Key,
        shown: Vec<Vec<String>>,
        spoken: Vec<String>,
    }
    let mut out = Vec::new();
    for topic in Topic::ALL {
        let mut building: Vec<Building> = Vec::new();
        for b in bindings.iter().filter(|b| b.topic == topic) {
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
                let description = strings::text(e.text).to_string();
                let keys = e.spoken.join(strings::shortcuts_spoken_or());
                Entry {
                    alternatives: e.shown,
                    spoken: strings::shortcut_spoken(&keys, &description),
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

/// A clickable part of the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Close,
}

/// Which font a width is asked for: the key caps or the descriptions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Face {
    Cap,
    Desc,
}

/// Measures a text in dip for a face; the application passes DirectWrite, the tests a fake.
pub type Measure<'a> = &'a dyn Fn(&str, Face) -> f32;

// Dip.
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
const LINE: f32 = 48.0;
const BOTTOM_PAD: f32 = 16.0;

fn chip_w(cap: &str, measure: Measure) -> f32 {
    (measure(cap, Face::Cap).ceil() + 2.0 * CHIP_PAD).max(CHIP_H)
}

/// Where the parts of one entry sit, relative to the entry's rectangle.
#[derive(Debug, Clone, PartialEq)]
struct EntryLayout {
    chips: Vec<(String, Rect)>,
    slashes: Vec<Rect>,
    desc: Rect,
    height: f32,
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
        lines.last_mut().unwrap().push(i);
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
struct Placed {
    group: usize,
    /// `None` for the title of the group.
    entry: Option<usize>,
    /// Panel-local, unscrolled.
    rect: Rect,
    parts: Option<EntryLayout>,
}

#[derive(Debug, Clone, Default)]
struct Layout {
    #[cfg(test)]
    columns: usize,
    placed: Vec<Placed>,
    content_h: f32,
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
    layout: Layout,
    /// Widths measured once when the panel is built, so that a resize never needs a device.
    widths: HashMap<(Face, String), f32>,
}

impl ShortcutsPanel {
    /// The panel width for a client area `client_w` dip wide: as wide as the content wants, within the window.
    pub fn width_for(client_w: f32) -> f32 {
        (client_w - 2.0 * theme::SETTINGS_INSET).clamp(0.0, MAX_W)
    }

    pub fn new(width: f32, height: f32, measure: Measure) -> ShortcutsPanel {
        Self::with_groups(groups_from(input::BINDINGS), width, height, measure)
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
        p.text(
            strings::shortcuts_title(),
            Rect::new(x, 18.0, w - 2.0 * x - 44.0, 36.0),
            Align::Left,
            Font::TITLE,
            theme::TEXT,
        );
        let close = self.close_rect();
        let state = if self.pressed == Some(Part::Close) {
            theme::PRESSED_BG
        } else if self.hot == Some(Part::Close) {
            theme::HOVER_BG
        } else {
            theme::BUTTON_BG
        };
        p.fill_rrect(close, close.h / 2.0, state);
        p.stroke_rrect(close, close.h / 2.0, p.hairline, theme::BUTTON_BORDER);
        let (cx, cy) = close.center();
        p.icon(Icon::Close, cx, cy, theme::CHEVRON_SIZE, theme::ICON);
        if self.focus_visible {
            p.focus(close, close.h / 2.0);
        }
        p.fill_rrect(
            Rect::new(x, head - 10.0, self.inner_w(), p.hairline),
            0.0,
            theme::BUTTON_BORDER,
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
            let h = viewport * viewport / (viewport + self.max_scroll());
            let y = head + (viewport - h) * self.scroll / self.max_scroll();
            p.fill_rrect(Rect::new(w - 9.0, y, 3.0, h), 1.5, theme::SLIDER_BUFFERED);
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
mod tests {
    use super::*;

    /// A stand-in for DirectWrite: proportional to the number of characters.
    fn fake(t: &str, f: Face) -> f32 {
        t.chars().count() as f32 * if f == Face::Cap { 7.4 } else { 6.6 }
    }

    /// 683 x 384 dip client area at 200 % of a 1366 x 768 screen: panel width and height.
    fn small() -> ShortcutsPanel {
        strings::set_language(strings::Lang::En);
        ShortcutsPanel::new(
            ShortcutsPanel::width_for(683.0),
            384.0 - 2.0 * theme::SETTINGS_INSET,
            &fake,
        )
    }

    fn large() -> ShortcutsPanel {
        strings::set_language(strings::Lang::En);
        ShortcutsPanel::new(
            ShortcutsPanel::width_for(1920.0),
            1080.0 - 2.0 * theme::SETTINGS_INSET,
            &fake,
        )
    }

    fn entry<'a>(groups: &'a [Group], description: &str) -> &'a Entry {
        groups
            .iter()
            .flat_map(|g| &g.entries)
            .find(|e| e.description == description)
            .unwrap()
    }

    #[test]
    fn the_table_becomes_groups_and_lines() {
        strings::set_language(strings::Lang::En);
        let groups = groups_from(input::BINDINGS);
        assert_eq!(groups.len(), Topic::ALL.len());
        assert_eq!(groups[0].title, "Playback");
        let play = entry(&groups, "Play / pause");
        assert_eq!(
            play.alternatives,
            vec![vec!["Space".to_string()], vec!["K".to_string()]]
        );
        assert_eq!(play.spoken, "Space or K: Play / pause");
        assert_eq!(entry(&groups, "Open file").spoken, "Ctrl+O: Open file");
        assert_eq!(
            entry(&groups, "Open file").alternatives,
            vec![vec!["Ctrl".to_string(), "O".to_string()]]
        );
        // The numpad plus looks like the plus key: one chord.
        assert_eq!(
            entry(&groups, "Zoom in").alternatives,
            vec![vec!["Ctrl".to_string(), "+".to_string()]]
        );
        assert_eq!(entry(&groups, "Turn the view").alternatives.len(), 4);
        assert_eq!(
            entry(&groups, "Turn the view").spoken,
            "Ctrl+Left arrow or Ctrl+Right arrow or Ctrl+Up arrow or Ctrl+Down arrow: Turn the view"
        );
        // GNOME's own key for the shortcuts window sits beside F1; `/` and `?` share a cap.
        assert_eq!(
            entry(&groups, "Keyboard shortcuts").alternatives,
            vec![
                vec!["F1".to_string()],
                vec!["Ctrl".to_string(), "?".to_string()]
            ]
        );
    }

    #[test]
    fn every_binding_shows_up_exactly_once() {
        strings::set_language(strings::Lang::En);
        let groups = groups_from(input::BINDINGS);
        let chords: usize = groups
            .iter()
            .flat_map(|g| &g.entries)
            .map(|e| e.alternatives.len())
            .sum();
        // Only keys on the same physical key are folded: + and =, - and _, ? and /.
        assert_eq!(chords, input::BINDINGS.len() - 3);
        assert!(groups.iter().all(|g| !g.title.is_empty() && g.entries.iter().all(|e| !e.description.is_empty())));
    }

    #[test]
    fn a_small_window_scrolls_in_two_columns() {
        let p = small();
        assert_eq!(p.width, 659.0);
        assert_eq!(p.columns(), 2);
        assert!(p.max_scroll() > 0.0, "{}", p.content_height());
        let widest = p
            .layout
            .placed
            .iter()
            .map(|q| q.rect.right())
            .fold(0.0, f32::max);
        assert!(widest <= p.width - theme::SETTINGS_PAD + 0.01, "{widest}");
    }

    #[test]
    fn a_large_window_fits_without_scrolling() {
        let p = large();
        assert!(p.columns() >= 3, "{}", p.columns());
        assert_eq!(p.max_scroll(), 0.0, "{}", p.content_height());
        assert!(p.width <= MAX_W);
    }

    #[test]
    fn columns_keep_groups_whole_and_in_order() {
        for p in [small(), large()] {
            let titles: Vec<&Placed> = p
                .layout
                .placed
                .iter()
                .filter(|q| q.entry.is_none())
                .collect();
            assert_eq!(titles.len(), p.groups.len());
            let mut last = (-1.0_f32, 0usize);
            for (i, t) in titles.iter().enumerate() {
                assert_eq!(t.group, i, "reading order follows the table");
                assert!(t.rect.x >= last.0 - 0.01, "columns advance to the right");
                last = (t.rect.x, i);
            }
            // Every line of a group sits in the group's column.
            for q in &p.layout.placed {
                let title = titles.iter().find(|t| t.group == q.group).unwrap();
                assert_eq!(q.rect.x, title.rect.x);
            }
        }
    }

    #[test]
    fn the_height_decides_the_scroll() {
        let mut p = small();
        let tall = p.content_height();
        p.set_size(p.width, tall + 100.0);
        assert_eq!(p.max_scroll(), 0.0);
        p.set_size(p.width, 200.0);
        assert!((p.max_scroll() - (tall - 200.0)).abs() < 0.01);
        p.scroll_key(Scroll::End);
        assert_eq!(p.scroll, p.max_scroll());
        p.set_size(p.width, tall + 100.0);
        assert_eq!(p.scroll, 0.0, "a taller panel pulls the scroll back");
    }

    #[test]
    fn narrower_widths_use_fewer_columns() {
        strings::set_language(strings::Lang::En);
        let wide = ShortcutsPanel::new(1000.0, 800.0, &fake);
        let narrow = ShortcutsPanel::new(400.0, 800.0, &fake);
        assert_eq!(wide.columns(), 3);
        assert_eq!(narrow.columns(), 1);
        let mut p = ShortcutsPanel::new(1000.0, 800.0, &fake);
        p.set_size(400.0, 800.0);
        assert_eq!(p.columns(), 1);
    }

    #[test]
    fn keys_scroll_and_close() {
        let mut p = small();
        p.key(PanelKey::Down);
        assert_eq!(p.scroll, LINE);
        p.key(PanelKey::Up);
        assert_eq!(p.scroll, 0.0);
        p.scroll_key(Scroll::Page(1));
        assert!(p.scroll > LINE);
        p.scroll_key(Scroll::End);
        assert_eq!(p.scroll, p.max_scroll());
        p.scroll_key(Scroll::Home);
        assert_eq!(p.scroll, 0.0);
        assert!(!p.focus_visible);
        assert_eq!(p.key(PanelKey::Tab { backwards: false }), Outcome::None);
        assert!(p.focus_visible, "the ring appears after keyboard use");
        assert_eq!(p.key(PanelKey::Activate), Outcome::Close);
    }

    #[test]
    fn hit_testing_finds_the_close_button_only() {
        let mut p = small();
        let (cx, cy) = p.close_rect().center();
        assert_eq!(p.hit(cx, cy), Some(Part::Close));
        assert_eq!(p.hit(30.0, 200.0), None);
        p.scroll_by(1000.0);
        assert_eq!(
            p.hit(cx, cy),
            Some(Part::Close),
            "the button does not scroll away"
        );
        p.focus_visible = true;
        assert_eq!(p.click(Part::Close), Outcome::Close);
        assert!(!p.focus_visible, "a click hides the ring");
    }

    #[test]
    fn items_follow_the_scroll_and_read_in_order() {
        let mut p = small();
        let items = p.items();
        assert_eq!(
            items[0],
            Item {
                name: "Playback".into(),
                is_title: true,
                rect: items[0].rect
            }
        );
        assert!(items[1].name.starts_with("Space or K"));
        let before = items[1].rect.y;
        p.scroll_by(100.0);
        assert_eq!(p.items()[1].rect.y, before - 100.0);
        assert_eq!(
            items.iter().filter(|i| i.is_title).count(),
            Topic::ALL.len()
        );
        assert!(
            items
                .iter()
                .filter(|i| !i.is_title)
                .all(|i| i.name.contains(": "))
        );
    }

    #[test]
    fn keys_sit_right_of_the_description_and_long_lists_drop_below() {
        strings::set_language(strings::Lang::En);
        let groups = groups_from(input::BINDINGS);
        let col = 293.0;
        let play = layout_entry(entry(&groups, "Play / pause"), col, &fake);
        assert_eq!(play.height, ENTRY_H);
        assert_eq!(play.chips.len(), 2);
        assert_eq!(play.slashes.len(), 1);
        assert!(
            play.chips.iter().all(|(_, r)| r.x >= play.desc.right()),
            "keys do not overlap the description"
        );
        let last = play.chips.last().unwrap().1;
        assert!(
            (last.right() - col).abs() < 0.01,
            "keys end at the column edge"
        );
        assert!(
            play.chips
                .iter()
                .all(|(_, r)| (r.y + r.h / 2.0 - ENTRY_H / 2.0).abs() < 0.01),
            "keys are centred"
        );
        let turn = layout_entry(entry(&groups, "Turn the view"), col, &fake);
        assert!(turn.height > ENTRY_H);
        assert_eq!(turn.desc.y, 0.0, "the description stays on the first line");
        assert!(
            turn.chips
                .iter()
                .all(|(_, r)| r.y >= DESC_H && r.x >= 0.0 && r.right() <= col + 0.01)
        );
        let lines: std::collections::BTreeSet<i32> =
            turn.chips.iter().map(|(_, r)| r.y as i32).collect();
        assert!(lines.len() >= 2);
        for y in lines {
            let right = turn
                .chips
                .iter()
                .filter(|(_, r)| r.y as i32 == y)
                .map(|(_, r)| r.right())
                .fold(0.0, f32::max);
            assert!(
                (right - col).abs() < 0.01,
                "every key line is right-aligned"
            );
        }
    }

    #[test]
    fn wide_descriptions_widen_the_columns() {
        strings::set_language(strings::Lang::En);
        let long = |t: &str, f: Face| {
            if f == Face::Desc && t.len() > 8 {
                400.0
            } else {
                fake(t, f)
            }
        };
        let p = ShortcutsPanel::new(1000.0, 800.0, &long);
        assert_eq!(
            p.columns(),
            2,
            "a 400 dip description leaves room for two columns only"
        );
    }

    #[test]
    fn partitioning_balances_columns() {
        assert_eq!(partition(&[10.0, 10.0, 10.0, 10.0], 2), vec![0..2, 2..4]);
        assert_eq!(partition(&[30.0, 10.0, 10.0], 2), vec![0..1, 1..3]);
        assert_eq!(partition(&[10.0], 3), vec![0..1]);
        assert_eq!(partition(&[10.0, 10.0, 10.0], 1), vec![0..3]);
    }

    #[test]
    fn every_key_of_the_table_appears_in_the_panel() {
        strings::set_language(strings::Lang::En);
        let panel = small();
        for b in input::BINDINGS {
            let group = panel
                .groups
                .iter()
                .find(|g| g.title == b.topic.title())
                .unwrap_or_else(|| panic!("no group for {b:?}"));
            let entry = group
                .entries
                .iter()
                .find(|e| e.description == strings::text(b.text))
                .unwrap_or_else(|| panic!("no entry for {b:?}"));
            assert!(
                entry.alternatives.contains(&input::caps(b, false)),
                "{b:?} is missing from {entry:?}"
            );
            assert!(entry.spoken.contains(&input::caps(b, true).join("+")));
        }
        // And the panel draws exactly what the groups hold: one placed line per title and entry.
        let lines: usize = panel.groups.iter().map(|g| 1 + g.entries.len()).sum();
        assert_eq!(panel.items().len(), lines);
    }

    /// Draws the panel over a stand-in for a video into PNG files, to look at it: needs a display,
    /// so it only runs on request (`cargo test render_png -- --ignored`, in the GNOME session).
    /// The files go to `LANTERNA_PANEL_PNG` (a folder, default `/tmp`).
    #[test]
    #[ignore = "needs a display; writes PNG files"]
    fn render_png() {
        use gtk::prelude::*;
        use std::cell::RefCell;

        gtk::init().expect("a display");
        strings::set_language(strings::Lang::En);
        let widget: gtk::Widget = gtk::DrawingArea::new().upcast();
        let dir = std::env::var("LANTERNA_PANEL_PNG").unwrap_or_else(|_| "/tmp".into());
        for (w, h) in [(1280.0_f32, 720.0_f32), (800.0, 480.0)] {
            let at = super::super::layout::panel_rect(w, h, 47.0, ShortcutsPanel::width_for(w));
            let measure = |t: &str, f: Face| match f {
                Face::Cap => super::super::paint::text_width(&widget, t, Font::BUTTON),
                Face::Desc => super::super::paint::text_width(&widget, t, Font::NOTE),
            };
            let panel = ShortcutsPanel::new(at.w, at.h, &measure);
            let snap = gtk::Snapshot::new();
            let backdrop = gtk::gdk::RGBA::new(0.35, 0.45, 0.55, 1.0);
            snap.append_color(&backdrop, &gtk::graphene::Rect::new(0.0, 0.0, w, h));
            let cache = RefCell::new(super::super::paint::Cache::new());
            let p = Painter::new(&snap, &widget, &cache);
            p.glass(at, theme::SETTINGS_RADIUS, theme::SETTINGS_BG);
            p.translate(at.x, at.y);
            panel.draw(&p);
            let node = snap.to_node().expect("something was drawn");
            let renderer = gtk::gsk::CairoRenderer::new();
            renderer.realize(None::<&gtk::gdk::Surface>).unwrap();
            let texture = renderer.render_texture(&node, None);
            texture
                .save_to_png(format!("{dir}/shortcuts-{}x{}.png", w as i32, h as i32))
                .unwrap();
            renderer.unrealize();
        }
    }
}
