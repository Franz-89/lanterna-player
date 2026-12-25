//! What the screen reader is told of the panel that converts files: everything in reading order,
//! the failed files as items of a list.

use super::*;
use crate::panels::convert::{BlockKind, ConvertPanel, Item};
use crate::theme;
use lanterna_core::panels::viewport_height;

pub(super) fn convert_specs(c: &ConvertPanel, at: Rect, out: &mut Vec<Spec>) {
    out.push(Spec::new(Key::Convert, None, Role::Group, c.title(), at));
    let parent = Some(Key::Convert);
    let shown = Rect::new(
        0.0,
        theme::SETTINGS_HEADER_H,
        theme::SETTINGS_W,
        viewport_height(c.height),
    );
    // What is scrolled out of the panel has no place on screen: it keeps an empty one.
    let seen = |r: Rect| {
        if r.bottom() <= shown.y || r.y >= shown.bottom() {
            Rect::default()
        } else {
            r
        }
    };
    let (parts, blocks) = (c.parts(), c.blocks());
    let failed: Vec<Rect> = parts
        .iter()
        .filter(|p| matches!(p.part, ConvertPart::Failure(_)))
        .map(|p| p.rect)
        .collect();
    let list = match (failed.first(), failed.last()) {
        (Some(first), Some(last)) => Rect::new(first.x, first.y, first.w, last.bottom() - first.y),
        _ => Rect::default(),
    };
    let mut listed = false;
    for item in c.reading_order() {
        match item {
            Item::Block(i) => {
                let Some(block) = blocks.get(i) else {
                    continue;
                };
                let role = match block.kind {
                    BlockKind::Progress(_) => Role::Progress,
                    _ => Role::Label,
                };
                let mut s = Spec::new(
                    Key::ConvertBlock(block.id),
                    parent,
                    role,
                    block.text.clone(),
                    seen(block.rect),
                );
                if let BlockKind::Progress(share) = block.kind {
                    s.range = Some(Range {
                        min: 0.0,
                        max: 100.0,
                        // Whole, so that it changes only when what is said of it does.
                        now: (f64::from(share.clamp(0.0, 1.0)) * 100.0).floor(),
                        text: None,
                    });
                }
                out.push(s);
            }
            Item::Part(i) => {
                let Some(view) = parts.get(i) else {
                    continue;
                };
                let focused = c.focus_visible && c.focus == view.part;
                let mut s = if matches!(view.part, ConvertPart::Failure(_)) {
                    if !std::mem::replace(&mut listed, true) {
                        out.push(Spec::new(
                            Key::ConvertList,
                            parent,
                            Role::List,
                            c.failures_name(),
                            seen(list),
                        ));
                    }
                    let bounds = if seen(view.rect) == Rect::default() {
                        Rect::default()
                    } else {
                        let r = view.rect;
                        Rect::new(r.x - list.x, r.y - list.y, r.w, r.h)
                    };
                    Spec::new(
                        Key::ConvertPart(view.part),
                        Some(Key::ConvertList),
                        Role::ListItem,
                        view.name.clone(),
                        bounds,
                    )
                } else {
                    let role = if view.selected.is_some() {
                        Role::Radio
                    } else {
                        Role::Button
                    };
                    let bounds = if view.part == ConvertPart::Close {
                        view.rect
                    } else {
                        seen(view.rect)
                    };
                    Spec::new(
                        Key::ConvertPart(view.part),
                        parent,
                        role,
                        view.name.clone(),
                        bounds,
                    )
                };
                s.checked = view.selected;
                s.enabled = view.enabled;
                s.focusable = view.enabled;
                s.focused = focused;
                out.push(s);
            }
        }
    }
}
