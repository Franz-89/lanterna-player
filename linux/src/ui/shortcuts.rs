//! The keyboard shortcuts panel (F1, Ctrl+?): the bindings of `input::BINDINGS` listed by topic. It
//! takes the side slot of the settings and the about panel and scrolls when the list does not fit.
//! It is generated from the same table that maps the keys (windows/src/ui/shortcuts_panel.rs is the
//! model), so a shortcut that works is always listed. Like the other panels it knows nothing about
//! windows: the window feeds it the size and performs what it asks for.

use super::layout::Rect;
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

/// A shortcut line: the keys of every binding that does the same thing, and what they do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Each alternative is one chord: `["Ctrl", "O"]`.
    pub alternatives: Vec<Vec<String>>,
    pub description: String,
    /// "Ctrl+O: Open file", for assistive technology.
    pub spoken: String,
}

impl Entry {
    /// The keys as drawn: "Ctrl+O", alternatives separated by " / ".
    pub fn keys(&self) -> String {
        self.alternatives
            .iter()
            .map(|chord| chord.join("+"))
            .collect::<Vec<_>>()
            .join(" / ")
    }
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
            // Keys on the same physical key (`+` and `=`) look the same: list them once.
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

/// One line of the list, flattened from the groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    Heading(usize),
    Entry(usize, usize),
}

const HEADING_H: f32 = 34.0;
const HEADING_GAP: f32 = 12.0;
const ENTRY_H: f32 = 48.0;
const TOP_PAD: f32 = 4.0;
const BOTTOM_PAD: f32 = 16.0;
const LINE: f32 = 48.0;

pub struct ShortcutsPanel {
    pub groups: Vec<Group>,
    pub scroll: f32,
    pub height: f32,
    pub hot: Option<Part>,
    pub pressed: Option<Part>,
    /// The close button shows the keyboard focus ring.
    pub focus_visible: bool,
}

impl ShortcutsPanel {
    /// The panel for the whole key table.
    pub fn new(height: f32) -> ShortcutsPanel {
        ShortcutsPanel::with_groups(groups_from(input::BINDINGS), height)
    }

    pub fn with_groups(groups: Vec<Group>, height: f32) -> ShortcutsPanel {
        ShortcutsPanel {
            groups,
            scroll: 0.0,
            height,
            hot: None,
            pressed: None,
            focus_visible: false,
        }
    }

    pub fn inner_w() -> f32 {
        theme::SETTINGS_W - 2.0 * theme::SETTINGS_PAD
    }

    pub fn close_rect() -> Rect {
        Rect::new(
            theme::SETTINGS_W - theme::SETTINGS_PAD - 36.0,
            18.0,
            36.0,
            36.0,
        )
    }

    /// The lines in order, each with its unscrolled top (panel-local) and height.
    pub fn lines(&self) -> Vec<(Line, f32, f32)> {
        let mut out = Vec::new();
        let mut y = theme::SETTINGS_HEADER_H + TOP_PAD;
        for (g, group) in self.groups.iter().enumerate() {
            if g > 0 {
                y += HEADING_GAP;
            }
            out.push((Line::Heading(g), y, HEADING_H));
            y += HEADING_H;
            for e in 0..group.entries.len() {
                out.push((Line::Entry(g, e), y, ENTRY_H));
                y += ENTRY_H;
            }
        }
        out
    }

    pub fn content_height(&self) -> f32 {
        self.lines()
            .last()
            .map_or(theme::SETTINGS_HEADER_H, |(_, y, h)| y + h)
            + BOTTOM_PAD
    }

    pub fn max_scroll(&self) -> f32 {
        (self.content_height() - self.height).max(0.0)
    }

