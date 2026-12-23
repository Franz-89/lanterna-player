//! The drawing of the gear panel, in panel-local coordinates (windows/src/panels/gear/gear_panel.rs).

use super::*;
use crate::draw::paint::{Align, Font, Painter};
use crate::panels::panel::{draw_scrollbar, highlight};

/// Room the value of a row may take before it is cut.
const VALUE_LIMIT: f32 = 124.0;

impl GearPanel {
    fn highlight(&self, part: Part) -> Option<theme::Color> {
        highlight(self.hot == Some(part), self.pressed == Some(part))
    }

    pub fn draw(&self, p: &Painter) {
        let w = theme::GEAR_W;
        if let Some(back) = self.back_rect() {
            if let Some(bg) = self.highlight(Part::Back) {
                p.fill_rrect(back, ROW_RADIUS, bg);
            }
            p.icon(
                Icon::ChevronLeft,
                back.x + 20.0,
                back.y + back.h / 2.0,
                theme::PANEL_ICON_SIZE,
                theme::ICON,
            );
            if let Some(title) = &self.title {
                p.text(
                    title,
                    Rect::new(back.x + 38.0, back.y, (back.w - 46.0).max(0.0), back.h),
                    Align::Left,
                    Font::TIME,
                    theme::TEXT,
                );
            }
            if self.focus_visible && self.focus == Stop::Back {
                p.focus(back, ROW_RADIUS);
            }
            p.fill_rrect(
                Rect::new(0.0, back.bottom(), w, p.hairline),
                0.0,
                theme::BUTTON_BORDER,
            );
        }

        let view_top = self.view_top();
        let viewport = self.viewport_height();
        p.push_clip(Rect::new(0.0, view_top, w, viewport));
        self.draw_items(p);
        p.pop();
        let max = self.max_scroll();
        if max > 0.0 && viewport > 0.0 {
            draw_scrollbar(p, w - 6.0, view_top, viewport, self.scroll, max, 12.0);
        }
    }

    fn draw_items(&self, p: &Painter) {
        for i in self.visible_range() {
            let item = &self.items[i];
            let r = self.item_rect(i);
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
                && let Some(bg) = self.highlight(Part::Item(i))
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
            if self.focus_visible && self.focus == Stop::Item(i) {
                p.focus(r, ROW_RADIUS);
            }
        }
    }
}
