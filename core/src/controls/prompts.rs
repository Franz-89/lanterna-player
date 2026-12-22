//! Where the buttons above the bar go: the one that skips an intro or the credits, and the one that plays the
//! next episode.

use super::Rect;
use super::sizes::*;
use super::text::rough_width;

const GAP_ABOVE_BAR: f32 = 14.0;
/// From the text to the ends of a button.
pub const PROMPT_PAD_X: f32 = 16.0;
const MIN_W: f32 = 112.0;
/// The least space between the two buttons.
const BETWEEN: f32 = 10.0;

/// What the place of a button depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PromptText<'a> {
    pub label: &'a str,
    /// The second line.
    pub message: Option<&'a str>,
    /// The button is for the end of the file, and sits at the right end of the bar.
    pub at_end: bool,
}

impl PromptText<'_> {
    /// `room` is the height over the bar.
    fn place(&self, bar: Rect, room: f32) -> Placed {
        let text = rough_width(self.label, FONT_BODY).max(
            self.message
                .map_or(0.0, |message| rough_width(message, FONT_SMALL)),
        );
        let w = (text + 2.0 * PROMPT_PAD_X).max(MIN_W).min(bar.w);
        let x = if self.at_end { bar.right() - w } else { bar.x };
        let y = bar.y - GAP_ABOVE_BAR - SETTINGS_CONTROL_H;
        Placed {
            rect: Rect::new(x, y, w, SETTINGS_CONTROL_H),
            shown: w > 2.0 * PROMPT_PAD_X && room >= GAP_ABOVE_BAR + SETTINGS_CONTROL_H,
        }
    }
}

/// Where a button is, and whether there is room for it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub rect: Rect,
    pub shown: bool,
}

/// Places the buttons that are offered above `bar`, in its coordinates; `room` is the height over the bar. The
/// next episode wins: the other one goes when it wants the same end or would touch it.
pub fn place_prompts(
    skip: Option<PromptText>,
    next: Option<PromptText>,
    bar: Rect,
    room: f32,
) -> (Option<Placed>, Option<Placed>) {
    let next = next.map(|text| text.place(bar, room));
    let skip = skip.map(|text| {
        let mut placed = text.place(bar, room);
        if let Some(next) = &next {
            placed.shown &= !text.at_end && placed.rect.right() + BETWEEN <= next.rect.x;
        }
        placed
    });
    (skip, next)
}

#[cfg(test)]
mod tests;
