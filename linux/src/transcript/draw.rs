//! The pixels of the transcript panel.

use gtk::prelude::*;
use lanterna_core::common::time_format::format_clock;
use lanterna_core::panels::transcript::Part;

use super::ui::{TranscriptView, message_text};
use crate::controls::layout::Rect;
use crate::draw::paint::{Align, Font, Painter};
use crate::panels::panel::highlight;
use crate::theme;

/// How far the fill of a row goes beyond its words, into the padding of the panel.
const ROW_BLEED: f32 = 6.0;
const ROW_RADIUS: f32 = 7.0;
/// Between the edge of a button and its words.
const LABEL_PAD: f32 = 8.0;
/// What `Painter::focus` reaches beyond the rectangle it is given.
const RING_REACH: f32 = 3.0;
/// Between a row and the fill of it, above and below.
const ROW_GAP: f32 = 1.0;
/// About the height of a line of the message: how many of them fit in the empty list.
const MESSAGE_LINE: f32 = 20.0;

/// Draws the panel at `area` of the layer.
pub(crate) fn draw(p: &Painter, view: &TranscriptView, area: Rect) {
    p.push_clip(area);
    p.snap.save();
    p.translate(area.x, area.y);
    lines(p, view);
    message(p, view);
    buttons(p, view);
    p.snap.restore();
    p.pop();
}

fn lines(p: &Painter, view: &TranscriptView) {
    let model = &view.model;
    let list = model.list_rect();
    p.push_clip(Rect::new(
        list.x - ROW_BLEED,
        list.y,
        list.w + 2.0 * ROW_BLEED,
        list.h,
    ));
    for i in model.visible_lines() {
        let Some(line) = model.line(i) else { continue };
        let row = model.line_rect(i);
        // The fill of a row, and the ring inside it: the list is cut at its first and last line.
        let fill = Rect::new(
            row.x - ROW_BLEED,
            row.y + ROW_GAP,
            row.w + ROW_BLEED,
            (row.h - 2.0 * ROW_GAP).max(0.0),
        );
        let part = Part::Line(i);
        let current = model.current() == Some(i);
        if current {
            p.fill_rrect(fill, ROW_RADIUS, theme::WARM.with_alpha(0.16));
            p.fill_rrect(
                Rect::new(fill.x + 1.0, fill.y + 5.0, 2.0, (fill.h - 10.0).max(0.0)),
                1.0,
                theme::WARM,
            );
        }
        if let Some(bg) = highlight(model.hot, model.pressed, part) {
            p.fill_rrect(fill, ROW_RADIUS, bg);
        }
        let time = if current {
            theme::WARM
        } else {
            theme::TEXT_DIM
        };
        p.text_wrapped(
            &format_clock(line.start),
            model.time_rect(i),
            Font::BODY,
            time,
        );
        p.text_wrapped(&line.text, model.text_rect(i), Font::BODY, theme::TEXT);
        if let Some((translation, r)) = line.translation.as_ref().zip(model.translation_rect(i)) {
            p.text_wrapped(translation, r, Font::BODY, theme::TEXT_DIM);
        }
        if model.focus_visible && model.focus == part {
            p.focus(
                fill.inflate(-RING_REACH, ROW_GAP - RING_REACH),
                ROW_RADIUS - RING_REACH,
            );
        }
    }
    p.pop();
    if let Some(thumb) = model.thumb() {
        p.fill_rrect(thumb, 1.5, theme::SLIDER_BUFFERED);
    }
}

fn message(p: &Painter, view: &TranscriptView) {
    let Some((message, r)) = view.model.message() else {
        return;
    };
    let text = message_text(message);
    if view.model.is_empty() {
        // Wrapped, in the middle of the room the lines would have.
        let lines = (r.h / MESSAGE_LINE).max(1.0) as usize;
        p.text_block(&text, r, Align::Center, Font::BODY, theme::TEXT_DIM, lines);
    } else {
        p.text(&text, r, Align::Left, Font::BODY, theme::TEXT_DIM);
    }
}

fn buttons(p: &Painter, view: &TranscriptView) {
    let model = &view.model;
    for part in model.buttons() {
        let Some(r) = model.part_rect(part) else {
            continue;
        };
        let Some((mut label, name)) = view.button_texts(part) else {
            continue;
        };
        // The Language button says what it is where that fits, else only what is chosen.
        if part == Part::Language && p.measure(&name, Font::BUTTON) <= r.w - 2.0 * LABEL_PAD {
            label = name;
        }
        let radius = r.h / 2.0;
        let enabled = model.enabled(part);
        let on = part == Part::ShowTranslations && model.translations_shown();
        p.fill_rrect(r, radius, theme::BUTTON_BG);
        if on {
            p.fill_rrect(r, radius, theme::WARM.with_alpha(0.16));
        }
        if enabled && let Some(bg) = highlight(model.hot, model.pressed, part) {
            p.fill_rrect(r, radius, bg);
        }
        p.stroke_rrect(r, radius, p.hairline, theme::BUTTON_BORDER);
        let color = match (enabled, on) {
            (false, _) => theme::TEXT_DIM.with_alpha(0.55),
            (true, true) => theme::WARM,
            (true, false) => theme::TEXT,
        };
        p.text(
            &label,
            r.inflate(-LABEL_PAD.min(r.w / 2.0), 0.0),
            Align::Center,
            Font::BUTTON,
            color,
        );
        if model.focus_visible && model.focus == part {
            p.focus(r, radius);
        }
    }
}
