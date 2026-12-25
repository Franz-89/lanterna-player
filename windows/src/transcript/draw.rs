//! The pixels of the transcript panel.

use lanterna_core::panels::transcript::Part;

use super::ui::TranscriptView;
use crate::draw::gfx::{Canvas, Result};
use crate::panels::overlay_draw::highlight;
use crate::platform::util::Rect;
use crate::theme;

/// How far the fill of a row goes beyond its words, into the padding of the panel.
const ROW_BLEED: f32 = 6.0;
const ROW_RADIUS: f32 = 7.0;
/// Between the edge of a button and its words.
const LABEL_PAD: f32 = 8.0;
/// What `Canvas::focus` reaches beyond the rectangle it is given: its offset and half its stroke.
const RING_REACH: f32 = 4.5;
/// Between a row and the fill of it, above and below.
const ROW_GAP: f32 = 1.0;

/// The fill of a row.
fn line_fill(row: Rect) -> Rect {
    Rect::new(
        row.x - ROW_BLEED,
        row.y + ROW_GAP,
        row.w + ROW_BLEED,
        (row.h - 2.0 * ROW_GAP).max(0.0),
    )
}

/// Where the focus ring of a row is asked for, for all of it to stay in the row: the list is cut
/// at its first and last line.
fn line_ring(fill: Rect) -> Rect {
    fill.inflate(-RING_REACH, ROW_GAP - RING_REACH)
}

fn rect(r: lanterna_core::controls::Rect) -> Rect {
    Rect::new(r.x, r.y, r.w, r.h)
}

pub(crate) fn draw(view: &TranscriptView, c: &Canvas) -> Result<()> {
    lines(view, c);
    message(view, c);
    buttons(view, c);
    Ok(())
}

fn lines(view: &TranscriptView, c: &Canvas) {
    let model = &view.model;
    let list = rect(model.list_rect());
    c.push_clip(Rect::new(
        list.x - ROW_BLEED,
        list.y,
        list.w + 2.0 * ROW_BLEED,
        list.h,
    ));
    for i in model.visible_lines() {
        let Some(line) = model.line(i) else { continue };
        let row = rect(model.line_rect(i));
        let fill = line_fill(row);
        let part = Part::Line(i);
        let current = model.current() == Some(i);
        if current {
            c.fill_rrect(fill, ROW_RADIUS, theme::WARM.with_alpha(0.16));
            c.fill_rrect(
                Rect::new(fill.x + 1.0, fill.y + 5.0, 2.0, (fill.h - 10.0).max(0.0)),
                1.0,
                theme::WARM,
            );
        }
        if let Some(bg) = highlight(model.hot, model.pressed, part) {
            c.fill_rrect(fill, ROW_RADIUS, bg);
        }
        let time = if current {
            theme::WARM
        } else {
            theme::TEXT_DIM
        };
        c.text(
            &lanterna_core::common::time_format::format_clock(line.start),
            rect(model.time_rect(i)),
            &view.text,
            time,
        );
        c.text(
            &line.text,
            rect(model.text_rect(i)),
            &view.text,
            theme::TEXT,
        );
        if let Some((translation, r)) = line.translation.as_ref().zip(model.translation_rect(i)) {
            c.text(translation, rect(r), &view.text, theme::TEXT_DIM);
        }
        if model.focus_visible && model.focus == part {
            c.focus(line_ring(fill), ROW_RADIUS - 3.0);
        }
    }
    c.pop_clip();
    if let Some(thumb) = model.thumb() {
        c.fill_rrect(rect(thumb), 1.5, theme::SLIDER_BUFFERED);
    }
}

fn message(view: &TranscriptView, c: &Canvas) {
    let Some((text, r)) = view.message() else {
        return;
    };
    if view.model.is_empty() {
        // Wrapped, in the middle of the room the lines would have.
        let h = view
            .fonts
            .wrapped_height(&text, &view.centred, r.w)
            .unwrap_or(r.h)
            .min(r.h);
        let middle = Rect::new(r.x, r.y + (r.h - h) / 2.0, r.w, h);
        c.text(&text, middle, &view.centred, theme::TEXT_DIM);
    } else {
        c.text(&text, r, &c.fonts.body_ellipsis, theme::TEXT_DIM);
    }
}

fn buttons(view: &TranscriptView, c: &Canvas) {
    let model = &view.model;
    for part in model.buttons() {
        let Some(r) = model.part_rect(part).map(rect) else {
            continue;
        };
        let room = (r.w - 2.0 * LABEL_PAD).max(0.0);
        let Some(label) = view.drawn_text(part, room) else {
            continue;
        };
        let radius = r.h / 2.0;
        let enabled = model.enabled(part);
        let on = part == Part::ShowTranslations && model.translations_shown();
        c.fill_rrect(r, radius, theme::BUTTON_BG);
        if on {
            c.fill_rrect(r, radius, theme::WARM.with_alpha(0.16));
        }
        if enabled && let Some(bg) = highlight(model.hot, model.pressed, part) {
            c.fill_rrect(r, radius, bg);
        }
        c.stroke_rrect(r, radius, c.hairline(), theme::BUTTON_BORDER);
        let color = match (enabled, on) {
            (false, _) => theme::TEXT_DIM.with_alpha(0.55),
            (true, true) => theme::WARM,
            (true, false) => theme::TEXT,
        };
        c.text(
            &label,
            r.inflate(-LABEL_PAD.min(r.w / 2.0), 0.0),
            &c.fonts.button,
            color,
        );
        if model.focus_visible && model.focus == part {
            c.focus(r, radius);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_of_a_line_stays_inside_its_row() {
        let row = Rect::new(16.0, 0.0, 400.0, 30.0);
        let outer = line_ring(line_fill(row)).inflate(RING_REACH, RING_REACH);
        assert!(outer.y >= row.y && outer.y + outer.h <= row.y + row.h);
        assert!(outer.x >= row.x - ROW_BLEED && outer.x + outer.w <= row.x + row.w);
    }
}