    pub fn set_height(&mut self, height: f32) {
        self.height = height;
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    pub fn scroll_by(&mut self, delta: f32) {
        self.scroll = (self.scroll + delta).clamp(0.0, self.max_scroll());
    }

    pub fn scroll_key(&mut self, s: Scroll) {
        let view = (self.height - theme::SETTINGS_HEADER_H - 8.0).max(0.0);
        match s {
            Scroll::Line(d) => self.scroll_by(d as f32 * LINE),
            Scroll::Page(d) => self.scroll_by(d as f32 * (view - LINE).max(LINE)),
            Scroll::Home => self.scroll = 0.0,
            Scroll::End => self.scroll = self.max_scroll(),
        }
    }

    /// Rectangle of a line, scrolled.
    pub fn line_rect(&self, top: f32, h: f32) -> Rect {
        Rect::new(theme::SETTINGS_PAD, top - self.scroll, Self::inner_w(), h)
    }

    /// True when a scrolled rectangle shows at least partly under the header.
    pub fn is_visible(&self, r: Rect) -> bool {
        r.bottom() > theme::SETTINGS_HEADER_H && r.y < self.height - 8.0
    }

    /// The text a screen reader says for each line, in order: headings, then their shortcuts.
    pub fn spoken_lines(&self) -> Vec<String> {
        self.lines()
            .into_iter()
            .map(|(line, _, _)| match line {
                Line::Heading(g) => self.groups[g].title.clone(),
                Line::Entry(g, e) => self.groups[g].entries[e].spoken.clone(),
            })
            .collect()
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Part> {
        Self::close_rect().contains(x, y).then_some(Part::Close)
    }

    pub fn click(&mut self, _part: Part) -> Outcome {
        self.focus_visible = false;
        Outcome::Close
    }

    /// Handles a key: the arrows scroll the list, Space and Enter press the close button (the only
    /// control), Tab has nowhere else to go.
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn english() {
        strings::set_language(strings::Lang::En);
    }

    #[test]
    fn every_key_of_the_table_appears_in_the_panel() {
        english();
        let panel = ShortcutsPanel::new(600.0);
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
            let spoken = input::caps(b, true).join("+");
            assert!(entry.spoken.contains(&spoken), "{b:?} is not spoken");
        }
    }

    #[test]
    fn it_lists_every_topic_in_order_and_shares_lines_between_equal_bindings() {
        english();
        let groups = groups_from(input::BINDINGS);
        let titles: Vec<&str> = groups.iter().map(|g| g.title.as_str()).collect();
        let wanted: Vec<&str> = Topic::ALL.iter().map(|t| t.title()).collect();
        assert_eq!(titles, wanted);
        let playback = &groups[0].entries[0];
        assert_eq!(playback.description, "Play / pause");
        assert_eq!(playback.keys(), "Space / K");
        assert_eq!(playback.spoken, "Space or K: Play / pause");
        let zoom = groups
            .iter()
            .flat_map(|g| &g.entries)
            .find(|e| e.description == "Zoom in")
            .unwrap();
        assert_eq!(
            zoom.alternatives,
            vec![vec!["Ctrl".to_string(), "+".into()]]
        );
        let panel = groups
            .iter()
            .flat_map(|g| &g.entries)
            .find(|e| e.description == "Keyboard shortcuts")
            .unwrap();
        assert_eq!(panel.keys(), "F1 / Ctrl+?");
    }

    #[test]
    fn the_height_decides_the_scroll() {
        english();
        let mut p = ShortcutsPanel::new(10_000.0);
        assert_eq!(p.max_scroll(), 0.0);
        p.set_height(300.0);
        assert!(p.max_scroll() > 0.0);
        p.scroll_key(Scroll::End);
        assert_eq!(p.scroll, p.max_scroll());
        p.set_height(10_000.0);
        assert_eq!(p.scroll, 0.0, "the scroll follows the new extent");
    }

    #[test]
    fn keys_scroll_and_close() {
        english();
        let mut p = ShortcutsPanel::new(300.0);
        assert_eq!(p.key(PanelKey::Down), Outcome::None);
        assert!(p.scroll > 0.0);
        assert_eq!(p.key(PanelKey::Up), Outcome::None);
        assert_eq!(p.scroll, 0.0);
        assert_eq!(p.key(PanelKey::Activate), Outcome::Close);
        assert_eq!(p.hit(1.0, 1.0), None);
        let (cx, cy) = ShortcutsPanel::close_rect().center();
        assert_eq!(p.hit(cx, cy), Some(Part::Close));
        assert_eq!(p.click(Part::Close), Outcome::Close);
    }

    #[test]
    fn lines_follow_the_groups_in_order() {
        english();
        let p = ShortcutsPanel::new(600.0);
        let lines = p.lines();
        let entries: usize = p.groups.iter().map(|g| g.entries.len()).sum();
        assert_eq!(lines.len(), p.groups.len() + entries);
        assert_eq!(p.spoken_lines().len(), lines.len());
        assert!(lines.windows(2).all(|w| w[0].1 + w[0].2 <= w[1].1));
        assert_eq!(lines[0].0, Line::Heading(0));
    }
}
