//! The audio-mode view of the compositor: cover art, details and label.

use crate::audio_mode::layout as audio;
use crate::controls::bottom_bar::BarMode;
use crate::controls::thumb::CoverArt;
use crate::draw::Ui;
use crate::platform::util::Rect;
use std::cell::Cell;
use std::sync::Arc;

#[derive(Default)]
pub(crate) struct AudioView {
    pub(crate) details: String,
    pub(crate) cover: Option<Arc<CoverArt>>,
    pub(crate) dirty: Cell<bool>,
}

impl Ui {
    pub fn set_audio_mode(&mut self, on: bool, compact: bool) {
        let mode = if on && compact {
            BarMode::Audio
        } else {
            BarMode::Full
        };
        if self.audio.is_some() == on && (!on || self.bar.mode == mode) {
            return;
        }
        self.audio = on.then(|| self.audio.take().unwrap_or_default());
        if let Some(audio) = &self.audio {
            audio.dirty.set(true);
        }
        self.bar.set_mode(mode);
        self.layout();
    }

    pub fn set_audio_details(&mut self, details: &str) {
        if let Some(audio) = &mut self.audio
            && audio.details != details
        {
            details.clone_into(&mut audio.details);
            audio.dirty.set(true);
        }
    }

    pub fn set_audio_cover(&mut self, cover: Option<Arc<CoverArt>>) {
        if let Some(audio) = &mut self.audio {
            audio.cover = cover;
            audio.dirty.set(true);
        }
    }

    pub(crate) fn audio_layout(&self) -> Option<audio::Layout> {
        let audio = self.audio.as_ref()?;
        Some(audio::Layout::new(
            self.client_dip(),
            self.bar.mode == BarMode::Audio,
            !audio.details.is_empty(),
        ))
    }

    /// Audio labels and their client-pixel bounds.
    pub fn audio_label(&self, details: bool) -> Option<(&str, Rect)> {
        let layout = self.audio_layout()?;
        let (text, r) = if details {
            (&self.audio.as_ref()?.details, layout.details?)
        } else {
            (&self.title, layout.title)
        };
        let s = self.scale;
        (!text.is_empty()).then_some((
            text,
            Rect::new(
                (layout.bounds.x + r.x) * s,
                (layout.bounds.y + r.y) * s,
                r.w * s,
                r.h * s,
            ),
        ))
    }
}
