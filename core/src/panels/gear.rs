//! The gear panel: the quick settings over the bar, a root list whose rows open pages in place. The rows are the
//! menu's ([`gear_page`]).

use std::ops::Range;

use super::{Scroll, TextOf, WHEEL_STEP, clamp_scroll, scroll_key_offset, step_stop};
use crate::controls::Rect;
use crate::input::Platform;
use crate::menu::{Action, GearPage, GearRow, GearRowKind, MenuState};
use crate::menu::{gear_page, gear_page_applies};
use crate::theme::{GEAR_GAP, GEAR_MAX_H_FRACTION, GEAR_PAD, GEAR_ROW_H, GEAR_W, SETTINGS_INSET};

const HEADER_TOP: f32 = 4.0;
const HEADER_GAP: f32 = 4.0;
const DIVIDER_H: f32 = 9.0;

fn row_height(row: &GearRow) -> f32 {
    if row.is_divider() {
        DIVIDER_H
    } else {
        GEAR_ROW_H
    }
}

/// A clickable part of the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Back,
    Item(usize),
}

/// A place the keyboard can be on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Back,
    Item(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GearKey {
    Up,
    Down,
    Left,
    Right,
    Back,
    Escape,
    Tab { backwards: bool },
    Activate,
    Scroll(Scroll),
}

/// What a click or a key asks of the app.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    None,
    Close,
    /// The page changed: the screen reader is told.
    Navigated,
    Pick(Action),
    /// A switch of a model's layers: do it and keep the panel open (the app refreshes the rows).
    Switch(Action),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshResult {
    Unchanged,
    Updated,
    StructureChanged,
}

/// `Load` names the file the panel was built for, in the way the app names its loads.
pub struct GearPanel<Load> {
    platform: Platform,
    text: TextOf,
    pub view: GearPage,
    pub title: Option<String>,
    pub items: Vec<GearRow>,
    /// The file the panel was built for.
    pub loaded_at: Option<Load>,
    offsets: Vec<f32>,
    pub max_height: f32,
    /// `GEAR_W`, or less in a window too narrow for it (`gear_width`).
    pub width: f32,
    pub scroll: f32,
    pub hot: Option<Part>,
    pub pressed: Option<Part>,
    pub focus: Stop,
    pub focus_visible: bool,
}

impl<Load: Copy + PartialEq> GearPanel<Load> {
    pub fn new(
        platform: Platform,
        text: TextOf,
        state: &MenuState,
        max_height: f32,
        loaded_at: Option<Load>,
        focus_visible: bool,
    ) -> Self {
        let (title, items) = gear_page(GearPage::Root, state, platform, &text);
        let mut panel = Self {
            platform,
            text,
            view: GearPage::Root,
            title,
            items: Vec::new(),
            loaded_at,
            offsets: Vec::new(),
            max_height,
            width: GEAR_W,
            scroll: 0.0,
            hot: None,
            pressed: None,
            focus: Stop::Item(0),
            focus_visible,
        };
        panel.set_items(items);
        panel.focus = panel.default_focus(None);
        panel.scroll_to_focus();
        panel
    }

    /// The title and the rows of a page.
    pub fn page(&self, page: GearPage, state: &MenuState) -> (Option<String>, Vec<GearRow>) {
        gear_page(page, state, self.platform, &self.text)
    }

    /// True when the open file changed or closed since the panel was opened.
    pub fn is_stale(&self, current: Option<Load>) -> bool {
        self.loaded_at != current
    }

    pub fn set_max_height(&mut self, max_height: f32) {
        let max_height = max_height.max(0.0);
        if self.max_height != max_height {
            self.max_height = max_height;
            self.scroll = self.scroll.clamp(0.0, self.max_scroll());
            self.scroll_to_focus();
        }
    }

    /// Rebuilds the rows from the player's state, keeping the focus on the same row when it is
    /// still there.
    pub fn refresh(&mut self, state: &MenuState) -> RefreshResult {
        if !gear_page_applies(self.view, state, self.platform)
            && let Some(parent) = self.view.parent()
        {
            self.switch_view(parent, state, Some(self.view));
            return RefreshResult::StructureChanged;
        }
        let (title, items) = self.page(self.view, state);
        if title == self.title && items == self.items {
            return RefreshResult::Unchanged;
        }
        let structure_changed = self.items.len() != items.len()
            || self
                .items
                .iter()
                .zip(&items)
                .any(|(a, b)| a.key() != b.key());
        let previous_focus = self.focus;
        let focused_key = match self.focus {
            Stop::Item(i) => self.items.get(i).and_then(GearRow::key),
            Stop::Back => None,
        };
        let same_target = |part| match part {
            Part::Back => true,
            Part::Item(i) => self
                .items
                .get(i)
                .zip(items.get(i))
                .is_some_and(|(old, new)| {
                    new.is_interactive() && old.key() == new.key() && old.label == new.label
                }),
        };
        self.hot = self.hot.filter(|&p| same_target(p));
        self.pressed = self.pressed.filter(|&p| same_target(p));
        self.title = title;
        self.set_items(items);
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
        if let Some(key) = focused_key {
            self.focus = self
                .items
                .iter()
                .position(|item| item.key() == Some(key))
                .filter(|&i| self.items[i].is_interactive())
                .map_or_else(|| self.default_focus(None), Stop::Item);
        }
        if self.focus_visible && (structure_changed || self.focus != previous_focus) {
            self.scroll_to_focus();
        }
        if structure_changed {
            RefreshResult::StructureChanged
        } else {
            RefreshResult::Updated
        }
    }

    fn set_items(&mut self, items: Vec<GearRow>) {
        self.offsets.clear();
        self.offsets.push(0.0);
        let mut height = 0.0;
        for item in &items {
            height += row_height(item);
            self.offsets.push(height);
        }
        self.items = items;
    }

    fn stop_valid(&self, stop: Stop) -> bool {
        match stop {
            Stop::Back => self.view != GearPage::Root,
            Stop::Item(i) => self.items.get(i).is_some_and(GearRow::is_interactive),
        }
    }

    fn default_focus(&self, target_child: Option<GearPage>) -> Stop {
        if let Some(child) = target_child
            && let Some(i) = self
                .items
                .iter()
                .position(|it| it.is_interactive() && it.page() == Some(child))
        {
            return Stop::Item(i);
        }
        if self.view != GearPage::Root
            && let Some(i) = self
                .items
                .iter()
                .position(|it| it.is_interactive() && it.checked() == Some(true))
        {
            return Stop::Item(i);
        }
        if let Some(i) = self.items.iter().position(GearRow::is_interactive) {
            Stop::Item(i)
        } else if self.view != GearPage::Root {
            Stop::Back
        } else {
            Stop::Item(0)
        }
    }

    fn switch_view(&mut self, view: GearPage, state: &MenuState, focus_child: Option<GearPage>) {
        let (title, items) = self.page(view, state);
        self.view = view;
        self.title = title;
        self.set_items(items);
        self.scroll = 0.0;
        self.hot = None;
        self.pressed = None;
        self.focus = self.default_focus(focus_child);
        self.scroll_to_focus();
    }

    pub fn open_subpanel(&mut self, target: GearPage, state: &MenuState) {
        self.switch_view(target, state, None);
    }

    pub fn go_back(&mut self, state: &MenuState) -> bool {
        let Some(parent) = self.view.parent() else {
            return false;
        };
        let child = self.view;
        self.switch_view(parent, state, Some(child));
        true
    }

    /// Goes back from `page` to the one that opens it, whatever page shows.
    pub fn close_page(&mut self, page: GearPage, state: &MenuState) -> Outcome {
        let Some(parent) = page.parent() else {
            return Outcome::None;
        };
        self.switch_view(parent, state, Some(page));
        Outcome::Navigated
    }

    fn activate_stop(&mut self, stop: Stop, state: &MenuState) -> Outcome {
        match stop {
            Stop::Back => {
                if self.go_back(state) {
                    Outcome::Navigated
                } else {
                    Outcome::None
                }
            }
            Stop::Item(i) => {
                let Some(item) = self.items.get(i).filter(|it| it.is_interactive()).cloned() else {
                    return Outcome::None;
                };
                match item.kind {
                    GearRowKind::Page { target, .. } => {
                        self.open_subpanel(target, state);
                        Outcome::Navigated
                    }
                    GearRowKind::Action {
                        action: action @ Action::ToggleModelLayer(_),
                        ..
                    } => Outcome::Switch(action),
                    GearRowKind::Action { action, .. } => Outcome::Pick(action),
                    GearRowKind::Divider => Outcome::None,
                }
            }
        }
    }

    pub fn click(&mut self, part: Part, state: &MenuState) -> Outcome {
        self.focus_visible = false;
        match part {
            Part::Back => self.activate_stop(Stop::Back, state),
            Part::Item(i) => {
                if self.items.get(i).is_some_and(GearRow::is_interactive) {
                    self.focus = Stop::Item(i);
                    self.activate_stop(Stop::Item(i), state)
                } else {
                    Outcome::None
                }
            }
        }
    }

    pub fn key(&mut self, key: GearKey, state: &MenuState) -> Outcome {
        self.focus_visible = true;
        match key {
            GearKey::Scroll(s) => {
                self.scroll_key(s);
                Outcome::None
            }
            GearKey::Escape => {
                if self.go_back(state) {
                    Outcome::Navigated
                } else {
                    Outcome::Close
                }
            }
            GearKey::Left | GearKey::Back => {
                if self.go_back(state) {
                    Outcome::Navigated
                } else {
                    Outcome::None
                }
            }
            GearKey::Right if self.focus == Stop::Back => Outcome::None,
            GearKey::Right | GearKey::Activate => self.activate_stop(self.focus, state),
            GearKey::Up => {
                self.move_focus(-1);
                Outcome::None
            }
            GearKey::Down => {
                self.move_focus(1);
                Outcome::None
            }
            GearKey::Tab { backwards } => {
                self.move_focus(if backwards { -1 } else { 1 });
                Outcome::None
            }
        }
    }

    pub fn view_top(&self) -> f32 {
        if self.view == GearPage::Root {
            GEAR_PAD
        } else {
            HEADER_TOP + GEAR_ROW_H + 1.0 + HEADER_GAP
        }
    }

    pub fn content_height(&self) -> f32 {
        let items_h = self.offsets.last().copied().unwrap_or_default();
        self.view_top() + items_h + GEAR_PAD
    }

    pub fn height(&self) -> f32 {
        self.content_height().min(self.max_height).max(0.0)
    }

    pub fn viewport_height(&self) -> f32 {
        (self.height() - self.view_top() - GEAR_PAD).max(0.0)
    }

    pub fn max_scroll(&self) -> f32 {
        (self.content_height() - self.height()).max(0.0)
    }

    pub fn scroll_by(&mut self, delta: f32) {
        self.scroll = clamp_scroll(self.scroll, delta, self.max_scroll());
    }

    pub fn scroll_key(&mut self, key: Scroll) {
        let (view, max) = (self.viewport_height(), self.max_scroll());
        self.scroll = scroll_key_offset(self.scroll, key, view, max, WHEEL_STEP);
    }

    pub fn back_rect(&self) -> Option<Rect> {
        (self.view != GearPage::Root).then(|| {
            Rect::new(
                GEAR_PAD,
                HEADER_TOP,
                self.width - 2.0 * GEAR_PAD,
                GEAR_ROW_H,
            )
        })
    }

    pub fn item_rect(&self, index: usize) -> Rect {
        let y_off = self.offsets[index];
        let h = self.items.get(index).map_or(0.0, row_height);
        Rect::new(
            GEAR_PAD,
            self.view_top() + y_off - self.scroll,
            self.width - 2.0 * GEAR_PAD,
            h,
        )
    }

    /// Visible rectangle of item `index` clipped to the scroll viewport, or `None` when scrolled
    /// offscreen.
    pub fn visible_item_rect(&self, index: usize) -> Option<Rect> {
        let item = self.items.get(index)?;
        if item.is_divider() {
            return None;
        }
        let r = self.item_rect(index);
        let top = r.y.max(self.view_top());
        let bottom = r.bottom().min(self.height() - GEAR_PAD);
        (bottom > top).then(|| Rect::new(r.x, top, r.w, bottom - top))
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Part> {
        if let Some(back) = self.back_rect()
            && back.contains(x, y)
        {
            return Some(Part::Back);
        }
        let view_top = self.view_top();
        let view_bottom = self.height() - GEAR_PAD;
        if y < view_top || y >= view_bottom {
            return None;
        }
        let offset = y - view_top + self.scroll;
        let i = self
            .offsets
            .partition_point(|&top| top <= offset)
            .saturating_sub(1);
        self.items
            .get(i)
            .filter(|item| item.is_interactive() && self.item_rect(i).contains(x, y))
            .map(|_| Part::Item(i))
    }

    pub fn visible_range(&self) -> Range<usize> {
        let start = self
            .offsets
            .partition_point(|&top| top <= self.scroll)
            .saturating_sub(1);
        let end = self
            .offsets
            .partition_point(|&top| top < self.scroll + self.viewport_height());
        start..end.min(self.items.len())
    }

    pub fn stops(&self) -> Vec<Stop> {
        let mut out = Vec::new();
        if self.view != GearPage::Root {
            out.push(Stop::Back);
        }
        for (i, item) in self.items.iter().enumerate() {
            if item.is_interactive() {
                out.push(Stop::Item(i));
            }
        }
        out
    }

    fn scroll_to_focus(&mut self) {
        if let Stop::Item(i) = self.focus
            && i < self.items.len()
        {
            let y_off: f32 = self.items[..i].iter().map(row_height).sum();
            let h = row_height(&self.items[i]);
            let top = self.view_top() + y_off;
            let view_top = self.view_top();
            let view_bottom = self.height() - GEAR_PAD;
            if top - self.scroll < view_top {
                self.scroll = top - view_top;
            } else if top + h - self.scroll > view_bottom {
                self.scroll = top + h - view_bottom;
            }
            self.scroll = self.scroll.clamp(0.0, self.max_scroll());
        }
    }

    fn move_focus(&mut self, delta: i32) {
        let Some(stop) = step_stop(&self.stops(), self.focus, delta) else {
            return;
        };
        self.focus = stop;
        self.focus_visible = true;
        self.scroll_to_focus();
    }

    pub fn focus_stop(&mut self, stop: Stop) -> bool {
        if !self.stop_valid(stop) {
            return false;
        }
        self.focus = stop;
        self.focus_visible = true;
        self.scroll_to_focus();
        true
    }
}

/// Tallest the gear panel may be: a part of the window, and never up into what is above the video
/// (`top`) or the inset above the top of the bar (`bar_top`).
pub fn gear_max_height(client_h: f32, bar_top: f32, top: f32) -> f32 {
    let room = (bar_top - GEAR_GAP - top - SETTINGS_INSET).max(0.0);
    (client_h * GEAR_MAX_H_FRACTION).min(room)
}

/// Width of the gear panel in a window `client_w` wide: the usual one, less the room the insets
/// take when the window is narrower.
pub fn gear_width(client_w: f32) -> f32 {
    GEAR_W.min((client_w - 2.0 * SETTINGS_INSET).max(0.0))
}

/// Where the gear panel sits: a gap above the bar and aligned to the bar's right edge, kept
/// an inset from the window edges and below what is above the video (`top`).
pub fn gear_rect(client_w: f32, bar: Rect, top: f32, height: f32) -> Rect {
    let w = gear_width(client_w);
    let inset = SETTINGS_INSET;
    let x = (bar.right() - w).clamp(inset, (client_w - inset - w).max(inset));
    let y = (bar.y - GEAR_GAP - height).max(top + inset);
    Rect::new(x, y, w, height)
}

#[cfg(test)]
mod tests;
