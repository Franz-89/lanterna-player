//! The drawing of the gear panel, in panel-local coordinates.

use super::*;
use crate::controls::layout::Rect;
use crate::draw::icons::Icon;
use crate::draw::paint::{Align, Font, Painter};
use crate::menus::Action;
use crate::panels::panel::{draw_scrollbar, highlight};
use crate::theme;

const ROW_RADIUS: f32 = 10.0;

/// Room the value of a row may take before it is cut.
const VALUE_LIMIT: f32 = 124.0;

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

pub fn draw(g: &GearPanel, p: &Painter) {
    let w = g.width;
    if let Some(back) = g.back_rect() {
        if let Some(bg) = highlight(g.hot, g.pressed, Part::Back) {
            p.fill_rrect(back, ROW_RADIUS, bg);
        }
        p.icon(
            Icon::ChevronLeft,
            back.x + 20.0,
            back.y + back.h / 2.0,
            theme::PANEL_ICON_SIZE,
            theme::ICON,
        );
        if let Some(title) = &g.title {
            p.text(
                title,
                Rect::new(back.x + 38.0, back.y, (back.w - 46.0).max(0.0), back.h),
                Align::Left,
                Font::TIME,
                theme::TEXT,
            );
        }
        if g.focus_visible && g.focus == Stop::Back {
            p.focus(back, ROW_RADIUS);
        }
        p.fill_rrect(
            Rect::new(0.0, back.bottom(), w, p.hairline),
            0.0,
            theme::BUTTON_BORDER,
        );
    }

    let view_top = g.view_top();
    let viewport = g.viewport_height();
    p.push_clip(Rect::new(0.0, view_top, w, viewport));
    draw_items(g, p);
    p.pop();
    let max = g.max_scroll();
    draw_scrollbar(p, w - 6.0, view_top, viewport, g.scroll, max, 12.0);
}

fn draw_items(g: &GearPanel, p: &Painter) {
    for i in g.visible_range() {
        let item = &g.items[i];
        let r = g.item_rect(i);
        if item.is_divider() {
            p.fill_rrect(
                Rect::new(
                    theme::GEAR_PAD,
                    r.center().1 - p.hairline / 2.0,
                    r.w,
                    p.hairline,
                ),
                0.0,
                theme::BUTTON_BORDER,
            );
            continue;
        }
        if item.enabled
            && let Some(bg) = highlight(g.hot, g.pressed, Part::Item(i))
        {
            p.fill_rrect(r, ROW_RADIUS, bg);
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
        let mid = r.y + r.h / 2.0;
        match &item.kind {
            GearRowKind::Page { target, value } => {
                let label_x = if let Some(icon) = page_icon(*target) {
                    p.icon(
                        icon,
                        r.x + 10.0 + theme::BAR_ICON_SIZE / 2.0,
                        mid,
                        theme::BAR_ICON_SIZE,
                        icon_color,
                    );
                    r.x + 44.0
                } else {
                    r.x + 42.0
                };
                let chev_x = r.right() - 8.0 - theme::ICON_SIZE;
                p.icon(
                    Icon::ChevronRight,
                    chev_x + theme::ICON_SIZE / 2.0,
                    mid,
                    theme::ICON_SIZE,
                    icon_color,
                );
                let val_w = if value.is_empty() {
                    0.0
                } else {
                    p.measure(value, Font::BODY).min(VALUE_LIMIT)
                };
                if val_w > 0.0 {
                    p.text(
                        value,
                        Rect::new(chev_x - 4.0 - val_w, r.y, val_w, r.h),
                        Align::Right,
                        Font::BODY,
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
                p.text(
                    &item.label,
                    Rect::new(label_x, r.y, (label_right - label_x).max(0.0), r.h),
                    Align::Left,
                    Font::BODY,
                    text_color,
                );
            }
            GearRowKind::Action {
                action, checked, ..
            } => {
                let slot_x = r.x + 10.0 + theme::BAR_ICON_SIZE / 2.0;
                if *checked {
                    p.icon(
                        Icon::Check,
                        slot_x,
                        mid,
                        theme::PANEL_ICON_SIZE,
                        theme::WARM,
                    );
                } else if *action == Action::LoadSubtitles {
                    p.icon(
                        Icon::Folder,
                        slot_x,
                        mid,
                        theme::PANEL_ICON_SIZE,
                        icon_color,
                    );
                } else if *action == Action::SpeechToggle {
                    p.icon(
                        Icon::ClosedCaption,
                        slot_x,
                        mid,
                        theme::PANEL_ICON_SIZE,
                        icon_color,
                    );
                }
                p.text(
                    &item.label,
                    Rect::new(r.x + 42.0, r.y, (r.w - 52.0).max(0.0), r.h),
                    Align::Left,
                    Font::BODY,
                    text_color,
                );
            }
            GearRowKind::Divider => {}
        }
        if g.focus_visible && g.focus == Stop::Item(i) {
            p.focus(r, ROW_RADIUS);
        }
    }
}
