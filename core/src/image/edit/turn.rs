//! A quarter turn and a mirror of the edited picture, as the user sees it: the crop and the angle go along,
//! so that the same part of the photo stays in the frame.

use super::adjustments::{Adjustments, Crop};

impl Adjustments {
    /// The edited picture a quarter clockwise, or counterclockwise.
    pub fn turned(&self, clockwise: bool) -> Self {
        // The mirror comes after the turns, so behind it a turn goes the other way.
        let quarters = if clockwise == self.mirror { 3 } else { 1 };
        let c = self.crop.clamped();
        let (x, y) = if clockwise {
            (1.0 - c.y - c.height, c.x)
        } else {
            (c.y, 1.0 - c.x - c.width)
        };
        Self {
            turns: (self.turns % 4 + quarters) % 4,
            crop: Crop {
                x,
                y,
                width: c.height,
                height: c.width,
            }
            .clamped(),
            ..self.clone()
        }
    }

    /// The edited picture mirrored left to right.
    pub fn mirrored(&self) -> Self {
        let c = self.crop.clamped();
        Self {
            mirror: !self.mirror,
            straighten: -self.straighten,
            crop: Crop {
                x: 1.0 - c.x - c.width,
                ..c
            }
            .clamped(),
            ..self.clone()
        }
    }

    /// The size of a picture of `width` x `height` after the quarter turns.
    pub fn turned_size(&self, width: u32, height: u32) -> (u32, u32) {
        if self.turns % 2 == 1 {
            (height, width)
        } else {
            (width, height)
        }
    }
}
