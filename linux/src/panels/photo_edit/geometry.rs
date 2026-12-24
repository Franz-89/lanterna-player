//! What of the photo editor's geometry and look is the toolkit's: the picture's margin and the names of the cursors.

use lanterna_core::panels::photo_edit::{PictureCursor, picture_width};

/// What the picture leaves free on the right of a window `window_w` wide, in whole dip.
pub fn picture_margin(window_w: f32) -> i32 {
    (window_w - picture_width(window_w, 1.0)).max(0.0).round() as i32
}

/// The name of the cursor of the theme that shows what the pointer would take hold of on the picture.
pub const fn cursor_name(cursor: PictureCursor) -> &'static str {
    match cursor {
        PictureCursor::Move => "move",
        PictureCursor::ResizeX => "ew-resize",
        PictureCursor::ResizeY => "ns-resize",
        PictureCursor::ResizeFalling => "nwse-resize",
        PictureCursor::ResizeRising => "nesw-resize",
        PictureCursor::Pick => "crosshair",
    }
}
