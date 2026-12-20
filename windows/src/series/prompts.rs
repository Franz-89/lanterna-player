//! The two prompts that float over the video: the skip button and the next-episode card. This is
//! their model, geometry and drawing; the application decides what they say and when.

use crate::draw::ThumbBitmap;
use crate::draw::gfx::{Canvas, Result};
use crate::draw::widgets::{Kind, Widget, WidgetId};
use crate::platform::util::Rect;
use crate::theme;
use lanterna_kit::controls::{draw_control_frame, draw_primary_button, interaction_highlight};

/// Gap kept from the right edge of the video and from the controls underneath.
const MARGIN: f32 = 24.0;
const GAP_ABOVE_BAR: f32 = 14.0;
const STACK_GAP: f32 = 10.0;
const PILL_H: f32 = 44.0;
const BUTTON_H: f32 = 32.0;
const PILL_PAD: f32 = 6.0;
const CARD_W: f32 = 320.0;
const CARD_H: f32 = 124.0;
/// The picture of the next episode (16:9) at the left of the card's text.
const THUMB_W: f32 = 88.0;
const THUMB_H: f32 = 50.0;
const THUMB_GAP: f32 = 12.0;
const CARD_PAD: f32 = 16.0;

/// Rough width of `text` in dip at the interface font size: wide (CJK) characters count double.
fn estimate_width(text: &str) -> f32 {
    text.chars()
        .map(|c| if c.len_utf8() >= 3 { 15.0 } else { 7.6 })
        .sum()
}

/// The skip button, with an optional message in front of it ("Skipping in 3 s", "Intro skipped").
pub(crate) struct SkipPill {
    pub message: Option<String>,
    pub button: Widget,
    /// Placement in client dip.
    pub body: Rect,
}

/// "Next: S01E05", a countdown and the two buttons.
pub(crate) struct NextCard {
    pub title: String,
    pub detail: String,
    /// Share of the countdown that has passed, 0..1.
    pub progress: f32,
    pub play: Widget,
    pub cancel: Widget,
    /// Room is kept at the left for the picture of the next episode.
    pub thumb_slot: bool,
    pub body: Rect,
}

#[derive(Default)]
pub(crate) struct Prompts {
    pub skip: Option<SkipPill>,
    pub next: Option<NextCard>,
}

impl SkipPill {
    pub fn new(message: Option<String>, label: &'static str) -> Self {
        let mut button = Widget::new(WidgetId::Skip, Kind::TextButton { label });
        button.rect.h = BUTTON_H;
        Self {
            message,
            button,
            body: Rect::default(),
        }
    }

    fn size(&self) -> (f32, f32) {
        let Kind::TextButton { label } = &self.button.kind else {
            return (0.0, PILL_H);
        };
        let button_w = (estimate_width(label) + 40.0).clamp(120.0, 300.0);
        let message_w = self
            .message
            .as_ref()
            .map_or(0.0, |m| estimate_width(m) + 14.0);
        (PILL_PAD * 2.0 + 10.0 + message_w + button_w, PILL_H)
    }
}

impl NextCard {
    pub fn new(
        title: String,
        detail: String,
        progress: f32,
        play: &'static str,
        cancel: &'static str,
        thumb_slot: bool,
    ) -> Self {
        let button = |id, label| Widget::new(id, Kind::TextButton { label });
        Self {
            title,
            detail,
            progress,
            play: button(WidgetId::NextPlay, play),
            cancel: button(WidgetId::NextCancel, cancel),
            thumb_slot,
            body: Rect::default(),
        }
    }
}

impl Prompts {
    pub fn is_empty(&self) -> bool {
        self.skip.is_none() && self.next.is_none()
    }

    /// Places the prompts at the bottom right of the video area `content` (width in dip) of a
    /// window of `client` dip, above the `bar_top_gap` the controls take at the bottom. The card
    /// stacks above the skip pill.
    pub fn layout(&mut self, client: (f32, f32), content_w: f32, bar_top_gap: f32) {
        let right = (content_w - MARGIN).max(0.0);
        let mut bottom = client.1 - bar_top_gap - GAP_ABOVE_BAR;
        if let Some(pill) = &mut self.skip {
            let (w, h) = pill.size();
            let w = w.min((content_w - 2.0 * MARGIN).max(1.0));
            pill.body = Rect::new((right - w).max(0.0), (bottom - h).max(0.0), w, h);
            // Panel-local rectangle of the button, at the right end of the pill.
            let button_w = match &pill.button.kind {
                Kind::TextButton { label } => (estimate_width(label) + 40.0).clamp(120.0, 300.0),
                _ => 120.0,
            }
            .min(w - 2.0 * PILL_PAD);
            pill.button.rect = Rect::new(
                w - PILL_PAD - button_w,
                (h - BUTTON_H) / 2.0,
                button_w,
                BUTTON_H,
            );
            bottom = pill.body.y - STACK_GAP;
        }
        if let Some(card) = &mut self.next {
            let w = CARD_W.min((content_w - 2.0 * MARGIN).max(1.0));
            card.body = Rect::new((right - w).max(0.0), (bottom - CARD_H).max(0.0), w, CARD_H);
            let half = (w - 2.0 * CARD_PAD - 8.0) / 2.0;
            let y = CARD_H - CARD_PAD - BUTTON_H;
            card.play.rect = Rect::new(CARD_PAD, y, half, BUTTON_H);
            card.cancel.rect = Rect::new(CARD_PAD + half + 8.0, y, half, BUTTON_H);
        }
    }

