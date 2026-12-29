//! The gear panel: the core's model with the identifiers UI Automation knows its rows by, and its drawing.

use std::collections::HashMap;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::Instant;

use lanterna_core::input::Platform;
use lanterna_core::menu::GearRowKey;
pub use lanterna_core::menu::{GearPage, GearRow, GearRowKind};
use lanterna_core::panels::gear;
pub use lanterna_core::panels::gear::{GearKey, Outcome, Part, RefreshResult, Stop};

use crate::draw::gfx::{Canvas, Result};
use crate::draw::icons::Icon;
use crate::input::text_of;
use crate::menus::menu::{Action, MenuState};
use crate::panels::overlay_draw::{draw_clipped, draw_scrollbar, highlight};
use crate::platform::util::Rect;
use crate::theme;

const ROW_RADIUS: f32 = 10.0;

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

type Model = gear::GearPanel<Instant>;

/// The model and the runtime IDs of its rows. What changes the rows goes through the methods here, which bring the IDs
/// in line; the rest is the model's.
pub struct GearPanel {
    model: Model,
    /// The IDs given so far: a row keeps its own as long as its page lists it.
    providers: HashMap<(GearPage, GearRowKey), i32>,
    ids: Vec<Option<i32>>,
    pub back_id: i32,
    /// The rows of the pages above that lead to the page shown, from the root, with their IDs.
    pub owners: Vec<(i32, GearRow)>,
    /// The page the IDs are for.
    synced: GearPage,
}

impl Deref for GearPanel {
    type Target = Model;
    fn deref(&self) -> &Model {
        &self.model
    }
}

impl DerefMut for GearPanel {
    fn deref_mut(&mut self) -> &mut Model {
        &mut self.model
    }
}

impl GearPanel {
    pub fn new(
        state: &MenuState,
        max_height: f32,
        loaded_at: Option<Instant>,
        focus_visible: bool,
    ) -> Self {
        let model = Model::new(
            Platform::Windows,
            text_of,
            state,
            max_height,
            loaded_at,
            focus_visible,
        );
        let mut panel = Self {
            synced: model.view,
            model,
            providers: HashMap::new(),
            ids: Vec::new(),
            back_id: next_provider_id(),
            owners: Vec::new(),
        };
        panel.sync(state);
        panel
    }

    /// Runs `change` on the model, then brings the IDs in line with its rows.
    fn with<R>(&mut self, state: &MenuState, change: impl FnOnce(&mut Model) -> R) -> R {
        let result = change(&mut self.model);
        self.sync(state);
        result
    }

    fn sync(&mut self, state: &MenuState) {
        let view = self.model.view;
        if self.synced != view {
            self.synced = view;
            self.back_id = next_provider_id();
        }
        let keys: Vec<_> = self.model.items.iter().map(GearRow::key).collect();
        self.providers
            .retain(|(page, key), _| *page != view || keys.contains(&Some(*key)));
        self.ids = keys
            .iter()
            .map(|key| key.map(|key| self.id_of(view, key)))
            .collect();
        self.owners.clear();
        let mut child = view;
        while let Some(parent) = child.parent() {
            let (_, rows) = self.model.page(parent, state);
            if let Some(row) = rows.into_iter().find(|row| row.page() == Some(child)) {
                let id = self.id_of(parent, GearRowKey::Page(child));
                self.owners.push((id, row));
            }
            child = parent;
        }
        self.owners.reverse();
    }

    fn id_of(&mut self, page: GearPage, key: GearRowKey) -> i32 {
        *self
            .providers
            .entry((page, key))
            .or_insert_with(next_provider_id)
    }

    pub fn item_id(&self, index: usize) -> Option<i32> {
        self.ids.get(index).copied().flatten()
    }

    pub fn item_index(&self, id: i32) -> Option<usize> {
        self.ids.iter().position(|known| *known == Some(id))
    }

    /// A change of a row above the page counts too: an assistive client sees it as the owner of the page.
    pub fn refresh(&mut self, state: &MenuState) -> RefreshResult {
        let owners = self.owners.clone();
        match self.with(state, |m| m.refresh(state)) {
            RefreshResult::Unchanged if self.owners != owners => RefreshResult::Updated,
            result => result,
        }
    }

    pub fn click(&mut self, part: Part, state: &MenuState) -> Outcome {
        self.with(state, |m| m.click(part, state))
    }

    pub fn open_subpanel(&mut self, page: GearPage, state: &MenuState) {
        self.with(state, |m| m.open_subpanel(page, state));
    }

    pub fn key(&mut self, key: GearKey, state: &MenuState) -> Outcome {
        self.with(state, |m| m.key(key, state))
    }

    /// Goes back from the page `target` to the one that opened it.
    pub(crate) fn close_subpanel(&mut self, target: GearPage, state: &MenuState) -> Outcome {
        self.with(state, |m| m.close_page(target, state))
    }
}

pub fn draw(p: &GearPanel, c: &Canvas) -> Result<()> {
    let w = p.width;
    if let Some(back) = p.back_rect() {
        if let Some(bg) = highlight(p.hot, p.pressed, Part::Back) {
            c.fill_rrect(back, ROW_RADIUS, bg);
        }
        let _ = c.icon(
            Icon::ChevronLeft,
            Rect::new(back.x + 8.0, back.y, 24.0, back.h),
            theme::PANEL_ICON_SIZE,
            theme::ICON,
        );
        if let Some(title) = &p.title {
            c.text(
                title,
                Rect::new(back.x + 38.0, back.y, (back.w - 46.0).max(0.0), back.h),
                &c.fonts.chapter,
                theme::TEXT,
            );
        }
        if p.focus_visible && p.focus == Stop::Back {
            c.focus(back, ROW_RADIUS);
        }
        c.fill_rrect(
            Rect::new(0.0, back.bottom(), w, c.hairline()),
            0.0,
            theme::BUTTON_BORDER,
        );
    }

    let view_top = p.view_top();
    let viewport = p.viewport_height();
    let result = draw_clipped(c, Rect::new(0.0, view_top, w, viewport), || {
        draw_items(p, c)
    });
    draw_scrollbar(
        c,
        view_top,
        viewport,
        w - 6.0,
        p.scroll,
        p.max_scroll(),
        12.0,
    );
    result
}

fn draw_items(p: &GearPanel, c: &Canvas) -> Result<()> {
    for i in p.visible_range() {
        let item = &p.items[i];
        let r = p.item_rect(i);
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
            && let Some(bg) = highlight(p.hot, p.pressed, Part::Item(i))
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
                } else if *action == Action::SpeechToggle {
                    c.icon(
                        Icon::ClosedCaption,
                        slot,
                        theme::PANEL_ICON_SIZE,
                        icon_color,
                    )?;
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
        if p.focus_visible && p.focus == Stop::Item(i) {
            c.focus(r, ROW_RADIUS);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
