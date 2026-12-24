//! What the screen reader is told about the photo editor: its panel as a group of named parts, and the crop frame over
//! the picture as one element.

use lanterna_core::panels::photo_edit::{PartId, PartKind, PartView};

use super::*;
use crate::panels::photo_edit::EditUi;

/// The role, state and value of a part, as the Windows app gives them to UI Automation (`Tab` is a tab item, a
/// choice a radio button, a toggle a switch, a graph a group).
fn part_spec(part: &PartView, pane: Key) -> Option<Spec> {
    // What is scrolled out of sight is not there for a screen reader.
    let bounds = part.visible()?;
    let key = Key::EditPart(part.id);
    let mut s = Spec::new(key, Some(pane), Role::Label, part.name.clone(), bounds);
    s.enabled = part.enabled;
    let control = |s: &mut Spec, role| {
        s.role = role;
        s.focusable = part.enabled;
        s.focused = part.focused;
    };
    match &part.kind {
        PartKind::Title | PartKind::Label | PartKind::Note => {}
        PartKind::Close | PartKind::Button { .. } => control(&mut s, Role::Button),
        PartKind::Tab { selected, .. } => {
            control(&mut s, Role::Tab);
            s.selected = Some(*selected);
        }
        PartKind::Segment { selected } => {
            control(&mut s, Role::Radio);
            s.checked = Some(*selected);
        }
        PartKind::Toggle { on, .. } => {
            control(&mut s, Role::Switch);
            s.checked = Some(*on);
        }
        PartKind::Slider { range, .. } => {
            control(&mut s, Role::Slider);
            s.range = Some(Range {
                min: range.min,
                max: range.max,
                now: range.value,
                text: Some(part.value.clone()).filter(|v| !v.is_empty()),
            });
        }
        PartKind::Graph(_) => control(&mut s, Role::Group),
    }
    if !part.value.is_empty() && s.range.is_none() {
        s.description = Some(part.value.clone());
    }
    Some(s)
}

/// The panel with its parts, then the crop frame. `at` is the panel in the layer.
pub(super) fn edit_specs(e: &EditUi, at: Rect, out: &mut Vec<Spec>) {
    let panel = &e.panel;
    let parts = panel.parts();
    let title = parts
        .iter()
        .find(|p| p.id == PartId::Title)
        .map(|p| p.name.clone())
        .unwrap_or_default();
    out.push(Spec::new(Key::EditPane, None, Role::Group, title, at));
    out.extend(parts.iter().filter_map(|p| part_spec(p, Key::EditPane)));
    if let Some(frame) = panel.crop_frame().filter(|_| !e.closed) {
        let scale = e.scale.max(f64::MIN_POSITIVE);
        let [x, y, w, h] = frame.rect().map(|v| (v / scale) as f32);
        let (name, value) = panel.crop_frame_text();
        let mut s = Spec::new(
            Key::EditPart(PartId::CropFrame),
            None,
            Role::Group,
            name,
            Rect::new(x, y, w, h),
        );
        s.description = Some(value);
        s.focusable = true;
        s.focused = panel.focus() == PartId::CropFrame;
        out.push(s);
    }
}
