//! The settings overlay on the right edge of the window, also used for the panels that list facts (statistics, picture
//! information) and for the phone remote. The rows, the geometry and the behaviour are the core's; this measures the
//! texts and draws.

pub use lanterna_core::panels::PanelKey;
pub use lanterna_core::panels::settings::*;
use lanterna_core::panels::viewport_height;

use crate::draw::gfx::{Align, Canvas, Fonts, Result};
use crate::input::text_of;
use crate::panels::overlay_draw::{
    OverlayHeader, draw_clipped, draw_header, draw_scrollbar, highlight,
};
use crate::platform::util::Rect;
use crate::strings;
use crate::theme;
use lanterna_kit::controls::{draw_control_frame, draw_stepper, draw_switch};

pub fn rows_panel(kind: PanelKind, rows: Vec<Row>, height: f32) -> SettingsPanel {
    let texts = PanelTexts {
        text: text_of,
        note_height: std::rc::Rc::new(note_height),
        setting: std::rc::Rc::new(|| NoteSetting {
            language: strings::language().code(),
            // DirectWrite measures in dip, whatever the scale of the screen.
            scale: 1.0,
        }),
    };
    SettingsPanel::new(kind, rows, height, texts)
}

/// The rows of an app whose hardware is `models`, with no speech models on the disk and no update check made.
#[cfg(test)]
pub fn rows_with(s: &lanterna_core::Settings, models: &ModelsView) -> Vec<Row> {
    let facts = SettingsFacts {
        speech_bytes: 0,
        models: &models.facts(&text_of),
        updates: Some(Updates {
            automatic: true,
            check: &UpdateCheckStatus::Idle,
            version: env!("CARGO_PKG_VERSION"),
        }),
        saves_beside_videos: true,
    };
    settings_rows(s, &facts, &text_of)
}

thread_local! {
    static FONTS: std::cell::RefCell<Option<(strings::Lang, Fonts)>> =
        const { std::cell::RefCell::new(None) };
}

/// Measures wrapped small-note height in dip using DirectWrite (matching [`Canvas`]'s `note_wrap`), falling back to a
/// conservative line estimate if DirectWrite is unavailable.
fn note_height(text: &str, width: f32) -> f32 {
    let lang = strings::language();
    let measured = FONTS.with(|cell| {
        let mut slot = cell.borrow_mut();
        if !slot.as_ref().is_some_and(|(cached, _)| *cached == lang) {
            *slot = Fonts::for_language(lang).ok().map(|f| (lang, f));
        }
        slot.as_ref()
            .and_then(|(_, fonts)| fonts.wrapped_height(text, &fonts.note_wrap, width).ok())
    });
    measured.unwrap_or_else(|| {
        let chars_per_line = (width / 7.0).floor().max(1.0) as usize;
        let lines: usize = text
            .split('\n')
            .map(|line| line.chars().count().div_ceil(chars_per_line).max(1))
            .sum();
        lines as f32 * 16.0
    })
}

pub fn draw(p: &SettingsPanel, c: &Canvas) -> Result<()> {
    let w = theme::SETTINGS_W;
    let head = theme::SETTINGS_HEADER_H;
    draw_header(
        c,
        OverlayHeader {
            title: text_of(p.kind.title()),
            title_w: 220.0,
            panel_w: w,
            close_fill: highlight(p.hot, p.pressed, Part::Close),
            close_focused: p.focus_visible && p.focus == Stop::Close,
        },
    );

    // Always balance the clip, including on a failed brush allocation.
    let viewport = viewport_height(p.height);
    let result = draw_clipped(c, Rect::new(0.0, head, w, viewport), || draw_rows(p, c));
    draw_scrollbar(c, head, viewport, w - 9.0, p.scroll, p.max_scroll(), 0.0);
    result
}

fn draw_rows(p: &SettingsPanel, c: &Canvas) -> Result<()> {
    for (i, row) in p.rows().iter().enumerate() {
        if let Some(heading) = row.id.heading() {
            c.text(
                text_of(heading),
                p.heading_rect(i),
                &c.fonts.body,
                theme::WARM,
            );
        }
        if p.is_row_visible(i) {
            draw_row(p, c, i, row)?;
        }
    }
    if p.kind.has_footnote() {
        c.text(
            strings::settings_footnote(),
            p.footnote_rect(),
            &c.fonts.note_wrap,
            theme::TEXT_DIM,
        );
    }
    Ok(())
}

