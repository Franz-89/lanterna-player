//! The plain geometry and rules of the photo editor: the room of the picture beside the panel, the crop frame's
//! pieces, the name tip, and which keys belong to the panel. Nothing here touches the toolkit.

use lanterna_core::input::{Key, Mods};
use lanterna_core::panels::photo_edit::{EditKey, Page, PictureCursor};
use lanterna_core::{MediaProfile, theme};

use crate::controls::layout::Rect;

/// Least width of the picture beside the panel, in dip. In a narrower window the panel covers the picture.
pub const PICTURE_MIN_W: f32 = 240.0;
/// Length of the arms of a crop handle, in dip.
pub const ARM: f32 = 18.0;
/// Height of the tip with the name of a part, its padding, and the space between it and the part.
pub const TIP_H: f32 = 28.0;
pub const TIP_PAD: f32 = 10.0;
const TIP_GAP: f32 = 6.0;

/// Width in dip of the picture in a window `window_w` wide while the editor is open.
pub fn picture_width(window_w: f32) -> f32 {
    // As far from the panel as the panel is from the window, so that the frame can be taken hold of there.
    let panel = theme::SETTINGS_W + 2.0 * theme::SETTINGS_INSET;
    let left = window_w - panel;
    if left >= PICTURE_MIN_W {
        left.round()
    } else {
        window_w
    }
}

/// What the picture leaves free on the right of a window `window_w` wide, in whole dip.
pub fn picture_margin(window_w: f32) -> i32 {
    (window_w - picture_width(window_w)).max(0.0).round() as i32
}

/// What the viewer offers for a picture that is open in the editor: nothing that changes how the picture is shown,
/// other than zoom and pan.
pub const fn profile_while_editing(profile: MediaProfile) -> MediaProfile {
    MediaProfile {
        rotate: false,
        slideshow: false,
        view360: false,
        fill_screen: false,
        aspect: false,
        cast: false,
        ..profile
    }
}

/// Whether what waits for the editor to close still does: a save runs, after which it may close, or the question is
/// open.
pub fn still_leaving(page: Option<Page>, saving: bool) -> bool {
    saving || page == Some(Page::Close)
}

/// The key of the panel for a key of the keyboard; `delete` is the Delete key, which the core's table lacks.
pub fn edit_key_of(key: Option<Key>, delete: bool, shift: bool) -> Option<EditKey> {
    if delete {
        return Some(EditKey::Delete);
    }
    Some(match key? {
        Key::Left => EditKey::Left,
        Key::Right => EditKey::Right,
        Key::Up => EditKey::Up,
        Key::Down => EditKey::Down,
        Key::Tab => EditKey::Tab { backwards: shift },
        Key::PageUp => EditKey::PageUp,
        Key::PageDown => EditKey::PageDown,
        Key::Home => EditKey::Home,
        Key::End => EditKey::End,
        Key::Enter => EditKey::Enter,
        Key::Space => EditKey::Space,
        _ => return None,
    })
}

pub const fn is_arrow(key: EditKey) -> bool {
    matches!(
        key,
        EditKey::Left | EditKey::Right | EditKey::Up | EditKey::Down
    )
}

/// The panel takes `key` with these modifiers. Alt resizes the crop frame and is for nothing else.
pub const fn takes_key(key: EditKey, mods: Mods, on_frame: bool) -> bool {
    !mods.primary && (!mods.alt || (on_frame && is_arrow(key)))
}

/// Where the tip with a name of width `w` goes: above the part, or below it when there is no room above.
pub fn tip_rect(part: Rect, w: f32) -> Rect {
    let inset = theme::SETTINGS_INSET;
    let x = (part.center().0 - w / 2.0).clamp(inset, (theme::SETTINGS_W - inset - w).max(inset));
    let above = part.y - TIP_H - TIP_GAP;
    let y = if above >= inset {
        above
    } else {
        part.bottom() + TIP_GAP
    };
    Rect::new(x, y, w, TIP_H)
}

/// The frame around the whole picture lies on the border of the surface: it is drawn far enough inside for its
/// handles to show whole.
pub fn whole_at_the_border(r: Rect, size: (f32, f32), by: f32) -> Rect {
    let inside = |at: f32, end: f32| {
        if at.abs() < by {
            by
        } else if (end - at).abs() < by {
            end - by
        } else {
            at
        }
    };
    let (x, right) = (inside(r.x, size.0), inside(r.right(), size.0));
    let (y, bottom) = (inside(r.y, size.1), inside(r.bottom(), size.1));
    Rect::new(x, y, right - x, bottom - y)
}

/// What of a surface of `size` is outside `r`: above, below, left, right.
pub fn outside(size: (f32, f32), r: Rect) -> [Rect; 4] {
    let (w, h) = size;
    let (x1, y1) = (r.x.clamp(0.0, w), r.y.clamp(0.0, h));
    let (x2, y2) = (r.right().clamp(x1, w), r.bottom().clamp(y1, h));
    [
        Rect::new(0.0, 0.0, w, y1),
        Rect::new(0.0, y2, w, h - y2),
        Rect::new(0.0, y1, x1, y2 - y1),
        Rect::new(x2, y1, w - x2, y2 - y1),
    ]
}

/// The strokes of the handles, `width` thick: two at each corner, one in the middle of each edge.
pub fn handle_arms(r: Rect, width: f32) -> Vec<((f32, f32), (f32, f32))> {
    let arm = ARM.min(r.w / 3.0).min(r.h / 3.0);
    // Reaches the outer side of the other arm, so that the corner is full.
    let over = width / 2.0;
    let (cx, cy) = r.center();
    let mut arms = Vec::with_capacity(12);
    for (x, dx) in [(r.x, 1.0), (r.right(), -1.0)] {
        for (y, dy) in [(r.y, 1.0), (r.bottom(), -1.0)] {
            arms.push(((x - dx * over, y), (x + dx * arm, y)));
            arms.push(((x, y - dy * over), (x, y + dy * arm)));
        }
        arms.push(((x, cy - arm / 2.0), (x, cy + arm / 2.0)));
    }
    for y in [r.y, r.bottom()] {
        arms.push(((cx - arm / 2.0, y), (cx + arm / 2.0, y)));
    }
    arms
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
