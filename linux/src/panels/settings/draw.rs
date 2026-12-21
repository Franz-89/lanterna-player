//! Drawing the settings panel.

use crate::controls::layout::Rect;
use crate::draw::icons::Icon;
use crate::draw::paint::{Align, Font, Painter};
use crate::i18n;
use crate::panels::panel::Frame;
use crate::panels::panel::frame;
use crate::panels::panel::highlight;
use crate::panels::settings::{self, Control, Part, Row, SettingsPanel, Stop};
use crate::theme::{self, Color};

// ---------------------------------------------------------------------------------------- settings

pub fn draw_settings(p: &Painter, s: &SettingsPanel) {
    let close_bg = highlight(s.hot == Some(Part::Close), s.pressed == Some(Part::Close));
    let f = Frame {
        title: s.kind.title(),
        close_bg,
        close_focused: s.focus_visible && s.focus == Stop::Close,
        height: s.height,
        max_scroll: s.max_scroll(),
        scroll: s.scroll,
    };
    frame(p, f, || {
        for (i, row) in s.rows.iter().enumerate() {
            let top = s.row_top(i) - s.scroll;
            if let Some(heading) = row.id.heading() {
                let h = row.id.heading_height();
                p.text(
                    i18n::text(heading),
                    Rect::new(
                        theme::SETTINGS_PAD,
                        top - h,
                        SettingsPanel::inner_w(),
                        h - 4.0,
                    ),
                    Align::Left,
                    Font::BODY,
                    theme::WARM,
                );
            }
            if top < s.height && top + row.height() > theme::SETTINGS_HEADER_H {
                draw_row(p, s, i, row);
            }
        }
        if !s.kind.has_footnote() {
            return;
        }
        let foot_top = s.row_top(s.rows.len()) - s.scroll;
        p.text_wrapped(
            i18n::settings_footnote(),
            Rect::new(
                theme::SETTINGS_PAD,
                foot_top + 4.0,
                SettingsPanel::inner_w(),
                s.footnote_h,
            ),
            Font::NOTE,
            theme::TEXT_DIM,
        );
    });
}

