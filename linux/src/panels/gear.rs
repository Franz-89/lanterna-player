//! The gear panel: a small glass panel above the bar's gear button with the speed, the subtitles, the
//! audio track and the chapters, each on its own sub-page. Port of
//! windows/src/panels/gear/gear_panel.rs: the same rows, sizes and keyboard model. Pure apart from
//! `draw`, so the navigation, the layout and the keys are unit tested.

use std::ops::Range;

use lanterna_core::input::Platform;
pub use lanterna_core::menu::{GearPage, GearRow, GearRowKind};
use lanterna_core::menu::{gear_page, gear_page_applies};

use super::about::Scroll;
use crate::controls::layout::Rect;
use crate::draw::icons::Icon;
use crate::input::text_of;
use crate::menus::{Action, MenuState};
use crate::theme;

mod draw;
mod layout;
pub(crate) mod ui;

/// Pixels scrolled per wheel notch or line key.
const WHEEL_STEP: f32 = 48.0;
const HEADER_TOP: f32 = 4.0;
const HEADER_GAP: f32 = 4.0;
const DIVIDER_H: f32 = 9.0;
const ROW_RADIUS: f32 = 10.0;

fn row_height(row: &GearRow) -> f32 {
    if row.is_divider() {
        DIVIDER_H
    } else {
        theme::GEAR_ROW_H
    }
}

/// The icon of the row that opens `page`; a page without one lines its label up with the others.
fn page_icon(page: GearPage) -> Option<Icon> {
    match page {
        GearPage::Speed => Some(Icon::Speed),
        GearPage::Subtitles => Some(Icon::ClosedCaption),
        GearPage::Audio => Some(Icon::GraphicEq),
        GearPage::Chapters => Some(Icon::FormatListBulleted),
        GearPage::Sleep => Some(Icon::Bedtime),
        GearPage::Rotate => Some(Icon::RotateRight),
        GearPage::View360 => Some(Icon::View360),
        GearPage::SlideshowInterval => Some(Icon::Timer),
        GearPage::Root | GearPage::SecondarySubtitles => None,
    }
}

fn build_view(page: GearPage, s: &MenuState) -> (Option<String>, Vec<GearRow>) {
    gear_page(page, s, Platform::Linux, &text_of)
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshResult {
    Unchanged,
    Updated,
    StructureChanged,
}

pub struct GearPanel {
    pub view: GearPage,
    pub title: Option<String>,
    pub items: Vec<GearRow>,
    /// The file the panel was built for.
    pub loaded_at: Option<u64>,
    offsets: Vec<f32>,
    pub max_height: f32,
    pub scroll: f32,
    pub hot: Option<Part>,
    pub pressed: Option<Part>,
    pub focus: Stop,
    pub focus_visible: bool,
}

impl GearPanel {
    pub fn new(
        state: &MenuState,
        max_height: f32,
        loaded_at: Option<u64>,
        focus_visible: bool,
    ) -> Self {
        let (title, items) = build_view(GearPage::Root, state);
        let mut panel = Self {
            view: GearPage::Root,
            title,
            items: Vec::new(),
            loaded_at,
            offsets: Vec::new(),
            max_height,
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

    /// True when the open file changed or closed since the panel was opened.
    pub fn is_stale(&self, current: Option<u64>) -> bool {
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
        if !gear_page_applies(self.view, state, Platform::Linux)
            && let Some(parent) = self.view.parent()
        {
            self.switch_view(parent, state, Some(self.view));
            return RefreshResult::StructureChanged;
        }
        let (title, items) = build_view(self.view, state);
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
        let (title, items) = build_view(view, state);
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
}

#[cfg(test)]
mod tests;
