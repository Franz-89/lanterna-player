//! Pure model, navigation state machine, layout, hit testing and drawing of the gear panel.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::Instant;

use lanterna_core::input::Platform;
pub use lanterna_core::menu::{GearPage, GearRow, GearRowKind};
use lanterna_core::menu::{GearRowKey, gear_page, gear_page_applies};

use crate::draw::gfx::{Canvas, Result};
use crate::draw::icons::Icon;
use crate::input::text_of;
use crate::menus::menu::{Action, MenuState};
use crate::panels::overlay_draw::{draw_clipped, draw_scrollbar};
use crate::panels::scroll::{Scroll, clamp_scroll, scroll_key_offset};
use crate::panels::settings::settings_ui::WHEEL_STEP;
use crate::platform::util::Rect;
use crate::theme;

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

/// Runtime IDs stay unique even when an assistive client holds providers after the panel closes.
fn next_provider_id() -> i32 {
    static NEXT: AtomicI32 = AtomicI32::new(20_000);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Back,
    Item(usize),
}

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

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    None,
    Close,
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
    pub loaded_at: Option<Instant>,
    offsets: Vec<f32>,
    providers: HashMap<(GearPage, GearRowKey), i32>,
    ids: Vec<Option<i32>>,
    indices: HashMap<i32, usize>,
    pub back_id: i32,
    pub owners: Vec<(i32, GearRow)>,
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
        loaded_at: Option<Instant>,
        focus_visible: bool,
    ) -> Self {
        let (title, items) = build_view(GearPage::Root, state);
        let mut panel = Self {
            view: GearPage::Root,
            title,
            items: Vec::new(),
            loaded_at,
            offsets: Vec::new(),
            providers: HashMap::new(),
            ids: Vec::new(),
            indices: HashMap::new(),
            back_id: next_provider_id(),
            owners: Vec::new(),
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
    pub fn is_stale(&self, current_loaded_at: Option<Instant>) -> bool {
        self.loaded_at != current_loaded_at
    }

    pub fn set_max_height(&mut self, max_height: f32) {
        let max_height = max_height.max(0.0);
        if self.max_height != max_height {
            self.max_height = max_height;
            self.scroll = self.scroll.clamp(0.0, self.max_scroll());
            self.scroll_to_focus();
        }
    }

    pub fn refresh(&mut self, state: &MenuState) -> RefreshResult {
        if !gear_page_applies(self.view, state, Platform::Windows)
            && let Some(parent) = self.view.parent()
        {
            self.switch_view(parent, state, Some(self.view));
            return RefreshResult::StructureChanged;
        }
        let owners = self.owners.clone();
        self.update_owners(state);
        let (title, items) = build_view(self.view, state);
        if title == self.title && items == self.items && owners == self.owners {
            return RefreshResult::Unchanged;
        }
        let structure_changed = self.items.len() != items.len()
            || self
                .items
                .iter()
                .zip(&items)
                .any(|(a, b)| a.key() != b.key());
        let previous_focus = self.focus;
        let focused_id = match self.focus {
            Stop::Item(i) => self.item_id(i),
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
        if let Some(id) = focused_id {
            self.focus = self
                .item_index(id)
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
        self.ids.clear();
        self.indices.clear();
        let mut height = 0.0;
        for (index, item) in items.iter().enumerate() {
            height += row_height(item);
            self.offsets.push(height);
            let id = item.key().map(|key| {
                *self
                    .providers
                    .entry((self.view, key))
                    .or_insert_with(next_provider_id)
            });
            self.ids.push(id);
            if let Some(id) = id {
                self.indices.insert(id, index);
            }
        }
        self.providers
            .retain(|(view, _), id| *view != self.view || self.indices.contains_key(id));
        self.items = items;
    }

    pub fn item_id(&self, index: usize) -> Option<i32> {
        self.ids.get(index).copied().flatten()
    }

    pub fn item_index(&self, id: i32) -> Option<usize> {
        self.indices.get(&id).copied()
    }

    fn update_owners(&mut self, state: &MenuState) {
        self.owners.clear();
        let mut child = self.view;
        while let Some(parent) = child.parent() {
            let (_, rows) = build_view(parent, state);
            if let Some(row) = rows.into_iter().find(|row| row.page() == Some(child)) {
                let id = *self
                    .providers
                    .entry((parent, GearRowKey::Page(child)))
                    .or_insert_with(next_provider_id);
                self.owners.push((id, row));
            }
            child = parent;
        }
        self.owners.reverse();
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
        self.back_id = next_provider_id();
        self.update_owners(state);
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

    pub(crate) fn close_subpanel(&mut self, target: GearPage, state: &MenuState) -> Outcome {
        let Some(parent) = target.parent() else {
            return Outcome::None;
        };
        self.switch_view(parent, state, Some(target));
        Outcome::Navigated
    }

    fn view_top(&self) -> f32 {
        if self.view == GearPage::Root {
            theme::GEAR_PAD
        } else {
            HEADER_TOP + theme::GEAR_ROW_H + 1.0 + HEADER_GAP
        }
    }

    pub fn content_height(&self) -> f32 {
        let items_h = self.offsets.last().copied().unwrap_or_default();
        self.view_top() + items_h + theme::GEAR_PAD
    }

    pub fn height(&self) -> f32 {
        self.content_height().min(self.max_height).max(0.0)
    }

    fn viewport_height(&self) -> f32 {
        (self.height() - self.view_top() - theme::GEAR_PAD).max(0.0)
    }

    pub fn max_scroll(&self) -> f32 {
        (self.content_height() - self.height()).max(0.0)
    }

    pub fn scroll_by(&mut self, delta: f32) {
        self.scroll = clamp_scroll(self.scroll, delta, self.max_scroll());
    }

    pub fn scroll_key(&mut self, key: Scroll) {
        self.scroll = scroll_key_offset(
            self.scroll,
            key,
            self.viewport_height(),
            self.max_scroll(),
            WHEEL_STEP,
        );
    }

    pub fn back_rect(&self) -> Option<Rect> {
        (self.view != GearPage::Root).then(|| {
            Rect::new(
                theme::GEAR_PAD,
                HEADER_TOP,
                theme::GEAR_W - 2.0 * theme::GEAR_PAD,
                theme::GEAR_ROW_H,
            )
        })
    }

    pub fn item_rect(&self, index: usize) -> Rect {
        let y_off = self.offsets[index];
        let h = self.items.get(index).map_or(0.0, row_height);
        Rect::new(
            theme::GEAR_PAD,
            self.view_top() + y_off - self.scroll,
            theme::GEAR_W - 2.0 * theme::GEAR_PAD,
            h,
        )
    }

    /// Visible rectangle of item `index` clipped to the scroll viewport, or `None` when scrolled offscreen.
    pub fn visible_item_rect(&self, index: usize) -> Option<Rect> {
        let item = self.items.get(index)?;
        if item.is_divider() {
            return None;
        }
        let r = self.item_rect(index);
        let top = r.y.max(self.view_top());
        let bottom = r.bottom().min(self.height() - theme::GEAR_PAD);
        (bottom > top).then(|| Rect::new(r.x, top, r.w, bottom - top))
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Part> {
        if let Some(back) = self.back_rect()
            && back.contains(x, y)
        {
            return Some(Part::Back);
        }
        let view_top = self.view_top();
        let view_bottom = self.height() - theme::GEAR_PAD;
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

    fn visible_range(&self) -> Range<usize> {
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
            let view_bottom = self.height() - theme::GEAR_PAD;
            if top - self.scroll < view_top {
                self.scroll = top - view_top;
            } else if top + h - self.scroll > view_bottom {
                self.scroll = top + h - view_bottom;
            }
            self.scroll = self.scroll.clamp(0.0, self.max_scroll());
        }
    }

    fn move_focus(&mut self, delta: i32) {
        let stops = self.stops();
        if stops.is_empty() {
            return;
        }
        let at = stops.iter().position(|s| *s == self.focus).unwrap_or(0) as i32;
        let n = stops.len() as i32;
        self.focus = stops[(at + delta).rem_euclid(n) as usize];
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

    fn highlight(&self, part: Part) -> Option<theme::Color> {
        lanterna_kit::controls::interaction_highlight(
            self.hot == Some(part),
            self.pressed == Some(part),
        )
    }

    pub fn draw(&self, c: &Canvas) -> Result<()> {
        let w = theme::GEAR_W;
        if let Some(back) = self.back_rect() {
            if let Some(bg) = self.highlight(Part::Back) {
                c.fill_rrect(back, ROW_RADIUS, bg);
            }
            let _ = c.icon(
                Icon::ChevronLeft,
                Rect::new(back.x + 8.0, back.y, 24.0, back.h),
                theme::PANEL_ICON_SIZE,
                theme::ICON,
            );
            if let Some(title) = &self.title {
                c.text(
                    title,
                    Rect::new(back.x + 38.0, back.y, (back.w - 46.0).max(0.0), back.h),
                    &c.fonts.chapter,
                    theme::TEXT,
                );
            }
            if self.focus_visible && self.focus == Stop::Back {
                c.focus(back, ROW_RADIUS);
            }
            c.fill_rrect(
                Rect::new(0.0, back.bottom(), w, c.hairline()),
                0.0,
                theme::BUTTON_BORDER,
            );
        }

        let view_top = self.view_top();
        let viewport = self.viewport_height();
        let result = draw_clipped(c, Rect::new(0.0, view_top, w, viewport), || {
            self.draw_items(c)
        });
        draw_scrollbar(
            c,
            view_top,
            viewport,
            w - 6.0,
            self.scroll,
            self.max_scroll(),
            12.0,
        );
        result
    }

    fn draw_items(&self, c: &Canvas) -> Result<()> {
        for i in self.visible_range() {
            let item = &self.items[i];
            let r = self.item_rect(i);
            if item.is_divider() {
                c.fill_rrect(
                    Rect::new(
                        theme::GEAR_PAD,
                        r.center().1 - c.hairline() / 2.0,
                        r.w,
                        c.hairline(),
                    ),
                    0.0,
                    theme::BUTTON_BORDER,
                );
                continue;
            }
            if item.enabled
                && let Some(bg) = self.highlight(Part::Item(i))
            {
                c.fill_rrect(r, ROW_RADIUS, bg);
            }
            let text_color = if item.enabled {
                theme::TEXT
            } else {
                theme::ICON_DISABLED
            };
            let icon_color = if item.enabled {
                theme::ICON
            } else {
                theme::ICON_DISABLED
            };
            match &item.kind {
                GearRowKind::Page { target, value } => {
                    let label_x = if let Some(ic) = page_icon(*target) {
                        c.icon(
                            ic,
                            Rect::new(r.x + 10.0, r.y, theme::BAR_ICON_SIZE, r.h),
                            theme::BAR_ICON_SIZE,
                            icon_color,
                        )?;
                        r.x + 44.0
                    } else {
                        r.x + 42.0
                    };
                    let chev_x = r.right() - 8.0 - theme::ICON_SIZE;
                    c.icon(
                        Icon::ChevronRight,
                        Rect::new(chev_x, r.y, theme::ICON_SIZE, r.h),
                        theme::ICON_SIZE,
                        icon_color,
                    )?;
                    let val_limit = 124.0;
                    let val_w = if value.is_empty() {
                        0.0
                    } else {
                        c.fonts.measure(value, &c.fonts.body_right).min(val_limit)
                    };
                    if val_w > 0.0 {
                        let val_rect = Rect::new(chev_x - 4.0 - val_w, r.y, val_w, r.h);
                        c.text(
                            value,
                            val_rect,
                            &c.fonts.body_right,
                            if item.enabled {
                                theme::TEXT_DIM
                            } else {
                                theme::ICON_DISABLED
                            },
                        );
                    }
                    let label_right = if val_w > 0.0 {
                        chev_x - 4.0 - val_w - 8.0
                    } else {
                        chev_x - 8.0
                    };
                    c.text(
                        &item.label,
                        Rect::new(label_x, r.y, (label_right - label_x).max(0.0), r.h),
                        &c.fonts.body_ellipsis,
                        text_color,
                    );
                }
                GearRowKind::Action {
                    action, checked, ..
                } => {
                    let slot = Rect::new(r.x + 10.0, r.y, theme::BAR_ICON_SIZE, r.h);
                    if *checked {
                        c.icon(Icon::Check, slot, theme::PANEL_ICON_SIZE, theme::WARM)?;
                    } else if *action == Action::LoadSubtitles {
                        c.icon(Icon::Folder, slot, theme::PANEL_ICON_SIZE, icon_color)?;
                    }
                    c.text(
                        &item.label,
                        Rect::new(r.x + 42.0, r.y, (r.w - 52.0).max(0.0), r.h),
                        &c.fonts.body_ellipsis,
                        text_color,
                    );
                }
                GearRowKind::Divider => {}
            }
            if self.focus_visible && self.focus == Stop::Item(i) {
                c.focus(r, ROW_RADIUS);
            }
        }
        Ok(())
    }
}

fn build_view(page: GearPage, s: &MenuState) -> (Option<String>, Vec<GearRow>) {
    gear_page(page, s, Platform::Windows, &text_of)
}

#[cfg(test)]
mod tests;
