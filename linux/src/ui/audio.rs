//! Audio files: the same window turned into a small music player (mirrors
//! `windows/src/app/audio.rs`). The window itself (size, header bar, what to give back) is in
//! `crate::window`; this is the controls' side: the cover and the texts, the bar of the compact
//! window, the cover's delivery and the features that need a picture to work on.
//!
//! The kind is decided once per file, when it has loaded, from the tracks the core found (an
//! `.ogg` or `.mka` may hold video), never from the extension.

use std::path::PathBuf;
use std::rc::Rc;

use gtk::prelude::*;
use lanterna_core::{MediaInfo, MediaKind};

use super::Inner;
use super::layer::AudioView;
use super::thumb::{ThumbImage, ThumbRequest, ThumbWorker};
use crate::{startup, strings, window};

impl Inner {
    /// The open file is audio: no picture-in-picture, 360 view, seek previews, aspect ratio or
    /// screenshot, and the window is the compact player.
    pub(super) fn is_audio(&self) -> bool {
        self.s.borrow().audio
    }

    /// Sets the window and the layer up for the kind of the file that just loaded.
    pub(super) fn sync_media_kind(self: &Rc<Self>, info: &MediaInfo) {
        if info.kind == MediaKind::Audio {
            self.enter_audio(info);
        } else {
            self.leave_audio();
        }
    }

    fn enter_audio(self: &Rc<Self>, info: &MediaInfo) {
        let was_audio = std::mem::replace(&mut self.s.borrow_mut().audio, true);
        if !was_audio {
            // Nothing of the video's tools applies: leave the compact video window, drop the
            // preview worker's frames and the keyboard focus ring.
            self.leave_pip();
            self.hide_tooltip();
            self.focus_clear();
            self.set_hot(None);
            window::enter_audio(&self.window, &self.header);
            self.show_cursor();
        }
        let details = strings::audio_details(info.artist.as_deref(), info.album.as_deref());
        let title = window::media_title(info);
        self.layer.with(|m| {
            m.audio = Some(AudioView {
                compact: true,
                top: 0.0,
                title,
                details,
                cover: None,
            });
        });
        self.sync_audio_view();
    }

    /// A video (or nothing) takes the window back from the audio player.
    pub(super) fn leave_audio(self: &Rc<Self>) {
        if !std::mem::replace(&mut self.s.borrow_mut().audio, false) {
            return;
        }
        if let Some(worker) = &self.s.borrow().thumbs {
            worker.cancel();
        }
        self.layer.with(|m| {
            m.audio = None;
            m.bar.set_audio(false);
        });
        window::leave_audio(&self.window, &self.header);
        self.sync_audio_view();
        self.apply_controls();
        self.layer.queue_draw();
    }

    /// The compact bar and the content area follow the window: full screen has the big cover and
    /// the normal bar, the window has the small one under the header bar.
    pub(super) fn sync_audio_view(&self) {
        let fullscreen = self.window.is_fullscreen();
        let top = if fullscreen {
            0.0
        } else {
            window::header_height(&self.header) as f32
        };
        let (w, h) = (self.layer.width() as f32, self.layer.height() as f32);
        self.layer.with(|m| {
            let compact = m.audio.is_some() && !fullscreen;
            if let Some(a) = m.audio.as_mut() {
                a.compact = compact;
                a.top = top;
            }
            m.bar.set_audio(compact);
            m.sync_geometry(w, h);
        });
        self.sync_bar();
        self.layer.queue_draw();
    }

    /// The window was given a new size: only its width may change in the compact window.
    pub(super) fn audio_resized(&self) {
        window::hold_audio_size(&self.window, &self.header);
        if self.is_audio() {
            self.sync_audio_view();
        }
    }

    /// Asks for the cover of the file that just loaded. After the open's own reset of the worker,
    /// which would otherwise drop the request.
    pub(super) fn request_cover(self: &Rc<Self>, info: &MediaInfo) {
        if info.kind != MediaKind::Audio {
            return;
        }
        let path = PathBuf::from(&info.path);
        let mut s = self.s.borrow_mut();
        let worker = s.thumbs.get_or_insert_with(|| {
            ThumbWorker::spawn(
                startup::libmpv_path(),
                lanterna_core::default_dirs().data_dir.join("thumbnails"),
            )
        });
        worker.request(ThumbRequest {
            path,
            bucket: 0,
            cover: true,
        });
    }

    /// The worker found (or did not find) the cover of `path`.
    pub(super) fn on_cover(self: &Rc<Self>, path: PathBuf, image: Option<ThumbImage>) {
        // A result for a file that is no longer open is dropped (the worker discards most of them).
        if !self.is_audio() || self.s.borrow().media_path.as_deref() != Some(path.as_path()) {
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
