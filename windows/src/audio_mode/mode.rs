//! Audio mode transitions and cover art delivery.

use std::path::PathBuf;
use std::sync::Arc;

use windows::Win32::UI::WindowsAndMessaging::{
    KillTimer, MoveWindow, SW_HIDE, SW_SHOWNA, ShowWindow,
};

use crate::app::{App, TIMER_CLICK, TIMER_IDLE, TIMER_THUMB};

use crate::controls::thumb::{CoverArt, ThumbRequest};
use crate::draw::anim::Target;
use crate::strings;
use crate::window;

impl App {
    pub(crate) fn set_audio_mode(&mut self, audio: bool, remembered_width: Option<u32>) {
        if self.win.audio == audio {
            return;
        }
        if audio {
            self.leave_pip();
            if self.video_fit_pending.is_none()
                && let Some(geometry) = window::capture_geometry(self.hwnd, &self.win)
            {
                self.settings.window = Some(geometry);
            }
            self.video_fit_pending = None;
            self.win.audio_width = self.win.audio_width.or(remembered_width);
        }
        self.focus_clear();
        self.set_hover(None);
        self.last_tooltip = None;
        self.anim.cancel(Target::Glyph);
        self.anim.cancel(Target::Controls);
        self.glyph_progress = 1.0;
        self.with_ui(|ui| {
            ui.set_tooltip(None)?;
            ui.hide_glyph()
        });
        crate::audio_mode::frame::set_audio_mode(self.hwnd, &mut self.win, audio);
        let (w, h) = self.client();
        // SAFETY: sizing and showing our own video container and cancelling our timers.
        unsafe {
            if !audio {
                // on_size leaves the hidden container alone in audio mode (e.g. through a fullscreen
                // switch), so bring it to the current client size before the next video shows.
                let _ = MoveWindow(self.container, 0, 0, w, h, true);
            }
            let _ = ShowWindow(self.container, if audio { SW_HIDE } else { SW_SHOWNA });
            let _ = KillTimer(Some(self.hwnd), TIMER_CLICK);
            let _ = KillTimer(Some(self.hwnd), TIMER_IDLE);
            let _ = KillTimer(Some(self.hwnd), TIMER_THUMB);
        }
        if audio {
            crate::audio_mode::frame::fit_to_audio(self.hwnd, &mut self.win);
            self.show_cursor();
        } else {
            self.sync_audio_layout();
        }
        self.after_geometry_change();
    }

    pub(crate) fn sync_audio_layout(&mut self) {
        let compact = self.win.audio && !self.win.fullscreen && !self.win.audio_size_pending;
        if let Some(ui) = &mut self.ui {
            ui.set_audio_mode(self.win.audio, compact);
        }
    }

    pub(crate) fn sync_audio_labels(&mut self) {
        if let Some(info) = &self.info
            && let Some(ui) = &mut self.ui
        {
            ui.set_audio_details(&strings::audio_details(
                info.artist.as_deref(),
                info.album.as_deref(),
            ));
        }
    }

    pub(crate) fn request_cover(&mut self, path: PathBuf) {
        self.thumb_worker().request(ThumbRequest::Cover(path));
    }

    pub(crate) fn clear_cover(&mut self) {
        if let Some(worker) = &self.thumbs {
            worker.cancel();
        }
        if self.cover.take().is_some() {
            self.with_ui(|ui| {
                ui.set_audio_cover(None);
                Ok(())
            });
        }
        self.sync_smtc_cover();
    }

    pub(crate) fn on_cover_ready(&mut self, cover: CoverArt) {
        // The thumbnail worker discards results invalidated by a new load or a pending open.
        if self.win.audio && self.has_media {
            let cover = Arc::new(cover);
            self.cover = Some(Arc::clone(&cover));
            self.with_ui(|ui| {
                ui.set_audio_cover(Some(cover));
                Ok(())
            });
            self.sync_smtc_cover();
            self.flush();
        }
    }
}
