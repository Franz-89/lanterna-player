//! The start screen on the controls side: showing it, leaving it and the Continue watching list.

use crate::app::state::Inner;
use crate::controls::model::AbLoop;
use crate::controls::thumb::ThumbWorker;
use crate::draw::anim::Target;
use crate::empty_state::recent;
use crate::panels::panel;
use crate::window;
use adw::prelude::*;
use lanterna_core::MediaProfile;
use std::rc::Rc;

impl Inner {
    /// Shows or hides the empty state (the window shows the lantern while nothing is open).
    pub(crate) fn set_empty(self: &Rc<Self>, shown: bool) {
        self.empty.set_shown(shown);
        self.layer.with(|m| m.empty = shown);
        // The start screen draws the name itself: in a short window the header's would run into it
        // (`window::build` does the same for the first one).
        self.header.set_show_title(!shown);
        if shown {
            self.window.set_title(Some(window::APP_TITLE));
            self.controller.refresh_recent();
            self.sync_recent_view();
        }
        // Before the first video frame the layer stays undrawn (it would delay that frame), unless
        // the empty state is what is waiting to be seen.
        if shown || self.s.borrow().ready || !self.profile().picture {
            self.layer.queue_draw();
        }
    }

    /// The file could not be played: back to the empty state, as when the app starts.
    pub(crate) fn reset_to_empty(self: &Rc<Self>) {
        self.leave_photo_edit();
        self.cancel_subtitle_sync(false);
        self.speech_closed();
        self.series_closed();
        // The playlist lists the files of the media that is gone: it does not stay over the empty screen.
        if self
            .layer
            .read(|m| matches!(m.panel, Some(panel::Panel::Playlist(_))))
            || self.statistics_showing()
            || self.image_info_showing()
        {
            self.close_panel();
        }
        self.close_gear();
        self.s.borrow_mut().profile = MediaProfile::default();
        self.shortcuts_file_changed();
        self.leave_audio();
        self.sync_bar_set();
        // The next picture opens a window of its own size, not the one that followed a picture.
        if let Some(sizing) = crate::window::SIZING.with(|s| s.borrow().upgrade()) {
            sizing.begin_file(MediaProfile::default());
        }
        self.forget_projection();
        self.cancel_click();
        self.hide_tooltip();
        {
            let mut s = self.s.borrow_mut();
            s.wanted = false;
            s.controls_visible = false;
            s.anim.cancel(Target::Controls);
            s.media_path = None;
            s.folder = None;
            s.ab_loop = AbLoop::Off;
            s.loading = 0;
            s.shuffled = false;
            s.chapters.clear();
            s.chapter_titles.clear();
            s.scrub = None;
            s.seek_shown = None;
            s.thumb_wanted = None;
            if let Some(worker) = &s.thumbs {
                worker.cancel();
            }
        }
        self.layer.with(|m| {
            m.wanted = false;
            m.controls_t = 0.0;
        });
        self.apply_controls();
        self.sync_subtitle_inset();
        self.show_cursor();
        self.sync_bar();
        self.set_empty(true);
    }

    /// Shows the files to continue on the start screen, and asks for their thumbnails while it is
    /// on screen.
    pub(crate) fn sync_recent_view(self: &Rc<Self>) {
        let entries = recent::continue_entries(&self.controller.recent_entries());
        self.layer.with(|m| m.recent_count = entries.len());
        self.empty.set_recent(entries);
        if self.empty.is_shown() {
            let missing = self.empty.missing_images();
            if !missing.is_empty() {
                let mut s = self.s.borrow_mut();
                let worker = s
                    .recent_thumbs
                    .get_or_insert_with(ThumbWorker::spawn_default);
                worker.request_recent(missing);
            }
        }
        self.layer.queue_draw();
    }

    /// Nothing on the start screen needs the thumbnail maker once a file opens: it goes, with its
    /// second mpv.
    pub(crate) fn stop_recent_thumbs(&self) {
        let worker = self.s.borrow_mut().recent_thumbs.take();
        if let Some(worker) = worker {
            worker.cancel_recent();
        }
    }
}
