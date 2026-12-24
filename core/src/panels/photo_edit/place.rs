//! Where things go around the panel: the room of the picture beside it, and the name of a part near that part.

use std::time::Duration;

use super::{EditPanel, PartKind, PartView, Tab};
use crate::controls::Rect;
use crate::theme::{SETTINGS_INSET, SETTINGS_W};

/// Least width of the picture beside the panel, in dip. In a narrower window the panel covers the picture.
const PICTURE_MIN_W: f32 = 240.0;
/// How long after a change the place of the picture is read again, and how often: the player reports the size of its
/// surface, the zoom and the crop tool a few frames later.
pub const PICTURE_FOLLOW: Duration = Duration::from_millis(600);
pub const PICTURE_FOLLOW_EVERY: Duration = Duration::from_millis(30);
/// Height of the tip with the name of a part, and the padding on its sides, in dip.
pub const TIP_H: f32 = 28.0;
pub const TIP_PAD: f32 = 10.0;
/// Between the tip and its part.
const TIP_GAP: f32 = 6.0;

/// Width of the picture in a window `window_w` wide while the editor is open, in whole units. `scale` is how many of
/// the units of `window_w` make a dip: 1 for dips, the scale of the screen for pixels.
pub fn picture_width(window_w: f32, scale: f32) -> f32 {
    // As far from the panel as the panel is from the window, so that the frame can be taken hold of there.
    let left = window_w - (SETTINGS_W + 2.0 * SETTINGS_INSET) * scale;
    if left >= PICTURE_MIN_W * scale {
        left.round()
    } else {
        window_w
    }
}

/// Where the tip with a name of width `w` goes, in the coordinates of the panel: above `part`, or below it when there
/// is no room above.
pub fn tip_rect(part: Rect, w: f32) -> Rect {
    let x = (part.center().0 - w / 2.0).clamp(
        SETTINGS_INSET,
        (SETTINGS_W - SETTINGS_INSET - w).max(SETTINGS_INSET),
    );
    let above = part.y - TIP_H - TIP_GAP;
    let y = if above >= SETTINGS_INSET {
        above
    } else {
        part.bottom() + TIP_GAP
    };
    Rect::new(x, y, w, TIP_H)
}

impl PartView {
    /// The name of the part may need a tip: the others always show theirs whole, or are not named by it.
    pub const fn may_need_tip(&self) -> bool {
        matches!(
            self.kind,
            PartKind::Tab { .. }
                | PartKind::Segment { .. }
                | PartKind::Button { .. }
                | PartKind::Toggle { .. }
        )
    }
}

impl EditPanel {
    /// The panel has something on the picture, whose place it has to know ([`Self::set_picture`]): the crop frame, or
    /// the next click picks the gray point.
    pub fn needs_picture(&self) -> bool {
        self.tab() == Tab::Crop || self.picking_gray()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_gets_the_room_the_panel_leaves() {
        let panel = SETTINGS_W + 2.0 * SETTINGS_INSET;
        assert_eq!(picture_width(1000.0, 1.0), 1000.0 - panel);
        assert_eq!(picture_width(1500.0, 1.5), 1500.0 - panel * 1.5);
        // Whole pixels, also in between.
        assert_eq!(picture_width(1500.0, 1.33).fract(), 0.0);
        let narrow = panel + PICTURE_MIN_W;
        assert_eq!(picture_width(narrow, 1.0), PICTURE_MIN_W);
        assert_eq!(picture_width(narrow - 1.0, 1.0), narrow - 1.0, "covered");
        assert_eq!(picture_width(2.0 * narrow - 1.0, 2.0), 2.0 * narrow - 1.0);
    }

    #[test]
    fn the_tip_stays_inside_the_panel_and_goes_below_at_the_top() {
        let middle = tip_rect(Rect::new(150.0, 300.0, 40.0, 30.0), 100.0);
        assert_eq!(
            middle,
            Rect::new(120.0, 300.0 - TIP_GAP - TIP_H, 100.0, TIP_H)
        );
        let right = tip_rect(Rect::new(330.0, 300.0, 20.0, 30.0), 100.0);
        assert_eq!(right.right(), SETTINGS_W - SETTINGS_INSET);
        let left = tip_rect(Rect::new(0.0, 300.0, 20.0, 30.0), 100.0);
        assert_eq!(left.x, SETTINGS_INSET);
        let top = tip_rect(Rect::new(150.0, 14.0, 40.0, 30.0), 100.0);
        assert_eq!(top.y, 44.0 + TIP_GAP);
        // A name wider than the panel starts at its edge.
        assert_eq!(
            tip_rect(Rect::new(0.0, 300.0, 20.0, 30.0), 900.0).x,
            SETTINGS_INSET
        );
    }
}
