//! Audio files: the same window turned into a small music player (mirrors
//! `windows/src/audio_mode/mode.rs`). The window itself (size, header bar, what to give back) is in
//! `crate::window`; this is the controls' side: the cover and the texts, the bar of the compact
//! window, the cover's delivery and the features that need a picture to work on.
//!
//! The kind is decided once per file, when it has loaded, from the tracks the core found (an
//! `.ogg` or `.mka` may hold video), never from the extension.

use std::path::PathBuf;
use std::rc::Rc;

use gtk::prelude::*;
use lanterna_core::media::address;
use lanterna_core::media::profile::{Artwork, WindowLayout};
use lanterna_core::{MediaInfo, MediaProfile};

use crate::app::state::Inner;
use crate::audio_mode;
use crate::controls::layer::AudioView;
use crate::controls::thumb::{ThumbImage, ThumbRequest, ThumbWorker};
use crate::draw::anim::Target;
use crate::transcript::ui::TranscriptView;
use crate::{i18n, window};

impl Inner {
    /// The window and the controls are the compact player.
    fn compact_layout(&self) -> bool {
        self.s.borrow().layout == WindowLayout::Compact
    }

    /// What the kind of the open file allows.
    pub(crate) fn profile(&self) -> MediaProfile {
        self.profile_now()
    }

    /// Sets the window and the layer up for the kind of the file that just loaded.
    pub(crate) fn sync_media_kind(self: &Rc<Self>, info: &MediaInfo) {
        let profile = MediaProfile::for_info(info);
        self.s.borrow_mut().profile = profile;
        match profile.layout {
            WindowLayout::Compact => self.enter_audio(info),
            WindowLayout::Full => {
                // A file of another kind ends the panel; a file that failed does not come here.
                audio_mode::set_audio_panel(false);
                self.leave_audio();
            }
        }
        self.sync_bar_set();
    }

    fn enter_audio(self: &Rc<Self>, info: &MediaInfo) {
        let was_compact = std::mem::replace(&mut self.s.borrow_mut().layout, WindowLayout::Compact)
            == WindowLayout::Compact;
        if !was_compact {
            // Nothing of the video's tools applies: leave the compact video window (its saved
            // geometry is the one to give back), the preview, the keyboard focus ring, a click
            // waiting to become a pause and the glyph of the last one.
            self.leave_pip_for_audio();
            self.hide_tooltip();
            self.focus_clear();
            self.set_hot(None);
            self.cancel_click();
            self.s.borrow_mut().anim.cancel(Target::Glyph);
            self.layer.with(|m| m.glyph_progress = 1.0);
            // No video frame will ever come: the controls may draw as soon as there is a file.
            self.s.borrow_mut().ready = true;
            audio_mode::enter_audio(&self.window, &self.header);
            self.show_cursor();
        }
        let details = i18n::audio_details(info.artist.as_deref(), info.album.as_deref());
        let title = window::media_title(info);
        self.layer.with(|m| {
            m.audio = Some(AudioView {
                compact: true,
                top: 0.0,
                title,
                details,
                cover: None,
                panel: false,
            });
        });
        self.sync_audio_view();
    }

    /// A video (or nothing) takes the window back from the audio player. Also for a file that was
    /// taken for audio from its extension (the window opened compact) and turned out to hold video.
    pub(crate) fn leave_audio(self: &Rc<Self>) {
        let was_compact = std::mem::replace(&mut self.s.borrow_mut().layout, WindowLayout::Full)
            == WindowLayout::Compact;
        if was_compact {
            if let Some(worker) = &self.s.borrow().thumbs {
                worker.cancel_cover();
            }
            // The panel goes with the file: no tooltip of it, nor the wait for one, outlives it.
            self.transcript_tip_clear();
            self.layer.with(|m| {
                m.audio = None;
                m.transcript = None;
            });
        }
        audio_mode::leave_audio(&self.window, &self.header);
        if was_compact {
            self.sync_audio_view();
            self.apply_controls();
            self.layer.queue_draw();
        }
    }

    /// The compact bar and the content area follow the window: full screen has the big cover and
    /// the normal bar, the window has the small one under the header bar.
    pub(super) fn sync_audio_view(self: &Rc<Self>) {
        let compact = audio_mode::audio_compact(&self.window);
        let top = if compact {
            audio_mode::header_height(&self.header) as f32
        } else {
            0.0
        };
        let (w, h) = (self.layer.width() as f32, self.layer.height() as f32);
        let set = self.bar_set();
        let open = audio_mode::audio_panel_open();
        let made = self.layer.with(|m| {
            let compact = m.audio.is_some() && compact;
            let open = open && m.audio.is_some();
            if let Some(a) = m.audio.as_mut() {
                a.compact = compact;
                a.top = top;
                a.panel = open && compact;
            }
            m.bar.set_bar(set);
            m.sync_geometry(w, h);
            if !open {
                m.transcript = None;
            }
            open && m.transcript.is_none() && {
                m.transcript = Some(TranscriptView::default());
                true
            }
        });
        let resized = self.size_transcript();
        if made {
            // A panel made now has nothing to show yet.
            self.transcript_refresh();
        } else if resized {
            self.transcript_changed();
        }
        self.sync_bar();
        self.layer.queue_draw();
    }

    /// Full screen or maximizing started or ended: the compact size (or the big layout) follows.
    pub(crate) fn audio_window_changed(self: &Rc<Self>) {
        audio_mode::settle_audio(&self.window, &self.header);
        self.sync_audio_view();
    }

    /// The window was given a new size: only its width may change in the compact window.
    pub(crate) fn audio_resized(self: &Rc<Self>) {
        audio_mode::hold_audio_size(&self.window, &self.header);
        if self.compact_layout() {
            self.sync_audio_view();
        }
    }

    /// Asks for the cover of the file that just loaded. After the open's own reset of the worker,
    /// which would otherwise drop the request.
    pub(crate) fn request_cover(self: &Rc<Self>, info: &MediaInfo) {
        // An address has no cover to look for: the thumbnail instance must not open it, and a
        // playlist behind it must not reach a local file.
        if MediaProfile::for_info(info).artwork != Artwork::Cover
            || address::parse(&info.path).is_ok()
        {
            return;
        }
        let path = PathBuf::from(&info.path);
        let mut s = self.s.borrow_mut();
        let worker = s.thumbs.get_or_insert_with(ThumbWorker::spawn_default);
        worker.request(ThumbRequest {
            path,
            bucket: 0,
            cover: true,
        });
    }

    /// The worker found (or did not find) the cover of `path`.
    pub(crate) fn on_cover(self: &Rc<Self>, path: PathBuf, image: Option<ThumbImage>) {
        // A result for a file that is no longer open is dropped (the worker discards most of them).
        if !self.compact_layout() || self.s.borrow().media_path.as_deref() != Some(path.as_path()) {
            return;
        }
        let Some(image) = image else { return };
        let texture = image.texture();
        self.layer.with(|m| {
            if let Some(a) = m.audio.as_mut() {
                a.cover = Some(texture);
            }
        });
        self.layer.queue_draw();
    }
}
