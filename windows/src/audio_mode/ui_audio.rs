//! The audio-mode view of the compositor: cover art, details and label.

use crate::controls::bottom_bar::BarMode;
use crate::controls::thumb::CoverArt;
use crate::draw::Ui;
use crate::platform::util::Rect;
use lanterna_core::common::audio_window::{self, AudioLayout};
use lanterna_core::media::profile::{BarSet, WindowLayout};
use std::cell::Cell;
use std::sync::Arc;

#[derive(Default)]
pub(crate) struct AudioView {
    pub(crate) details: String,
    pub(crate) cover: Option<Arc<CoverArt>>,
    pub(crate) dirty: Cell<bool>,
}

impl Ui {
    /// Shows the compact view (cover and text lines) for the compact layout and the bar of `bar`, the bar set of
    /// the open file; `framed` is true while the compact window is at its compact size. Picture-in-Picture
    /// keeps its bar: leaving it is the PiP switch's.
    pub fn set_layout(&mut self, layout: WindowLayout, bar: BarSet, framed: bool) {
        let compact = layout == WindowLayout::Compact;
        if !compact && self.bar.mode == BarMode::Pip {
            return;
        }
        let mode = BarMode::of(bar, framed);
        if self.audio.is_some() == compact && self.bar.mode == mode {
            return;
        }
        self.audio = compact.then(|| self.audio.take().unwrap_or_default());
        if let Some(audio) = &self.audio {
            audio.dirty.set(true);
        }
        self.bar.set_mode(mode);
        self.layout();
    }

    /// True when the panel was made now and waits for what it shows.
    pub fn set_audio_panel(&mut self, open: bool) -> bool {
        if self.audio_panel == open {
            return false;
        }
        self.audio_panel = open;
        let made = self.sync_transcript_view();
        if let Some(audio) = &self.audio {
            audio.dirty.set(true);
        }
        self.layout();
        made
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

    pub(crate) fn audio_layout(&self) -> Option<AudioLayout> {
        let audio = self.audio.as_ref()?;
        let (w, h) = (self.client_dip().0, self.player_h_dip());
        Some(audio_window::layout(
            w,
            h,
            self.bar.mode == BarMode::Compact,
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
