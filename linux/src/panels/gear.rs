//! The gear panel: a small glass panel above the bar's gear button with the speed, the subtitles, the
//! audio track and the chapters, each on its own sub-page. Port of
//! windows/src/panels/gear/gear_panel.rs: the same rows, sizes and keyboard model. Pure apart from
//! `draw`, so the navigation, the layout and the keys are unit tested.

use std::ops::Range;

use lanterna_core::ProjectionOverride;
use lanterna_core::media::commands::{CommandCapabilities, CommandContext, capabilities};
use lanterna_core::media::sleep::{SleepAction, SleepSetting};

use super::about::Scroll;
use crate::controls::layout::Rect;
use crate::draw::icons::Icon;
use crate::i18n::{self, Key};
use crate::menus::{self, Action, Entry, MenuState};
use crate::theme;

mod draw;
mod layout;
pub(crate) mod ui;
mod view;

use view::*;

/// Pixels scrolled per wheel notch or line key.
const WHEEL_STEP: f32 = 48.0;
const HEADER_TOP: f32 = 4.0;
const HEADER_GAP: f32 = 4.0;
const DIVIDER_H: f32 = 9.0;
const ROW_RADIUS: f32 = 10.0;

/// The page the panel shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GearView {
    Root,
    Speed,
    Subtitles,
    SecondarySubtitles,
    Audio,
    Chapters,
    /// The sleep timer: what to wait for and what to do at the end.
    Sleep,
    /// The turn of a picture.
    Rotate,
    /// The 360 mode of a picture.
    View360,
    /// How long a picture stays during the slideshow.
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

/// What choosing a row does.
#[derive(Debug, Clone, PartialEq)]
pub enum GearAction {
    Speed(f64),
    Audio(i64),
    /// `None` turns subtitles off.
    Subtitle(Option<i64>),
    LoadSubtitles,
    /// The second subtitle: `None` turns it off.
    SecondarySubtitle(Option<i64>),
    /// Shows or hides the original of the translation as the second subtitle.
    ShowOriginal(i64),
    /// Seeks to chapter `index` of the file that was open when the panel was built.
    Chapter {
        load: u64,
        index: usize,
    },
    /// Sets the sleep timer.
    SleepSetting(SleepSetting),
    /// What the sleep timer does when it ends.
    SleepAction(SleepAction),
    /// Turns the picture to this many degrees clockwise.
    Rotate(u32),
    /// The 360 mode of the open file: `None` follows the file.
    Projection(Option<ProjectionOverride>),
    /// Back to the initial 360 view.
    ResetView,
    /// The seconds a picture stays during the slideshow.
    SlideshowInterval(u32),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ItemKind {
    Subpanel {
        target: GearView,
        /// A page without an icon (the second subtitle) lines its label up with the others.
        icon: Option<Icon>,
        value: String,
    },
    Action {
        action: GearAction,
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
                action: GearAction::ShowOriginal(_),
                checked,
                ..
            } => Some(checked),
            _ => None,
        }
    }
}

/// Item identity: it leaves out the presentation and the checked state, so a row that stays the
/// same row keeps the keyboard focus when the list is rebuilt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ItemKey {
    Subpanel(GearView),
    Speed(u64),
    Audio(i64),
    Subtitle(Option<i64>),
    SecondarySubtitle(Option<i64>),
    ShowOriginal(i64),
    LoadSubtitles,
    Chapter(usize),
    SleepSetting(SleepSetting),
    SleepAction(SleepAction),
    Rotate(u32),
    Projection(u8),
    ResetView,
    SlideshowInterval(u32),
}