    /// Every button with the placement of its prompt, in hit order (the card, then the pill).
    fn buttons(&self) -> Vec<(&Widget, Rect)> {
        let mut out = Vec::new();
        if let Some(card) = &self.next {
            out.push((&card.play, card.body));
            out.push((&card.cancel, card.body));
        }
        if let Some(pill) = &self.skip {
            out.push((&pill.button, pill.body));
        }
        out
    }

    pub fn widget(&self, id: WidgetId) -> Option<&Widget> {
        self.buttons()
            .into_iter()
            .map(|(w, _)| w)
            .find(|w| w.id == id)
    }

    pub fn widget_mut(&mut self, id: WidgetId) -> Option<&mut Widget> {
        match id {
            WidgetId::Skip => self.skip.as_mut().map(|p| &mut p.button),
            WidgetId::NextPlay => self.next.as_mut().map(|c| &mut c.play),
            WidgetId::NextCancel => self.next.as_mut().map(|c| &mut c.cancel),
            _ => None,
        }
    }

    /// A button's rectangle in client dip.
    pub fn widget_rect(&self, id: WidgetId) -> Option<Rect> {
        self.buttons()
            .into_iter()
            .find(|(w, _)| w.id == id)
            .map(|(w, body)| Rect::new(body.x + w.rect.x, body.y + w.rect.y, w.rect.w, w.rect.h))
    }

    /// The button under a point in client dip.
    pub fn hit(&self, x: f32, y: f32) -> Option<WidgetId> {
        self.buttons().into_iter().find_map(|(w, body)| {
            let r = Rect::new(body.x + w.rect.x, body.y + w.rect.y, w.rect.w, w.rect.h);
            (w.is_interactive() && r.contains(x, y)).then_some(w.id)
        })
    }

    /// True when the point is on a prompt, whether on a button or not (such a click is not a click
    /// on the video).
    pub fn covers(&self, x: f32, y: f32) -> bool {
        self.skip.as_ref().is_some_and(|p| p.body.contains(x, y))
            || self.next.as_ref().is_some_and(|c| c.body.contains(x, y))
    }
}

fn plain_button(c: &Canvas, w: &Widget) {
    let Kind::TextButton { label } = &w.kind else {
        return;
    };
    let r = w.rect;
    draw_control_frame(c, r, w.focused);
    if let Some(fill) = interaction_highlight(w.hot, w.pressed) {
        c.fill_rrect(r, theme::CONTROL_RADIUS, fill);
    }
    c.text(label, r, &c.fonts.button, theme::TEXT);
}

fn primary_button(c: &Canvas, w: &Widget) -> Result<()> {
    let Kind::TextButton { label } = &w.kind else {
        return Ok(());
    };
    draw_primary_button(c, w.rect, label, w.hot, w.pressed, w.focused)
}

impl SkipPill {
    pub fn draw(&self, c: &Canvas) -> Result<()> {
        if let Some(message) = &self.message {
            let r = Rect::new(
                PILL_PAD + 10.0,
                0.0,
                (self.button.rect.x - PILL_PAD - 14.0).max(0.0),
                self.body.h,
            );
            c.text(message, r, &c.fonts.osd, theme::TEXT);
        }
        primary_button(c, &self.button)
    }
}

impl NextCard {
    pub fn draw(&self, c: &Canvas, thumb: Option<&ThumbBitmap>) -> Result<()> {
        let w = self.body.w;
        let inner = w - 2.0 * CARD_PAD;
        let shift = if self.thumb_slot {
            THUMB_W + THUMB_GAP
        } else {
            0.0
        };
        if self.thumb_slot {
            let area = Rect::new(CARD_PAD, 14.0, THUMB_W, THUMB_H);
            match thumb {
                Some(t) => c.draw_bitmap_rounded(&t.bitmap, t.w as f32, t.h as f32, area, 6.0)?,
                None => c.fill_rrect(area, 6.0, theme::THUMB_PLACEHOLDER),
            }
            c.stroke_rrect(area, 6.0, c.hairline(), theme::BUTTON_BORDER);
        }
        c.text(
            &self.title,
            Rect::new(CARD_PAD + shift, 12.0, inner - shift, 24.0),
            &c.fonts.button,
            theme::TEXT,
        );
        c.text(
            &self.detail,
            Rect::new(CARD_PAD + shift, 36.0, inner - shift, 22.0),
            &c.fonts.osd,
            theme::TEXT_DIM,
        );
        let bar = Rect::new(CARD_PAD, 66.0, inner, 3.0);
        c.fill_rrect(bar, 1.5, theme::BUTTON_BORDER);
        let done = self.progress.clamp(0.0, 1.0);
        if done > 0.0 {
            c.fill_rrect(
                Rect {
                    w: inner * done,
                    ..bar
                },
                1.5,
                theme::WARM,
            );
        }
        primary_button(c, &self.play)?;
        plain_button(c, &self.cancel);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