fn draw_row(p: &SettingsPanel, c: &Canvas, i: usize, row: &Row) -> Result<()> {
    let r = p.control_rect(i);
    let focused = p.focus_visible && p.focus == Stop::Row(i);
    let radius = theme::CONTROL_RADIUS;
    let is_switch = matches!(row.control, Control::Switch { .. });
    if let Some(bg) = highlight(p.hot, p.pressed, Part::Toggle(i)).filter(|_| is_switch) {
        c.fill_rrect(r.inflate(8.0, 0.0), radius, bg.faded(0.55));
    }
    c.text(row.label, p.label_rect(i), &c.fonts.body, theme::TEXT);
    if let Some(hint) = row.hint_text() {
        c.text(hint, p.hint_rect(i), &c.fonts.note_wrap, theme::TEXT_DIM);
    }
    if !is_switch && !row.is_info() {
        draw_control_frame(c, r, focused);
    }
    match &row.control {
        Control::Info { value } => {
            c.text(value, r, &c.fonts.note_wrap, theme::TEXT_DIM);
            if row.id == RowId::RemoteQr
                && let Some(matrix) = &p.remote_qr
            {
                crate::phone_remote::panel::draw_qr(c, r, matrix);
            }
        }
        Control::Switch { on } => {
            let pill = Rect::new(
                r.right() - theme::SWITCH_W,
                p.switch_center(i) - theme::SWITCH_H / 2.0,
                theme::SWITCH_W,
                theme::SWITCH_H,
            );
            draw_switch(c, pill, *on, focused)?;
        }
        Control::Stepper { options, selected } => {
            let value = options.get(*selected).map_or("", String::as_str);
            draw_stepper(
                c,
                r,
                value,
                [
                    highlight(p.hot, p.pressed, Part::Previous(i)),
                    highlight(p.hot, p.pressed, Part::Next(i)),
                ],
            )?;
        }
        Control::Action {
            value,
            button,
            enabled,
        } => {
            let b = SettingsPanel::action_button(r);
            c.label(
                value,
                Rect::new(r.x + 14.0, r.y, r.w - b.w - 14.0, r.h),
                Align::Left,
                theme::TEXT,
            );
            let face = b.inflate(-4.0, -4.0);
            c.fill_rrect(
                face,
                radius - 4.0,
                highlight(p.hot, p.pressed, Part::Next(i)).unwrap_or(theme::BUTTON_BG),
            );
            c.stroke_rrect(face, radius - 4.0, c.hairline(), theme::BUTTON_BORDER);
            c.label(
                button,
                b,
                Align::Center,
                if *enabled {
                    theme::TEXT
                } else {
                    theme::ICON_DISABLED
                },
            );
        }
        Control::Segmented {
            options, selected, ..
        } => {
            for (j, label) in options.iter().enumerate() {
                let Some(seg) = p.segment_rect(i, j) else {
                    continue;
                };
                let face = seg.inflate(-3.0, -3.0);
                let disabled = row.is_disabled(j);
                let is_selected = !disabled && j == *selected;
                if is_selected {
                    c.fill_rrect(
                        Rect {
                            y: face.y + 1.5,
                            ..face
                        },
                        radius - 3.0,
                        theme::Color::black(0.30),
                    );
                    c.fill_rrect(face, radius - 3.0, theme::SELECTED_BG);
                    c.wash(face, radius - 3.0, theme::GLASS_LIGHT)?;
                    c.rim(face, radius - 3.0)?;
                }
                if !disabled && let Some(bg) = highlight(p.hot, p.pressed, Part::Segment(i, j)) {
                    c.fill_rrect(face, radius - 3.0, bg);
                }
                let color = if disabled {
                    theme::ICON_DISABLED
                } else if is_selected {
                    theme::TEXT
                } else {
                    theme::TEXT_DIM
                };
                c.label(label, seg, Align::Center, color);
            }
        }
    }
    Ok(())
}
