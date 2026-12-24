//! Audio mode transitions and cover art delivery.

use std::path::PathBuf;
use std::sync::Arc;

use windows::Win32::UI::WindowsAndMessaging::{
    KillTimer, MoveWindow, SW_HIDE, SW_SHOWNA, ShowWindow,
};

use crate::app::{App, TIMER_CLICK, TIMER_IDLE, TIMER_THUMB};

use crate::audio_mode::frame;
use crate::controls::thumb::{CoverArt, ThumbRequest};
use crate::draw::anim::Target;
use crate::platform::util::Rect;
use crate::strings;
use crate::theme;
use crate::window;
use lanterna_core::common::audio_window::panel_rect;
use lanterna_core::media::profile::{Artwork, WindowLayout};

impl App {
    /// Moves the window to `layout`: the frame, the size and the compact view. The profile of the file is
    /// already the new one; the window follows it here.
    pub(crate) fn set_layout(&mut self, layout: WindowLayout, remembered_width: Option<u32>) {
        if self.win.layout == layout {
            return;
        }
        let compact = layout == WindowLayout::Compact;
        if compact {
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
        crate::audio_mode::frame::set_layout(self.hwnd, &mut self.win, layout);
        let (w, h) = self.client();
        // SAFETY: sizing and showing our own video container and cancelling our timers.
        unsafe {
            if !compact {
                // on_size leaves the hidden container alone in audio mode (e.g. through a fullscreen
                // switch), so bring it to the current client size before the next video shows.
                let _ = MoveWindow(self.container, 0, 0, w, h, true);
            }
            let _ = ShowWindow(self.container, if compact { SW_HIDE } else { SW_SHOWNA });
            let _ = KillTimer(Some(self.hwnd), TIMER_CLICK);
            let _ = KillTimer(Some(self.hwnd), TIMER_IDLE);
            let _ = KillTimer(Some(self.hwnd), TIMER_THUMB);
        }
        if compact {
            crate::audio_mode::frame::fit_to_audio(self.hwnd, &mut self.win);
            self.show_cursor();
        } else {
            self.sync_layout();
        }
        self.after_geometry_change();
    }

    /// Opens the panel under the compact player, at the remembered height: the window grows
    /// downward. Nothing happens in the full layout.
    pub(crate) fn open_audio_panel(&mut self) {
        if !self.win.is_compact() || self.win.panel_height.is_some() {
            return;
        }
        self.win.panel_remembered = self
            .win
            .panel_remembered
            .or_else(|| frame::load_audio_panel_height(&self.config_dir));
        let height = self
            .win
            .panel_remembered
            .unwrap_or(theme::AUDIO_PANEL_DEFAULT_H);
        self.apply_audio_panel(Some(height));
    }

    /// Closes the panel; a compact window shrinks back to the player.
    pub(crate) fn close_audio_panel(&mut self) {
        if self.win.panel_height.is_some() {
            self.apply_audio_panel(None);
        }
    }

    pub(crate) fn toggle_audio_panel(&mut self) {
        if self.win.panel_height.is_some() {
            self.close_audio_panel();
        } else {
            self.open_audio_panel();
        }
    }

    /// The panel in client pixels, while it is on screen.
    pub(crate) fn audio_panel_rect(&self) -> Option<Rect> {
        if !self.win.is_compact_framed() || self.win.panel_height.is_none() {
            return None;
        }
        let ((w, h), s) = (self.client(), self.scale);
        let r = panel_rect(w as f32 / s, h as f32 / s);
        Some(Rect::new(r.x * s, r.y * s, r.w * s, r.h * s))
    }

    /// Full screen and a window that is not normal take the new size when they end.
    fn apply_audio_panel(&mut self, panel: Option<u32>) {
        frame::set_panel(&mut self.win, panel);
        // Also when a picture closes the panel and the window is no longer compact.
        self.with_ui(|ui| {
            ui.set_audio_panel(panel.is_some());
            Ok(())
        });
        if !self.win.is_compact() {
            return;
        }
        if !self.win.fullscreen {
            if window::normal(self.hwnd) {
                frame::fit_to_audio(self.hwnd, &mut self.win);
            } else {
                self.win.audio_size_pending = true;
            }
        }
        self.after_geometry_change();
        self.redraw_all();
    }

    /// Brings the compact view and the bar of the compositor to the layout of the window and the bar set of the
    /// file.
    pub(crate) fn sync_layout(&mut self) {
        let framed = self.win.is_compact_framed();
        if let Some(ui) = &mut self.ui {
            ui.set_layout(self.win.layout, self.profile.bar, framed);
            ui.set_audio_panel(self.win.panel_height.is_some());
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
        if self.profile.artwork == Artwork::Cover && self.has_media {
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
