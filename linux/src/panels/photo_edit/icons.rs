//! The icons of the editor.

use lanterna_core::panels::photo_edit::EditIcon;

use crate::draw::icons::Icon;

/// The icon that `EditIcon::symbol` names.
pub const fn symbol(icon: EditIcon) -> Icon {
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

/// The icon of the bar's button that opens the editor: the one of the Windows bar.
pub const BAR_ICON: Icon = Icon::Edit;
