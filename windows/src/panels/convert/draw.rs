//! Drawing of the conversion panel: what the model places is painted where it says.

use lanterna_core::convert::Kind;
use lanterna_core::panels::viewport_height;
use lanterna_kit::controls::{draw_choice_face, draw_control_frame};

use super::{BlockKind, ConvertPanel, Part, PartView, cut_path};
use crate::draw::gfx::{Align, Canvas, Result};
use crate::panels::overlay_draw::{
    OverlayHeader, draw_clipped, draw_header, draw_scrollbar, highlight,
};
use crate::platform::util::Rect;
use crate::theme;

/// Height of the name of a failed file; the reason stands under it.
const NAME_H: f32 = 21.0;
const FAILURE_RADIUS: f32 = 6.0;

pub fn draw(p: &ConvertPanel, c: &Canvas) -> Result<()> {
    let w = theme::SETTINGS_W;
    let head = theme::SETTINGS_HEADER_H;
    draw_header(
        c,
        OverlayHeader {
            title: p.title(),
            title_w: w - 2.0 * theme::SETTINGS_PAD - 40.0,
            panel_w: w,
            close_fill: highlight(p.hot, p.pressed, Part::Close),
            close_focused: p.focus_visible && p.focus == Part::Close,
        },
    );

    let viewport = viewport_height(p.height);
    let result = draw_clipped(c, Rect::new(0.0, head, w, viewport), || draw_content(p, c));
    draw_scrollbar(c, head, viewport, w - 9.0, p.scroll, p.max_scroll(), 0.0);
    result
}

/// The rectangle around the qualities of `kind` when they stand side by side: they are one control.
fn segmented(parts: &[PartView], kind: Kind) -> Option<Rect> {
    let mut of_kind = parts
        .iter()
        .filter(|p| matches!(p.part, Part::Quality(k, _) if k == kind));
    let first = of_kind.next()?.rect;
    let mut right = first.right();
    for p in of_kind {
        if p.rect.y != first.y {
            return None;
        }
        right = right.max(p.rect.right());
    }
    Some(Rect::new(first.x, first.y, right - first.x, first.h))
}

fn draw_content(p: &ConvertPanel, c: &Canvas) -> Result<()> {
    for block in p.blocks() {
        let r = block.rect;
        match block.kind {
            BlockKind::Heading => c.text(&block.text, r, &c.fonts.body, theme::WARM),
            BlockKind::Line => c.text(&block.text, r, &c.fonts.body_ellipsis, theme::TEXT_DIM),
            BlockKind::Path => {
                let format = &c.fonts.note;
                let shown = cut_path(&block.text, |s| c.fonts.measure(s, format) <= r.w);
                c.text(&shown, r, format, theme::TEXT_DIM);
            }
            BlockKind::Note => c.text(&block.text, r, &c.fonts.note_wrap, theme::TEXT_DIM),
            BlockKind::Warning => {
                c.text(&block.text, r, &c.fonts.note_wrap, theme::NOTICE_WARNING);
            }
            BlockKind::Progress(share) => {
                let radius = r.h / 2.0;
                c.fill_rrect(r, radius, theme::SLIDER_REST);
                let done = r.w * share.clamp(0.0, 1.0);
                if done > 0.0 {
                    c.fill_rrect(Rect::new(r.x, r.y, done.max(r.h), r.h), radius, theme::WARM);
                }
            }
        }
    }
    let parts = p.parts();
    let joined: Vec<Kind> = [Kind::Audio, Kind::Picture, Kind::Video]
        .into_iter()
        .filter(|&kind| {
            let frame = segmented(&parts, kind);
            if let Some(frame) = frame {
                draw_control_frame(c, frame, false);
            }
            frame.is_some()
        })
        .collect();
    for part in parts.iter().filter(|part| part.part != Part::Close) {
        let in_row = matches!(part.part, Part::Quality(kind, _) if joined.contains(&kind));
        draw_part(p, c, part, in_row)?;
    }
    Ok(())
}

fn draw_part(p: &ConvertPanel, c: &Canvas, part: &PartView, in_row: bool) -> Result<()> {
    let r = part.rect;
    let focused = p.focus_visible && p.focus == part.part;
    let radius = theme::CONTROL_RADIUS;
    if let Part::Failure(_) = part.part {
        // A list item: nothing happens on a click, so it does not light up.
        c.text(
            &part.text,
            Rect::new(r.x, r.y, r.w, NAME_H),
            &c.fonts.body_ellipsis,
            theme::TEXT,
        );
        c.text(
            &part.detail,
            Rect::new(r.x, r.y + NAME_H, r.w, (r.h - NAME_H).max(0.0)),
            &c.fonts.note_wrap,
            theme::TEXT_DIM,
        );
        if focused {
            // Wider than the text, and inside the row so that the clip does not cut it.
            c.focus(r.inflate(6.0, -1.0), FAILURE_RADIUS);
        }
        return Ok(());
    }
    let hovered = highlight(p.hot, p.pressed, part.part).filter(|_| part.enabled);
    // A choice of several shows which one is taken; a button the panel waits for is raised.
    let raised = match part.selected {
        Some(selected) => selected,
        None => part.primary && part.enabled,
    };
    let face = r.inflate(-3.0, -3.0);
    if !in_row {
        draw_control_frame(c, r, false);
    }
    draw_choice_face(c, face, radius - 3.0, raised, hovered)?;
    if part.primary && part.enabled {
        c.stroke_rrect(r, radius, 1.5, theme::WARM);
    }
    if focused {
        let (ring, corner) = if in_row {
            (face, radius - 3.0)
        } else {
            (r, radius)
        };
        c.focus(ring, corner);
    }
    let color = if !part.enabled {
        theme::ICON_DISABLED
    } else if part.selected == Some(false) && !part.primary {
        theme::TEXT_DIM
    } else {
        theme::TEXT
    };
    c.label(&part.text, r.inflate(-4.0, 0.0), Align::Center, color);
    Ok(())
}
