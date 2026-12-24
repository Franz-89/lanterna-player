//! The icons of the editor.

use lanterna_core::panels::photo_edit::EditIcon;

use crate::draw::gfx::{Canvas, Result};
use crate::draw::icons::Icon;
use crate::platform::util::Rect;
use crate::theme::Color;

/// The icon that `EditIcon::symbol` names.
pub(super) const fn symbol(icon: EditIcon) -> Icon {
    match icon {
        EditIcon::Crop => Icon::Crop,
        EditIcon::Light => Icon::Exposure,
        EditIcon::Color => Icon::Palette,
        EditIcon::Curves => Icon::ShowChart,
        EditIcon::Effects => Icon::FilterVintage,
        EditIcon::TurnLeft => Icon::RotateLeft,
        EditIcon::TurnRight => Icon::RotateRight,
        EditIcon::Mirror => Icon::Flip,
        EditIcon::Undo => Icon::Undo,
        EditIcon::Redo => Icon::Redo,
        EditIcon::Reset => Icon::RestartAlt,
        EditIcon::Compare => Icon::Compare,
    }
}

pub(super) fn draw(c: &Canvas, icon: EditIcon, r: Rect, size: f32, color: Color) -> Result<()> {
    c.icon(symbol(icon), r, size, color)
}
