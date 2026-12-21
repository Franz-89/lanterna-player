//! Layout and drawing for the buttons over the video.

use crate::draw::gfx::{Canvas, Result};
use crate::draw::widgets::{Kind, Widget, WidgetId};
use crate::platform::util::Rect;
use crate::theme;
use lanterna_core::media::chapters::ChapterKind;
use lanterna_core::media::next_episode::COUNTDOWN_MS;
use std::time::Instant;

const GAP_ABOVE_BAR: f32 = 14.0;
const BUTTON_H: f32 = theme::SETTINGS_CONTROL_H;
const PAD_X: f32 = 16.0;

pub(super) fn is_end(kind: ChapterKind) -> bool {
    matches!(kind, ChapterKind::Credits | ChapterKind::Preview)
}

pub(super) fn countdown_progress(remaining_ms: u64) -> f32 {
    1.0 - remaining_ms.min(COUNTDOWN_MS) as f32 / COUNTDOWN_MS as f32
}

/// Monotonic countdown anchor for smooth progress evaluation at draw time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CountdownClock {
    pub remaining_ms: u64,
    pub captured_at: Instant,
    pub running: bool,
}

impl CountdownClock {
    pub(crate) fn new(remaining_ms: u64, captured_at: Instant, running: bool) -> Self {
        Self {
            remaining_ms,
            captured_at,
            running,
        }
    }

    pub(crate) fn progress_at(self, now: Instant) -> f32 {
        let elapsed_ms = if self.running {
            now.saturating_duration_since(self.captured_at).as_millis() as u64
        } else {
            0
        };
        countdown_progress(self.remaining_ms.saturating_sub(elapsed_ms))
    }
}

pub(crate) struct PromptButton {
    pub button: Widget,
    pub label: &'static str,
    pub message: Option<String>,
    pub description: Option<String>,
    pub countdown: Option<CountdownClock>,
    end: bool,
}

impl PromptButton {
    pub fn skip(kind: ChapterKind, label: &'static str, message: Option<String>) -> Self {
        Self::new(WidgetId::Skip, label, message, is_end(kind))
    }

    pub fn next(label: &'static str, description: String, countdown: CountdownClock) -> Self {
        let mut next = Self::new(WidgetId::NextPlay, label, None, true);
        next.description = Some(description);
        next.countdown = Some(countdown);
        next
    }

    fn new(id: WidgetId, label: &'static str, message: Option<String>, end: bool) -> Self {
        Self {
            button: Widget::new(id, Kind::TextButton { label }),
            label,
            message,
            description: None,
            countdown: None,
            end,
        }
    }

    fn place(&mut self, bar: Rect, available: bool) {
        let width = |s: &str, size| {
            s.chars()
                .map(|c| if c.len_utf8() >= 3 { size } else { size * 0.60 })
                .sum::<f32>()
        };
        let w = (width(self.label, theme::FONT_BODY).max(
            self.message
                .as_deref()
                .map_or(0.0, |s| width(s, theme::FONT_SMALL)),
        ) + 2.0 * PAD_X)
            .max(112.0)
            .min(bar.w);
        let x = if self.end { bar.right() - w } else { bar.x };
        let y = bar.y - GAP_ABOVE_BAR - BUTTON_H;
        self.button.rect = Rect::new(x, y, w, BUTTON_H);
        self.button.visible = available && w > 2.0 * PAD_X && y >= 0.0;
    }

    pub fn draw(&self, c: &Canvas, pad: f32, now: Instant) -> Result<()> {
        let w = &self.button;
        let r = Rect::new(pad, pad, w.rect.w, w.rect.h);
        if let Some(countdown) = self.countdown {
            let progress = countdown.progress_at(now);
            let face = if w.pressed { r.inflate(-2.0, -1.0) } else { r };
            let radius = face.h / 2.0;
            c.wash(
                face,
                radius,
                [theme::CREAM, theme::WARM, theme::WARM, theme::HONEY],
            )?;
            if w.hot && !w.pressed {
                c.fill_rrect(face, radius, theme::Color::white(0.12));
            }
            let fill = Rect {
                w: face.w * progress.clamp(0.0, 1.0),
                ..face
            };
            if fill.w > 0.0 {
                c.push_clip(fill);
                c.fill_rrect(face, radius, theme::Color::white(0.28));
                c.pop_clip();
            }
            c.rim(face, radius)?;
            c.text(
                self.label,
                r.inflate(-PAD_X, 0.0),
                &c.fonts.button,
                theme::INK,
            );
            if w.focused {
                c.focus(r, r.h / 2.0);
            }
            return Ok(());
        }
        if let Some(message) = self.message.as_deref() {
            lanterna_kit::controls::draw_honey_face(c, r, w.hot, w.pressed)?;
            let text = r.inflate(-PAD_X, 0.0);
            c.text(
                self.label,
                Rect {
                    y: r.y + 3.0,
                    h: 20.0,
                    ..text
                },
                &c.fonts.button,
                theme::INK,
            );
            c.text(
                message,
                Rect {
                    y: r.y + 21.0,
                    h: 15.0,
                    ..text
                },
                &c.fonts.prompt_note,
                theme::INK,
            );
            if w.focused {
                c.focus(r, r.h / 2.0);
            }
            return Ok(());
        }
        lanterna_kit::controls::draw_primary_button(c, r, self.label, w.hot, w.pressed, w.focused)
    }
}

#[derive(Default)]
pub(crate) struct Prompts {
    pub skip: Option<PromptButton>,
    pub next: Option<PromptButton>,
}

impl Prompts {
    pub fn is_empty(&self) -> bool {
        self.skip.is_none() && self.next.is_none()
    }

    pub fn layout(&mut self, bar: Rect, available: bool) {
        if let Some(next) = &mut self.next {
            next.place(bar, available);
        }
        if let Some(skip) = &mut self.skip {
            skip.place(bar, available);
            if let Some(next) = &self.next {
                skip.button.visible &=
                    !skip.end && skip.button.rect.right() + 10.0 <= next.button.rect.x;
            }
        }
    }

    pub fn visible(&self) -> impl Iterator<Item = &PromptButton> {
        self.skip
            .iter()
            .chain(&self.next)
            .filter(|p| p.button.visible)
    }

    pub fn widget(&self, id: WidgetId) -> Option<&Widget> {
        self.visible()
            .find(|p| p.button.id == id)
            .map(|p| &p.button)
    }

    pub fn widget_mut(&mut self, id: WidgetId) -> Option<&mut Widget> {
        match id {
            WidgetId::Skip => self.skip.as_mut().map(|p| &mut p.button),
            WidgetId::NextPlay => self.next.as_mut().map(|p| &mut p.button),
            _ => None,
        }
    }

    pub fn widget_rect(&self, id: WidgetId) -> Option<Rect> {
        self.widget(id).map(|w| w.rect)
    }

    pub fn description(&self, id: WidgetId) -> Option<&str> {
        let p = self.visible().find(|p| p.button.id == id)?;
        p.description.as_deref().or(p.message.as_deref())
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<WidgetId> {
        self.visible().find_map(|p| {
            let w = &p.button;
            (w.is_interactive() && w.rect.contains(x, y)).then_some(w.id)
        })
    }
}

#[cfg(test)]
mod tests;