pub(crate) fn draw_row(p: &Painter, s: &SettingsPanel, i: usize, row: &Row) {
    let hl = |part: Part| highlight(s.hot == Some(part), s.pressed == Some(part));
    let r = s.control_rect(i);
    let top = s.row_top(i) - s.scroll;
    let focused = s.focus_visible && s.focus == Stop::Row(i);
    let radius = theme::CONTROL_RADIUS;
    if !matches!(row.control, Control::Switch { .. }) {
        p.text(
            row.label,
            Rect::new(r.x, top, r.w, 21.0),
            Align::Left,
            Font::BODY,
            theme::TEXT,
        );
        p.fill_rrect(r, radius, theme::BUTTON_BG);
        p.stroke_rrect(r, radius, p.hairline, theme::BUTTON_BORDER);
        p.stroke_rrect(r.inflate(-1.0, -1.0), radius - 1.0, 1.0, Color::black(0.15));
        if focused {
            p.focus(r, radius);
        }
    }
    match &row.control {
        Control::Switch { on } => {
            if let Some(bg) = hl(Part::Toggle(i)) {
                p.fill_rrect(r.inflate(8.0, 0.0), radius, bg.faded(0.55));
            }
            p.text(
                row.label,
                Rect::new(r.x, top + 8.0, r.w - 64.0, 22.0),
                Align::Left,
                Font::BODY,
                theme::TEXT,
            );
            if let Some(h) = row.hint {
                p.text(
                    h,
                    Rect::new(r.x, top + 29.0, r.w - 64.0, 20.0),
                    Align::Left,
                    Font::NOTE,
                    theme::TEXT_DIM,
                );
            }
            let pill = Rect::new(
                r.right() - theme::SWITCH_W,
                r.center().1 - theme::SWITCH_H / 2.0,
                theme::SWITCH_W,
                theme::SWITCH_H,
            );
            let rad = pill.h / 2.0;
            if *on {
                p.wash(
                    pill,
                    rad,
                    [theme::CREAM, theme::WARM, theme::WARM, theme::HONEY],
                );
            } else {
                p.fill_rrect(pill, rad, theme::SELECTED_BG);
            }
            p.rim(pill, rad);
            let kx = if *on {
                pill.right() - rad
            } else {
                pill.x + rad
            };
            let ky = pill.center().1;
            p.fill_circle(kx, ky + 1.0, rad - 2.0, Color::black(0.22));
            p.fill_circle(
                kx,
                ky,
                rad - 3.0,
                if *on { theme::INK } else { theme::TEXT },
            );
            if focused {
                p.focus(pill, rad);
            }
        }
        Control::Info { value } => {
            if row.id == settings::RowId::RemoteQr {
                if let Some(matrix) = &s.remote_qr {
                    crate::remote::panel::draw_qr(p, r, matrix);
                }
                return;
            }
            p.text(
                value,
                Rect::new(r.x + 14.0, r.y, r.w - 28.0, r.h),
                Align::Left,
                Font::BUTTON,
                theme::TEXT,
            );
        }
        Control::Action { value, button } => {
            let off = row.is_disabled(0);
            let b = SettingsPanel::action_button(r);
            p.text(
                value,
                Rect::new(r.x + 14.0, r.y, r.w - b.w - 14.0, r.h),
                Align::Left,
                Font::BUTTON,
                theme::TEXT,
            );
            let face = b.inflate(-4.0, -4.0);
            p.fill_rrect(
                face,
                radius - 4.0,
                if off { None } else { hl(Part::Next(i)) }.unwrap_or(theme::BUTTON_BG),
            );
            p.stroke_rrect(face, radius - 4.0, p.hairline, theme::BUTTON_BORDER);
            p.text(
                button,
                b,
                Align::Center,
                Font::BUTTON,
                if off {
                    theme::TEXT_DIM.faded(0.5)
                } else {
                    theme::TEXT
                },
            );
        }
        Control::Stepper { options, selected } => {
            let arrow = SettingsPanel::stepper_arrow_w();
            for (part, x, icon) in [
                (Part::Previous(i), r.x, Icon::ChevronLeft),
                (Part::Next(i), r.right() - arrow, Icon::ChevronRight),
            ] {
                let button = Rect::new(x, r.y, arrow, r.h);
                p.fill_rrect(
                    button.inflate(-4.0, -4.0),
                    radius - 4.0,
                    hl(part).unwrap_or(theme::BUTTON_BG),
                );
                let (cx, cy) = button.center();
                p.icon(icon, cx, cy, theme::PANEL_ICON_SIZE, theme::ICON);
            }
            let value = options.get(*selected).map_or("", String::as_str);
            p.text(
                value,
                Rect::new(r.x + arrow, r.y, r.w - 2.0 * arrow, r.h),
                Align::Center,
                Font::BUTTON,
                theme::TEXT,
            );
        }
        Control::Segmented { options, selected } => {
            let w = r.w / options.len().max(1) as f32;
            for (j, label) in options.iter().enumerate() {
                let seg = Rect::new(r.x + w * j as f32, r.y, w, r.h);
                let face = seg.inflate(-3.0, -3.0);
                if j == *selected {
                    p.fill_rrect(
                        Rect {
                            y: face.y + 1.5,
                            ..face
                        },
                        radius - 3.0,
                        Color::black(0.30),
                    );
                    p.fill_rrect(face, radius - 3.0, theme::SELECTED_BG);
                    p.wash(face, radius - 3.0, theme::GLASS_LIGHT);
                    p.rim(face, radius - 3.0);
                }
                let off = row.is_disabled(j);
                if let Some(bg) = hl(Part::Segment(i, j)).filter(|_| !off) {
                    p.fill_rrect(face, radius - 3.0, bg);
                }
                p.text(
                    label,
                    seg,
                    Align::Center,
                    Font::BUTTON,
                    if off {
                        theme::TEXT_DIM.faded(0.45)
                    } else if j == *selected {
                        theme::TEXT
                    } else {
                        theme::TEXT_DIM
                    },
                );
            }
        }
    }
    if let Some(detail) = &row.detail {
        p.text_wrapped(
            detail,
            Rect::new(
                r.x + 2.0,
                r.bottom() + settings::DETAIL_GAP - 2.0,
                r.w - 4.0,
                row.detail_height() - settings::DETAIL_GAP,
            ),
            Font::NOTE,
            theme::TEXT_DIM,
        );
    }
}
