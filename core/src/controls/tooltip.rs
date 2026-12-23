//! The tooltip above the bar: the time under the pointer with its chapter and a picture of that moment, or the
//! name of a button.

use super::Rect;
use super::sizes::*;

/// From the tooltip to the edges of the window.
const EDGE: f32 = 8.0;
/// Height of a line of text, and of the two lines under a picture.
const LINE_H: f32 = 20.0;
const TWO_LINES_H: f32 = 48.0;
/// Height of a tooltip with two lines and no picture.
const CARD_H: f32 = 50.0;
/// From the text to the ends of the tooltip.
const TEXT_X: f32 = 12.0;
/// What a time gets beyond its width.
const TIME_ROOM: f32 = 32.0;

/// What the tooltip shows and where it points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TooltipContent {
    /// The x it is centred on.
    pub anchor_x: f32,
    /// The top of the bar, or of the button it belongs to.
    pub above_y: f32,
    /// The width it stays in.
    pub free_w: f32,
    /// The width of the time, or of the name of a button.
    pub text_w: f32,
    /// The width of the name of the chapter.
    pub chapter_w: Option<f32>,
    /// Width / height of the picture; `None` without one.
    pub picture: Option<f32>,
}

/// Where the tooltip and its parts go. The parts are local to the body.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TooltipLayout {
    pub body: Rect,
    pub radius: f32,
    /// `None` also when there is no room for the picture.
    pub picture: Option<Rect>,
    /// The name of the chapter: under the picture, above the time.
    pub chapter: Option<Rect>,
    pub text: Rect,
}

impl TooltipContent {
    /// The size of the picture: it shrinks when the window has little room above the bar.
    fn picture_size(&self) -> Option<(f32, f32)> {
        let shape = self.picture?;
        let shape = if shape.is_finite() && shape > 0.0 {
            shape
        } else {
            16.0 / 9.0
        };
        let room = (self.above_y - TOOLTIP_GAP - self.lines_h() - TOOLTIP_PAD - EDGE).max(0.0);
        let h = (TOOLTIP_THUMB_W / shape).min(TOOLTIP_THUMB_MAX_H).min(room);
        let w = (h * shape).min(TOOLTIP_THUMB_W);
        (w > 1.0 && h > 1.0).then_some((w, h))
    }

    fn lines_h(&self) -> f32 {
        if self.chapter_w.is_some() {
            TWO_LINES_H
        } else {
            TOOLTIP_CAPTION_H
        }
    }

    pub fn layout(&self) -> TooltipLayout {
        let picture = self.picture_size();
        let text_w = self.text_w.ceil() + TIME_ROOM;
        let (w, h) = match (picture, self.chapter_w) {
            (Some((w, h)), _) => (
                (w + 2.0 * TOOLTIP_PAD).max(text_w).min(TOOLTIP_MAX_W),
                TOOLTIP_PAD + h + self.lines_h(),
            ),
            (None, Some(chapter_w)) => (
                (chapter_w.ceil() + 2.0 * TEXT_X)
                    .max(text_w)
                    .min(TOOLTIP_CAPTION_MAX_W),
                CARD_H,
            ),
            (None, None) => (text_w.min(TOOLTIP_CAPTION_MAX_W), TOOLTIP_CAPTION_H),
        };
        let last_x = (self.free_w - w - EDGE).max(EDGE);
        let body = Rect::new(
            (self.anchor_x - w / 2.0).clamp(EDGE, last_x),
            (self.above_y - TOOLTIP_GAP - h).max(0.0),
            w,
            h,
        );
        let picture = picture.map(|(picture_w, picture_h)| {
            Rect::new((w - picture_w) / 2.0, TOOLTIP_PAD, picture_w, picture_h)
        });
        let line = |y: f32, h: f32| Rect::new(TEXT_X, y, (w - 2.0 * TEXT_X).max(0.0), h);
        let (chapter, text) = match (picture, self.chapter_w) {
            (_, None) => (None, line(h - TOOLTIP_CAPTION_H, TOOLTIP_CAPTION_H)),
            // The name is not wider than the picture it is under.
            (Some(picture), Some(_)) => (
                Some(Rect::new(
                    picture.x,
                    picture.bottom() + 4.0,
                    picture.w,
                    LINE_H,
                )),
                line(picture.bottom() + 24.0, LINE_H),
            ),
            (None, Some(_)) => (Some(line(5.0, LINE_H)), line(25.0, LINE_H)),
        };
        TooltipLayout {
            body,
            radius: TOOLTIP_RADIUS.min(h / 2.0),
            picture,
            chapter,
            text,
        }
    }
}

#[cfg(test)]
mod tests;
