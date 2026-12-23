//! The indicator over the video that something is being worked on (the translation of the subtitles): when it fades in
//! and out, and how long it stays at least.

use std::time::Instant;

use crate::theme;

/// The indicator of the automatic translation: its text and where it is in its fade and turn.
pub struct Working {
    pub text: String,
    pub shown_at: Instant,
    pub frame_at: Instant,
    pub fade_in_at: Instant,
    pub fade_out_at: Option<Instant>,
}

impl Working {
    pub fn opacity(&self) -> f32 {
        let progress = |start: Instant| {
            (self.frame_at.saturating_duration_since(start).as_secs_f32()
                / theme::WORKING_FADE.as_secs_f32())
            .min(1.0)
        };
        self.fade_out_at
            .map_or(1.0, |at| 1.0 - progress(at))
            .min(progress(self.fade_in_at))
    }

    fn expired(&self, now: Instant) -> bool {
        self.fade_out_at
            .is_some_and(|at| now >= at + theme::WORKING_FADE)
    }

    /// Shows `text` in `slot`, or lets it go with `None`: it stays at full opacity for a moment before it fades. True
    /// when something changed that needs a redraw.
    pub fn set(slot: &mut Option<Working>, text: Option<&str>, now: Instant) -> bool {
        if slot.as_ref().is_some_and(|w| w.expired(now)) {
            *slot = None;
            if text.is_none() {
                return true;
            }
        }
        match (&mut *slot, text) {
            (None, None) => false,
            (None, Some(text)) => {
                *slot = Some(Working {
                    text: text.into(),
                    shown_at: now,
                    frame_at: now,
                    fade_in_at: now,
                    fade_out_at: None,
                });
                true
            }
            (Some(w), Some(text)) => {
                let changed = w.text != text || w.fade_out_at.is_some();
                if w.fade_out_at.is_some_and(|at| w.frame_at >= at) {
                    w.fade_in_at = w.frame_at - theme::WORKING_FADE.mul_f32(w.opacity());
                }
                w.fade_out_at = None;
                if w.text != text {
                    text.clone_into(&mut w.text);
                }
                changed
            }
            (Some(w), None) => {
                if w.fade_out_at.is_some() {
                    return false;
                }
                w.fade_out_at = Some(now.max(w.fade_in_at + theme::WORKING_MIN_SHOW));
                true
            }
        }
    }
}

#[cfg(test)]
mod tests;
