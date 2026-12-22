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
pub(crate) mod ui;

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
        self.scroll = (self.scroll + delta).clamp(0.0, self.max_scroll());
    }

    pub fn scroll_key(&mut self, key: Scroll) {
        let page = (self.viewport_height() - WHEEL_STEP).max(WHEEL_STEP);
        match key {
            Scroll::Line(d) => self.scroll_by(d as f32 * WHEEL_STEP),
            Scroll::Page(d) => self.scroll_by(d as f32 * page),
            Scroll::Home => self.scroll = 0.0,
            Scroll::End => self.scroll = self.max_scroll(),
        }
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

    /// Visible rectangle of item `index` clipped to the scroll viewport, or `None` when scrolled
    /// offscreen.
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

/// What the open file allows.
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

/// The file allows subtitles.
fn can_subtitles(s: &MenuState) -> bool {
    gear_capabilities(s).subtitles
}

/// The name of the 360 mode the file is shown in.
fn projection_summary(s: &MenuState) -> String {
    menus::projection_choices()
        .into_iter()
        .find(|(choice, _, _)| *choice == s.projection)
        .map_or_else(
            || i18n::projection_auto().to_owned(),
            |(_, _, label)| label.to_owned(),
        )
}

/// The rows of the 360 page: the modes, and the way back to the first view while it is a sphere.
fn view360_entries(s: &MenuState) -> Vec<GearItem> {
    let mut items: Vec<GearItem> = menus::projection_choices()
        .into_iter()
        .map(|(choice, _, label)| GearItem {
            label: label.to_owned(),
            enabled: true,
            kind: ItemKind::Action {
                action: GearAction::Projection(choice),
                radio: true,
                checked: s.projection == choice,
            },
        })
        .collect();
    if s.is_360 {
        items.push(GearItem {
            label: String::new(),
            enabled: false,
            kind: ItemKind::Divider,
        });
        items.push(GearItem {
            label: i18n::reset_view().to_owned(),
            enabled: true,
            kind: ItemKind::Action {
                action: GearAction::ResetView,
                radio: false,
                checked: false,
            },
        });
    }
    items
}

fn subtitle_summary(s: &MenuState) -> String {
    s.subtitle_current
        .or(s.secondary.current)
        .and_then(|id| s.subtitles.iter().find(|t| t.id == id))
        .map(|t| t.label.clone())
        .unwrap_or_else(|| i18n::subtitles_none().to_string())
}

fn secondary_summary(s: &MenuState) -> String {
    s.secondary
        .current
        .and_then(|id| s.subtitles.iter().find(|t| t.id == id))
        .map(|t| t.label.clone())
        .unwrap_or_else(|| i18n::subtitles_none().to_string())
}

fn audio_summary(s: &MenuState) -> String {
    s.audio_current
        .and_then(|id| s.audio.iter().find(|t| t.id == id))
        .map(|t| t.label.clone())
        .unwrap_or_default()
}

/// "Chapter N" for a generic title, "Chapter N: title" for a meaningful one.
pub(crate) fn chapter_label(index: usize, title: &str) -> String {
    let title = title.trim();
    if lanterna_core::media::chapters::is_generic_title(title) {
        i18n::chapter(index, "")
    } else {
        i18n::chapter(index, title)
    }
}

/// What the timer is set to, for the row of the root page.
fn sleep_summary(sleep: &crate::menus::SleepMenu) -> String {
    match sleep.setting {
        SleepSetting::Minutes(m) => i18n::text_with(
            Key::SleepMinutes,
            &[("minutes", &sleep.minutes_left.unwrap_or(m).to_string())],
        ),
        setting => crate::series::sleep::setting_label(setting),
    }
}

fn chapter_summary(s: &GearState) -> String {
    s.chapter_current
        .and_then(|idx| s.chapters.iter().find(|(i, _, _)| *i == idx))
        .map(|(i, title, _)| chapter_label(*i, title))
        .unwrap_or_default()
}

fn chapter_entries(s: &GearState) -> Vec<GearItem> {
    let Some(load) = s.load else {
        return Vec::new();
    };
    s.chapters
        .iter()
        .map(|(index, title, _)| GearItem {
            label: chapter_label(*index, title),
            enabled: !s.casting,
            kind: ItemKind::Action {
                action: GearAction::Chapter {
                    load,
                    index: *index,
                },
                radio: true,
                checked: s.chapter_current == Some(*index),
            },
        })
        .collect()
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
                ..
            } => {
                let action = match action {
                    Action::Speed(v) => GearAction::Speed(v),
                    Action::Audio(id) => GearAction::Audio(id),
                    Action::Subtitle(id) => GearAction::Subtitle(id),
                    Action::LoadSubtitles => GearAction::LoadSubtitles,
                    Action::SecondarySubtitle(id) => GearAction::SecondarySubtitle(id),
                    Action::ShowOriginalSubtitle(id) => GearAction::ShowOriginal(id),
                    Action::SleepSetting(setting) => GearAction::SleepSetting(setting),
                    Action::SleepAction(action) => GearAction::SleepAction(action),
                    Action::Rotate(degrees) => GearAction::Rotate(degrees),
                    Action::SlideshowInterval(secs) => GearAction::SlideshowInterval(secs),
                    _ => return None,
                };
                Some(GearItem {
                    label,
                    enabled,
                    kind: ItemKind::Action {
                        action,
                        radio,
                        checked,
                    },
                })
            }
            Entry::Submenu { .. } => None,
        })
        .collect()
}

