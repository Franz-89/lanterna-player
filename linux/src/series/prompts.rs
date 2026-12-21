//! The two buttons over the video, as plain data and their drawing: the skip button (intro, recap,
//! credits, preview, or the undo of an automatic skip) and the next-episode button with its
//! countdown. Same sizes, colours and animation as `windows/src/series/prompts.rs`.

use std::time::Instant;

use lanterna_core::media::chapters::ChapterKind;
use lanterna_core::media::next_episode::COUNTDOWN_MS;

use crate::controls::layout::Rect;
use crate::controls::model::Widget;
use crate::draw::paint::{Align, Font, Painter};
use crate::theme;

/// Space between the buttons and the top of the bar.
pub const GAP_ABOVE_BAR: f32 = 14.0;
/// Height of a button.
pub const BUTTON_H: f32 = theme::SETTINGS_CONTROL_H;
const PAD_X: f32 = 16.0;
const MIN_W: f32 = 112.0;

/// Whether a chapter kind sits at the end of an episode (its button goes to the right).
pub fn is_end(kind: ChapterKind) -> bool {
    matches!(kind, ChapterKind::Credits | ChapterKind::Preview)
}

/// How much of the button the countdown has filled, 0 at the start and 1 at the end.
pub fn countdown_progress(remaining_ms: u64) -> f32 {
    1.0 - remaining_ms.min(COUNTDOWN_MS) as f32 / COUNTDOWN_MS as f32
}

/// The countdown as a monotonic anchor, so the fill is evaluated at draw time and moves smoothly
/// between the ticks of the clock that drives the logic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CountdownClock {
    pub remaining_ms: u64,
    pub captured_at: Instant,
    /// The video plays: the fill moves. Paused, it stands still.
    pub running: bool,
}

impl CountdownClock {
    pub fn new(remaining_ms: u64, captured_at: Instant, running: bool) -> Self {
        Self {
            remaining_ms,
            captured_at,
            running,
        }
    }

    pub fn progress_at(self, now: Instant) -> f32 {
        let elapsed_ms = if self.running {
            now.saturating_duration_since(self.captured_at).as_millis() as u64
        } else {
            0
        };
        countdown_progress(self.remaining_ms.saturating_sub(elapsed_ms))
    }

    /// The fill still has to move.
    pub fn animating(self, now: Instant) -> bool {
        self.running && self.progress_at(now) < 1.0
    }
}

/// What one of the buttons shows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Prompt {
    pub label: String,
    /// A second line: the automatic-skip countdown or "Intro skipped".
    pub message: Option<String>,
    /// What a screen reader adds to the name (the following episode).
    pub description: Option<String>,
    /// The next-episode button: the fill that follows the countdown.
    pub countdown: Option<CountdownClock>,
    /// The button sits at the right end (credits, preview, next episode).
    pub end: bool,
}

impl Prompt {
    pub fn skip(kind: ChapterKind, label: &str, message: Option<String>) -> Self {
        Self {
            label: label.to_owned(),
            message,
            end: is_end(kind),
            ..Self::default()
        }
    }

    pub fn next(label: &str, description: String, countdown: CountdownClock) -> Self {
        Self {
            label: label.to_owned(),
            description: Some(description),
            countdown: Some(countdown),
            end: true,
            ..Self::default()
        }
    }

    /// The width of the button, from an estimate of its texts (a wide character takes a whole em).
    pub fn width(&self, bar_w: f32) -> f32 {
        let width = |s: &str, size: f32| {
            s.chars()
                .map(|c| if c.len_utf8() >= 3 { size } else { size * 0.60 })
                .sum::<f32>()
        };
        let text = width(&self.label, theme::FONT_BODY).max(
            self.message
                .as_deref()
                .map_or(0.0, |s| width(s, theme::FONT_SMALL)),
        );
        (text + 2.0 * PAD_X).max(MIN_W).min(bar_w)
    }

    /// Where the button goes, in bar coordinates: above the bar, at its left or right end.
    pub fn place(&self, bar_w: f32) -> Rect {
        let w = self.width(bar_w);
        let x = if self.end { bar_w - w } else { 0.0 };
        Rect::new(x, -GAP_ABOVE_BAR - BUTTON_H, w, BUTTON_H)
    }

    /// The button is wide enough to read.
    pub fn fits(&self, bar_w: f32) -> bool {
        self.width(bar_w) > 2.0 * PAD_X
    }

    /// What a screen reader says besides the name.
    pub fn help(&self) -> Option<&str> {
        self.description.as_deref().or(self.message.as_deref())
    }
}

/// Draws the button of `w` (bar coordinates) as the amber pill of the empty window's button.
pub fn draw(p: &Painter, w: &Widget, prompt: &Prompt, now: Instant) {
    let r = w.rect;
    let face = if w.pressed { r.inflate(-2.0, -1.0) } else { r };
    let radius = face.h / 2.0;
    let text = Rect::new(r.x + PAD_X, r.y, (r.w - 2.0 * PAD_X).max(0.0), r.h);
    if let Some(countdown) = prompt.countdown {
        p.wash(
            face,
            radius,
            [theme::CREAM, theme::WARM, theme::WARM, theme::HONEY],
        );
        if w.hover_t > 0.0 && !w.pressed {
            p.fill_rrect(face, radius, theme::Color::white(0.12 * w.hover_t));
        }
        let fill = Rect {
            w: face.w * countdown.progress_at(now).clamp(0.0, 1.0),
            ..face
        };
        if fill.w > 0.0 {
            p.push_clip(fill);
            p.fill_rrect(face, radius, theme::Color::white(0.28));
            p.pop();
        }
        p.rim(face, radius);
        p.text(&prompt.label, text, Align::Center, Font::BUTTON, theme::INK);
    } else {
        p.face(face);
        if w.hover_t > 0.0 && !w.pressed {
            p.fill_rrect(face, radius, theme::Color::white(0.20 * w.hover_t));
        }
        match prompt.message.as_deref() {
            Some(message) => {
                p.text(
                    &prompt.label,
                    Rect {
                        y: r.y + 3.0,
                        h: 20.0,
                        ..text
                    },
                    Align::Center,
                    Font::BUTTON,
                    theme::INK,
                );
                p.text(
                    message,
                    Rect {
                        y: r.y + 21.0,
                        h: 15.0,
                        ..text
                    },
                    Align::Center,
                    Font::NOTE,
                    theme::INK,
                );
            }
            None => p.text(&prompt.label, text, Align::Center, Font::BUTTON, theme::INK),
        }
    }
    if w.focused {
        p.focus(r, r.h / 2.0);
    }
}

#[cfg(test)]
mod tests;
