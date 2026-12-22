//! Pure model, navigation state machine, layout, hit testing and drawing of the gear panel.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::Instant;

use lanterna_core::media::commands::{CommandCapabilities, CommandContext, capabilities};
use lanterna_core::media::profile::BarSet;
use lanterna_core::media::sleep::SleepSetting;

use crate::draw::gfx::{Canvas, Result};
use crate::draw::icons::Icon;
use crate::menus::menu::{self, Action, Entry, MenuState, SleepMenu};
use crate::panels::overlay_draw::{draw_clipped, draw_scrollbar};
use crate::panels::scroll::{Scroll, clamp_scroll, scroll_key_offset};
use crate::panels::settings::settings_ui::WHEEL_STEP;
use crate::platform::util::Rect;
use crate::strings::{self, Key};
use crate::theme;

const HEADER_TOP: f32 = 4.0;
const HEADER_GAP: f32 = 4.0;
const DIVIDER_H: f32 = 9.0;
const ROW_RADIUS: f32 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GearView {
    Root,
    Speed,
    Subtitles,
    SecondarySubtitles,
    Audio,
    Chapters,
    Sleep,
    Rotate,
    View360,
    SlideshowInterval,
}

impl GearView {
    pub fn parent(self) -> Option<Self> {
        match self {
            Self::Root => None,
            Self::Speed
            | Self::Subtitles
            | Self::Audio
            | Self::Chapters
            | Self::Sleep
            | Self::Rotate
            | Self::View360
            | Self::SlideshowInterval => Some(Self::Root),
            Self::SecondarySubtitles => Some(Self::Subtitles),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ItemKind {
    Subpanel {
        target: GearView,
        icon: Option<Icon>,
        value: String,
    },
    Action {
        action: Action,
        radio: bool,
        checked: bool,
    },
    Divider,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GearItem {
    pub label: String,
    pub enabled: bool,
    pub kind: ItemKind,
}

impl GearItem {
    pub fn is_interactive(&self) -> bool {
        self.enabled && !matches!(self.kind, ItemKind::Divider)
    }

    pub fn is_divider(&self) -> bool {
        matches!(self.kind, ItemKind::Divider)
    }

    fn height(&self) -> f32 {
        if self.is_divider() {
            DIVIDER_H
        } else {
            theme::GEAR_ROW_H
        }
    }

    pub fn subpanel_target(&self) -> Option<GearView> {
        match self.kind {
            ItemKind::Subpanel { target, .. } => Some(target),
            _ => None,
        }
    }

    pub fn value_text(&self) -> Option<&str> {
        match &self.kind {
            ItemKind::Subpanel { value, .. } if !value.is_empty() => Some(value.as_str()),
            _ => None,
        }
    }

    pub fn checked_state(&self) -> Option<bool> {
        match self.kind {
            ItemKind::Action {
                radio: true,
                checked,
                ..
            } => Some(checked),
            ItemKind::Action {
                action: Action::ShowOriginalSubtitle(_),
                checked,
                ..
            } => Some(checked),
            _ => None,
        }
    }
}

/// Item identity excludes presentation and checked state. Providers are scoped to a panel and view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum ItemKey {
    Subpanel(GearView),
    Speed(u64),
    Audio(i64),
    Subtitle(Option<i64>),
    SecondarySubtitle(Option<i64>),
    ShowOriginal(i64),
    LoadSubtitles,
    Chapter(usize),
    SleepSetting(u8, u32),
    SleepAction(u8),
    Rotate(u32),
    Projection(u8),
    ResetView,
    SlideshowInterval(u32),
}

impl GearItem {
    fn key(&self) -> Option<ItemKey> {
        use ItemKey as K;
        Some(match self.kind {
            ItemKind::Subpanel { target, .. } => K::Subpanel(target),
            ItemKind::Action { ref action, .. } => match *action {
                Action::Speed(speed) => K::Speed(speed.to_bits()),
                Action::Audio(id) => K::Audio(id),
                Action::Subtitle(id) => K::Subtitle(id),
                Action::SecondarySubtitle(id) => K::SecondarySubtitle(id),
                Action::ShowOriginalSubtitle(id) => K::ShowOriginal(id),
                Action::LoadSubtitles => K::LoadSubtitles,
                Action::Chapter { index, .. } => K::Chapter(index),
                Action::SleepSetting(setting) => {
                    let (kind, minutes) = match setting {
                        SleepSetting::Off => (0, 0),
                        SleepSetting::Minutes(minutes) => (1, minutes),
                        SleepSetting::EndOfFile => (2, 0),
                        SleepSetting::EndOfPlaylist => (3, 0),
                    };
                    K::SleepSetting(kind, minutes)
                }
                Action::SleepAction(action) => K::SleepAction(action as u8),
                Action::Rotate(degrees) => K::Rotate(degrees),
                Action::Projection(choice) => {
                    let tag = match choice {
                        None => 0,
                        Some(lanterna_core::ProjectionOverride::Equirectangular { .. }) => 1,
                        Some(lanterna_core::ProjectionOverride::Equirectangular180 { .. }) => 2,
                        Some(lanterna_core::ProjectionOverride::Flat) => 3,
                    };
                    K::Projection(tag)
                }
                Action::ResetView => K::ResetView,
                Action::SlideshowInterval(secs) => K::SlideshowInterval(secs),
                _ => unreachable!("gear choice has no identity"),
            },
            ItemKind::Divider => return None,
        })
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
    pub view: GearView,
    pub title: Option<String>,
    pub items: Vec<GearItem>,
    pub loaded_at: Option<Instant>,
    offsets: Vec<f32>,
    providers: HashMap<(GearView, ItemKey), i32>,
    ids: Vec<Option<i32>>,
    indices: HashMap<i32, usize>,
    pub back_id: i32,
    pub owners: Vec<(i32, GearItem)>,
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
        let (title, items) = build_view(GearView::Root, state);
        let mut panel = Self {
            view: GearView::Root,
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
        let can = gear_capabilities(state);
        if self.view == GearView::Audio && state.audio.len() <= 1 {
            self.switch_view(GearView::Root, state, Some(GearView::Audio));
            return RefreshResult::StructureChanged;
        }
        if self.view == GearView::Chapters
            && (state.chapters.is_empty() || state.loaded_at.is_none())
        {
            self.switch_view(GearView::Root, state, None);
            return RefreshResult::StructureChanged;
        }
        if self.view == GearView::SecondarySubtitles
            && !menu::has_secondary_subtitles(state, can.subtitles)
        {
            self.switch_view(
                GearView::Subtitles,
                state,
                Some(GearView::SecondarySubtitles),
            );
            return RefreshResult::StructureChanged;
        }
        if self.view == GearView::Rotate && !can.rotate {
            self.switch_view(GearView::Root, state, Some(GearView::Rotate));
            return RefreshResult::StructureChanged;
        }
        if self.view == GearView::View360 && !can.view360 {
            self.switch_view(GearView::Root, state, Some(GearView::View360));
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

    fn set_items(&mut self, items: Vec<GearItem>) {
        self.offsets.clear();
        self.offsets.push(0.0);
        self.ids.clear();
        self.indices.clear();
        let mut height = 0.0;
        for (index, item) in items.iter().enumerate() {
            height += item.height();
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
            if let Some(row) = rows
                .into_iter()
                .find(|row| row.subpanel_target() == Some(child))
            {
                let id = *self
                    .providers
                    .entry((parent, ItemKey::Subpanel(child)))
                    .or_insert_with(next_provider_id);
                self.owners.push((id, row));
            }
            child = parent;
        }
        self.owners.reverse();
    }

    fn stop_valid(&self, stop: Stop) -> bool {
        match stop {
            Stop::Back => self.view != GearView::Root,
            Stop::Item(i) => self.items.get(i).is_some_and(GearItem::is_interactive),
        }
    }

    fn default_focus(&self, target_child: Option<GearView>) -> Stop {
        if let Some(child) = target_child
            && let Some(i) = self
                .items
                .iter()
                .position(|it| it.is_interactive() && it.subpanel_target() == Some(child))
        {
            return Stop::Item(i);
        }
        if self.view != GearView::Root
            && let Some(i) = self
                .items
                .iter()
                .position(|it| it.is_interactive() && it.checked_state() == Some(true))
        {
            return Stop::Item(i);
        }
        if let Some(i) = self.items.iter().position(GearItem::is_interactive) {
            Stop::Item(i)
        } else if self.view != GearView::Root {
            Stop::Back
        } else {
            Stop::Item(0)
        }
    }

    fn switch_view(&mut self, view: GearView, state: &MenuState, focus_child: Option<GearView>) {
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

    pub fn open_subpanel(&mut self, target: GearView, state: &MenuState) {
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

    pub(crate) fn close_subpanel(&mut self, target: GearView, state: &MenuState) -> Outcome {
        let Some(parent) = target.parent() else {
            return Outcome::None;
        };
        self.switch_view(parent, state, Some(target));
        Outcome::Navigated
    }

    fn view_top(&self) -> f32 {
        if self.view == GearView::Root {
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
        (self.view != GearView::Root).then(|| {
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
        let h = self.items.get(index).map_or(0.0, GearItem::height);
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
        if self.view != GearView::Root {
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
            let y_off: f32 = self.items[..i].iter().map(GearItem::height).sum();
            let h = self.items[i].height();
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
                    ItemKind::Subpanel { target, .. } => {
                        self.open_subpanel(target, state);
                        Outcome::Navigated
                    }
                    ItemKind::Action { action, .. } => Outcome::Pick(action),
                    ItemKind::Divider => Outcome::None,
                }
            }
        }
    }

    pub fn click(&mut self, part: Part, state: &MenuState) -> Outcome {
        self.focus_visible = false;
        match part {
            Part::Back => self.activate_stop(Stop::Back, state),
            Part::Item(i) => {
                if self.items.get(i).is_some_and(GearItem::is_interactive) {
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
                ItemKind::Subpanel { icon, value, .. } => {
                    let label_x = if let Some(ic) = icon {
                        c.icon(
                            *ic,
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
                ItemKind::Action {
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
                ItemKind::Divider => {}
            }
            if self.focus_visible && self.focus == Stop::Item(i) {
                c.focus(r, ROW_RADIUS);
            }
        }
        Ok(())
    }
}

fn gear_capabilities(s: &MenuState) -> CommandCapabilities {
    capabilities(&CommandContext {
        has_media: s.has_media,
        profile: s.profile,
        is_360: s.is_360,
        loading: s.loading,
        pip: s.pip,
        playlist_count: s.playlist_count,
    })
}

fn subtitle_summary(s: &MenuState) -> String {
    let active = s.subtitle_current.or(s.secondary.current);
    active
        .and_then(|id| s.subtitles.iter().find(|t| t.id == id))
        .map(|t| t.label.clone())
        .unwrap_or_else(|| strings::subtitles_none().to_string())
}

fn secondary_summary(s: &MenuState) -> String {
    s.secondary
        .current
        .and_then(|id| s.subtitles.iter().find(|t| t.id == id))
        .map(|t| t.label.clone())
        .unwrap_or_else(|| strings::subtitles_none().to_string())
}

fn audio_summary(s: &MenuState) -> String {
    s.audio_current
        .and_then(|id| s.audio.iter().find(|t| t.id == id))
        .map(|t| t.label.clone())
        .unwrap_or_default()
}

fn chapter_summary(s: &MenuState) -> String {
    s.chapter_current
        .and_then(|idx| s.chapters.iter().find(|(i, _, _)| *i == idx))
        .map(|(i, title, _)| menu::chapter_label(*i, title))
        .unwrap_or_default()
}

fn sleep_summary(sleep: &SleepMenu) -> String {
    match sleep.setting {
        SleepSetting::Off => strings::text(Key::SleepOff).to_string(),
        SleepSetting::Minutes(m) => strings::text_with(
            Key::SleepMinutes,
            &[("minutes", &sleep.minutes_left.unwrap_or(m).to_string())],
        ),
        SleepSetting::EndOfFile => strings::text(Key::SleepEndFile).to_string(),
        SleepSetting::EndOfPlaylist => strings::text(Key::SleepEndPlaylist).to_string(),
    }
}

fn items_from_entries(entries: Vec<Entry>) -> Vec<GearItem> {
    entries
        .into_iter()
        .filter_map(|e| match e {
            Entry::Separator => Some(GearItem {
                label: String::new(),
                enabled: false,
                kind: ItemKind::Divider,
            }),
            Entry::Item {
                action,
                label,
                checked,
                radio,
                enabled,
            } => Some(GearItem {
                label,
                enabled,
                kind: ItemKind::Action {
                    action,
                    radio,
                    checked,
                },
            }),
            Entry::Submenu { .. } => None,
        })
        .collect()
}

fn projection_summary(s: &MenuState) -> String {
    menu::projection_choices()
        .into_iter()
        .find(|(choice, _)| *choice == s.projection)
        .map(|(_, label)| label.to_string())
        .unwrap_or_else(|| strings::projection_auto().to_string())
}

fn build_view(view: GearView, s: &MenuState) -> (Option<String>, Vec<GearItem>) {
    let can = gear_capabilities(s);
    match view {
        GearView::Root => {
            // The root of a picture is its own panel; the bar tells which one the file has.
            match s.profile.bar {
                BarSet::Picture => {
                    let mut items = vec![GearItem {
                        label: strings::text(Key::MenuRotate).to_string(),
                        enabled: can.rotate,
                        kind: ItemKind::Subpanel {
                            target: GearView::Rotate,
                            icon: Some(Icon::RotateRight),
                            value: format!("{}°", s.prefs.rotation.unwrap_or_default()),
                        },
                    }];
                    if s.profile.view360 {
                        items.push(GearItem {
                            label: strings::menu_360().to_string(),
                            enabled: can.view360,
                            kind: ItemKind::Subpanel {
                                target: GearView::View360,
                                icon: Some(Icon::View360),
                                value: projection_summary(s),
                            },
                        });
                    }
                    items.push(GearItem {
                        label: strings::text(Key::SettingSlideshowInterval).to_string(),
                        enabled: true,
                        kind: ItemKind::Subpanel {
                            target: GearView::SlideshowInterval,
                            icon: Some(Icon::Timer),
                            value: strings::seek_step(s.slideshow_interval_secs),
                        },
                    });
                    return (None, items);
                }
                // A model has no gear panel (`gear` is off in its profile).
                BarSet::Timeline | BarSet::Compact | BarSet::Model => {}
            }
            let mut items = vec![
                GearItem {
                    label: strings::menu_speed().to_string(),
                    enabled: s.has_media && s.profile.speed,
                    kind: ItemKind::Subpanel {
                        target: GearView::Speed,
                        icon: Some(Icon::Speed),
                        value: strings::speed_label(s.speed),
                    },
                },
                GearItem {
                    label: strings::menu_subtitles().to_string(),
                    enabled: can.subtitles,
                    kind: ItemKind::Subpanel {
                        target: GearView::Subtitles,
                        icon: Some(Icon::ClosedCaption),
                        value: subtitle_summary(s),
                    },
                },
            ];
            if s.audio.len() > 1 {
                items.push(GearItem {
                    label: strings::menu_audio().to_string(),
                    enabled: true,
                    kind: ItemKind::Subpanel {
                        target: GearView::Audio,
                        icon: Some(Icon::GraphicEq),
                        value: audio_summary(s),
                    },
                });
            }
            if !s.chapters.is_empty() && s.loaded_at.is_some() {
                items.push(GearItem {
                    label: strings::text(Key::AccChapters).to_string(),
                    enabled: !s.cast.casting,
                    kind: ItemKind::Subpanel {
                        target: GearView::Chapters,
                        icon: Some(Icon::FormatListBulleted),
                        value: chapter_summary(s),
                    },
                });
            }
            items.push(GearItem {
                label: strings::text(Key::MenuSleepTimer).to_string(),
                enabled: true,
                kind: ItemKind::Subpanel {
                    target: GearView::Sleep,
                    icon: Some(Icon::Bedtime),
                    value: sleep_summary(&s.sleep),
                },
            });
            (None, items)
        }
        GearView::Speed => (
            Some(strings::menu_speed().to_string()),
            items_from_entries(menu::speed_entries(s)),
        ),
        GearView::Subtitles => {
            let mut items = items_from_entries(menu::subtitle_track_entries(s, can.subtitles));
            items.push(GearItem {
                label: String::new(),
                enabled: false,
                kind: ItemKind::Divider,
            });
            items.push(GearItem {
                label: strings::load_subtitles().to_string(),
                enabled: can.subtitles,
                kind: ItemKind::Action {
                    action: Action::LoadSubtitles,
                    radio: false,
                    checked: false,
                },
            });
            items.push(GearItem {
                label: strings::text(Key::SecondSubtitle).to_string(),
                enabled: menu::has_secondary_subtitles(s, can.subtitles),
                kind: ItemKind::Subpanel {
                    target: GearView::SecondarySubtitles,
                    icon: None,
                    value: secondary_summary(s),
                },
            });
            (Some(strings::menu_subtitles().to_string()), items)
        }
        GearView::SecondarySubtitles => (
            Some(strings::text(Key::SecondSubtitle).to_string()),
            items_from_entries(menu::secondary_subtitle_track_entries(s, can.subtitles)),
        ),
        GearView::Audio => (
            Some(strings::menu_audio().to_string()),
            items_from_entries(menu::audio_track_entries(s)),
        ),
        GearView::Chapters => (
            Some(strings::text(Key::AccChapters).to_string()),
            items_from_entries(menu::chapter_entries(s, false)),
        ),
        GearView::Sleep => (
            Some(strings::text(Key::MenuSleepTimer).to_string()),
            items_from_entries(menu::sleep_entries(&s.sleep)),
        ),
        GearView::Rotate => (
            Some(strings::text(Key::MenuRotate).to_string()),
            items_from_entries(menu::rotation_entries(s, can.rotate)),
        ),
        GearView::View360 => (
            Some(strings::menu_360().to_string()),
            items_from_entries(menu::projection_entries(s, false)),
        ),
        GearView::SlideshowInterval => (
            Some(strings::text(Key::SettingSlideshowInterval).to_string()),
            items_from_entries(menu::slideshow_interval_entries(s.slideshow_interval_secs)),
        ),
    }
}

#[cfg(test)]
mod tests;