/// The title and the rows of a page.
fn build_view(view: GearView, g: &GearState) -> (Option<String>, Vec<GearItem>) {
    let s = &g.menu;
    let subtitles = can_subtitles(s);
    match view {
        GearView::Root if s.profile.slideshow => {
            let can = gear_capabilities(s);
            let mut items = vec![GearItem {
                label: i18n::text(Key::MenuRotate).to_string(),
                enabled: can.rotate,
                kind: ItemKind::Subpanel {
                    target: GearView::Rotate,
                    icon: Some(Icon::RotateRight),
                    value: format!("{}\u{b0}", s.rotation),
                },
            }];
            if s.profile.view360 {
                items.push(GearItem {
                    label: i18n::menu_360().to_string(),
                    enabled: can.view360,
                    kind: ItemKind::Subpanel {
                        target: GearView::View360,
                        icon: Some(Icon::View360),
                        value: projection_summary(s),
                    },
                });
            }
            items.push(GearItem {
                label: i18n::text(Key::SettingSlideshowInterval).to_string(),
                enabled: true,
                kind: ItemKind::Subpanel {
                    target: GearView::SlideshowInterval,
                    icon: Some(Icon::Timer),
                    value: i18n::seek_step(s.slideshow_interval_secs),
                },
            });
            (None, items)
        }
        GearView::Root => {
            let mut items = vec![
                GearItem {
                    label: i18n::menu_speed().to_string(),
                    enabled: s.has_media && s.profile.speed,
                    kind: ItemKind::Subpanel {
                        target: GearView::Speed,
                        icon: Some(Icon::Speed),
                        value: i18n::speed_label(s.speed),
                    },
                },
                GearItem {
                    label: i18n::menu_subtitles().to_string(),
                    enabled: subtitles,
                    kind: ItemKind::Subpanel {
                        target: GearView::Subtitles,
                        icon: Some(Icon::ClosedCaption),
                        value: subtitle_summary(s),
                    },
                },
            ];
            if s.audio.len() > 1 {
                items.push(GearItem {
                    label: i18n::menu_audio().to_string(),
                    enabled: true,
                    kind: ItemKind::Subpanel {
                        target: GearView::Audio,
                        icon: Some(Icon::GraphicEq),
                        value: audio_summary(s),
                    },
                });
            }
            if !g.chapters.is_empty() && g.load.is_some() {
                items.push(GearItem {
                    label: i18n::text(Key::AccChapters).to_string(),
                    enabled: !g.casting,
                    kind: ItemKind::Subpanel {
                        target: GearView::Chapters,
                        icon: Some(Icon::FormatListBulleted),
                        value: chapter_summary(g),
                    },
                });
            }
            items.push(GearItem {
                label: i18n::text(Key::MenuSleepTimer).to_string(),
                enabled: true,
                kind: ItemKind::Subpanel {
                    target: GearView::Sleep,
                    icon: Some(Icon::Bedtime),
                    value: sleep_summary(&s.sleep),
                },
            });
            (None, items)
        }
        GearView::Rotate => (
            Some(i18n::text(Key::MenuRotate).to_string()),
            items_from_entries(menus::rotation_entries(s, gear_capabilities(s).rotate)),
        ),
        GearView::View360 => (Some(i18n::menu_360().to_string()), view360_entries(s)),
        GearView::SlideshowInterval => (
            Some(i18n::text(Key::SettingSlideshowInterval).to_string()),
            items_from_entries(menus::slideshow_interval_entries(s.slideshow_interval_secs)),
        ),
        GearView::Sleep => (
            Some(i18n::text(Key::MenuSleepTimer).to_string()),
            items_from_entries(menus::sleep_entries(&s.sleep)),
        ),
        GearView::Speed => (
            Some(i18n::menu_speed().to_string()),
            items_from_entries(menus::speed_entries(s)),
        ),
        GearView::Subtitles => {
            let mut items = items_from_entries(menus::subtitle_track_entries(s, subtitles));
            items.push(GearItem {
                label: String::new(),
                enabled: false,
                kind: ItemKind::Divider,
            });
            items.push(GearItem {
                label: i18n::load_subtitles().to_string(),
                enabled: subtitles,
                kind: ItemKind::Action {
                    action: GearAction::LoadSubtitles,
                    radio: false,
                    checked: false,
                },
            });
            items.push(GearItem {
                label: i18n::text(Key::SecondSubtitle).to_string(),
                enabled: menus::has_secondary_subtitles(s, subtitles),
                kind: ItemKind::Subpanel {
                    target: GearView::SecondarySubtitles,
                    icon: None,
                    value: secondary_summary(s),
                },
            });
            (Some(i18n::menu_subtitles().to_string()), items)
        }
        GearView::SecondarySubtitles => (
            Some(i18n::text(Key::SecondSubtitle).to_string()),
            items_from_entries(menus::secondary_subtitle_track_entries(s, subtitles)),
        ),
        GearView::Audio => (
            Some(i18n::menu_audio().to_string()),
            items_from_entries(menus::audio_track_entries(s)),
        ),
        GearView::Chapters => (
            Some(i18n::text(Key::AccChapters).to_string()),
            chapter_entries(g),
        ),
    }
}

#[cfg(test)]
mod tests;