impl GearItem {
    fn key(&self) -> Option<ItemKey> {
        Some(match &self.kind {
            ItemKind::Subpanel { target, .. } => ItemKey::Subpanel(*target),
            ItemKind::Action { action, .. } => match action {
                GearAction::Speed(speed) => ItemKey::Speed(speed.to_bits()),
                GearAction::Audio(id) => ItemKey::Audio(*id),
                GearAction::Subtitle(id) => ItemKey::Subtitle(*id),
                GearAction::SecondarySubtitle(id) => ItemKey::SecondarySubtitle(*id),
                GearAction::ShowOriginal(id) => ItemKey::ShowOriginal(*id),
                GearAction::LoadSubtitles => ItemKey::LoadSubtitles,
                GearAction::Chapter { index, .. } => ItemKey::Chapter(*index),
                GearAction::SleepSetting(setting) => ItemKey::SleepSetting(*setting),
                GearAction::SleepAction(action) => ItemKey::SleepAction(*action),
                GearAction::Rotate(degrees) => ItemKey::Rotate(*degrees),
                GearAction::Projection(choice) => ItemKey::Projection(match choice {
                    None => 0,
                    Some(ProjectionOverride::Equirectangular { .. }) => 1,
                    Some(ProjectionOverride::Equirectangular180 { .. }) => 2,
                    Some(ProjectionOverride::Flat) => 3,
                }),
                GearAction::ResetView => ItemKey::ResetView,
                GearAction::SlideshowInterval(secs) => ItemKey::SlideshowInterval(*secs),
            },
            ItemKind::Divider => return None,
        })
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
    Pick(GearAction),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshResult {
    Unchanged,
    Updated,
    StructureChanged,
}

/// What the panel needs to know about the player.
#[derive(Debug, Clone, Default)]
pub struct GearState {
    /// The speed, the tracks and what decides whether there is a picture.
    pub menu: MenuState,
    /// Index, title and start (seconds) of each chapter.
    pub chapters: Vec<(usize, String, f64)>,
    pub chapter_current: Option<usize>,
    /// Which loaded file this is (it changes with every file that loads).
    pub load: Option<u64>,
    /// A TV plays: the player's chapters mean nothing to it.
    pub casting: bool,
}

pub struct GearPanel {
    pub view: GearView,
    pub title: Option<String>,
    pub items: Vec<GearItem>,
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
        state: &GearState,
        max_height: f32,
        loaded_at: Option<u64>,
        focus_visible: bool,
    ) -> Self {
        let (title, items) = build_view(GearView::Root, state);
        let mut panel = Self {
            view: GearView::Root,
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
    pub fn refresh(&mut self, state: &GearState) -> RefreshResult {
        if self.view == GearView::Audio && state.menu.audio.len() <= 1 {
            self.switch_view(GearView::Root, state, Some(GearView::Audio));
            return RefreshResult::StructureChanged;
        }
        if self.view == GearView::Chapters && (state.chapters.is_empty() || state.load.is_none()) {
            self.switch_view(GearView::Root, state, None);
            return RefreshResult::StructureChanged;
        }
        if self.view == GearView::SecondarySubtitles
            && !menus::has_secondary_subtitles(&state.menu, can_subtitles(&state.menu))
        {
            self.switch_view(
                GearView::Subtitles,
                state,
                Some(GearView::SecondarySubtitles),
            );
            return RefreshResult::StructureChanged;
        }
        let can = gear_capabilities(&state.menu);
        if self.view == GearView::Rotate && !can.rotate {
            self.switch_view(GearView::Root, state, Some(GearView::Rotate));
            return RefreshResult::StructureChanged;
        }
        if self.view == GearView::View360 && !can.view360 {
            self.switch_view(GearView::Root, state, Some(GearView::View360));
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
            Stop::Item(i) => self.items.get(i).and_then(GearItem::key),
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

    fn set_items(&mut self, items: Vec<GearItem>) {
        self.offsets.clear();
        self.offsets.push(0.0);
        let mut height = 0.0;
        for item in &items {
            height += item.height();
            self.offsets.push(height);
        }
        self.items = items;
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

    fn switch_view(&mut self, view: GearView, state: &GearState, focus_child: Option<GearView>) {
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

    pub fn open_subpanel(&mut self, target: GearView, state: &GearState) {
        self.switch_view(target, state, None);
    }

    pub fn go_back(&mut self, state: &GearState) -> bool {
        let Some(parent) = self.view.parent() else {
            return false;
        };
        let child = self.view;
        self.switch_view(parent, state, Some(child));
        true
    }

    fn activate_stop(&mut self, stop: Stop, state: &GearState) -> Outcome {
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

    pub fn click(&mut self, part: Part, state: &GearState) -> Outcome {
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

    pub fn key(&mut self, key: GearKey, state: &GearState) -> Outcome {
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
