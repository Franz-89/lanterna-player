//! The icons of the editor.

use lanterna_core::panels::photo_edit::EditIcon;

use crate::draw::gfx::{Canvas, Result};
use crate::draw::icons::Icon;
use crate::platform::util::Rect;
use crate::theme::Color;

/// The icon of the repo that stands for `icon`. The ones that `EditIcon::symbol` names are not all in
/// `shared/icons/material`: until they are, the closest one takes their place.
pub(super) const fn symbol(icon: EditIcon) -> Icon {
    match icon {
        EditIcon::Crop => Icon::Fullscreen,
        EditIcon::Light => Icon::Bedtime,
        EditIcon::Color => Icon::MotionPhotosOn,
        EditIcon::Curves => Icon::GraphicEq,
        EditIcon::Effects => Icon::DeployedCode,
        EditIcon::TurnLeft => Icon::Replay,
        EditIcon::TurnRight => Icon::RotateRight,
        EditIcon::Mirror => Icon::Rotation3d,
        EditIcon::Undo => Icon::ChevronLeft,
        EditIcon::Redo => Icon::ChevronRight,
        EditIcon::Reset => Icon::CenterFocusStrong,
        EditIcon::Compare => Icon::Slideshow,
    }
}

pub(super) fn draw(c: &Canvas, icon: EditIcon, r: Rect, size: f32, color: Color) -> Result<()> {
    c.icon(symbol(icon), r, size, color)
}
