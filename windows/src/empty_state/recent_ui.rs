//! Recent history lives on a worker because even normalizing a path may touch a network drive.

use std::path::PathBuf;
use std::sync::Arc;

use lanterna_core::library::recent_tracker::RecentTracker;
use lanterna_core::library::recent_worker::{Request, Worker, now};
use lanterna_core::{MediaInfo, PlaybackState, RecentEntry};

use crate::app::{App, WM_RECENT_THUMBS};
use crate::controls::osd::Osd;

use crate::controls::thumb::{ThumbRequest, ThumbResult, ThumbWorker};
use crate::draw::widgets::WidgetId;
use crate::empty_state::empty::resume_position;
use crate::video::engine::{CoreEvent, Events};

#[derive(Default)]
pub(crate) struct History {
    pub entries: Vec<RecentEntry>,
    generation: u64,
    worker: Option<Worker>,
    tracker: RecentTracker,
    pending_first_touch: bool,
    thumbs: Option<ThumbWorker>,
}

fn start_history(dir: PathBuf, events: Arc<Events>) -> Option<Worker> {
    let listed = Arc::clone(&events);
    Worker::start(
        dir,
        move |generation, entries| {
            listed.push(CoreEvent::Recent {
                generation,
                entries,
            })
        },
        move || events.push(CoreEvent::RecentStopped),
    )
}

/// The rows of Continue watching: unfinished files, newest first. Finished ones stay in Open recent.
fn continue_entries(entries: &[RecentEntry]) -> Vec<RecentEntry> {
    lanterna_core::library::recent::continue_entries(
        entries,
        lanterna_core::library::recent::ContinuePolicy::default(),
    )
}

impl App {
    fn send_recent(&mut self, request: Request) {
        if self.opts.measure {
            return;
        }
        if self.recent.worker.is_none() {
            self.recent.worker = start_history(self.data_dir.clone(), Arc::clone(&self.events));
        }
        if let Some(worker) = &self.recent.worker {
            worker.send(request);
        }
    }

    pub(crate) fn refresh_recent(&mut self) {
        if self.settings.remember_recent && !self.shutting_down {
            self.send_recent(Request::Refresh(self.recent.generation));
        }
    }

    pub(crate) fn clear_recent(&mut self) {
        self.recent.generation = self.recent.generation.wrapping_add(1);
        let _ = self.recent.tracker.finish();
        self.on_recent(self.recent.generation, Vec::new());
        self.send_recent(Request::Clear(self.recent.generation));
    }

    pub(crate) fn on_recent(&mut self, generation: u64, entries: Vec<RecentEntry>) {
        if self.shutting_down
            || generation != self.recent.generation
            || self.recent.entries == entries
        {
            return;
        }
        let entries = if self.settings.remember_recent {
            entries
        } else {
            Vec::new()
        };
        let old_paths = continue_entries(&self.recent.entries)
            .into_iter()
            .map(|e| e.path);
        let new_paths = continue_entries(&entries).into_iter().map(|e| e.path);
        let paths_changed = old_paths.ne(new_paths);
        if paths_changed {
            if matches!(self.focus, Some(WidgetId::Recent(_))) {
                self.focus_clear();
            }
            if matches!(self.pressed, Some(WidgetId::Recent(_))) {
                self.on_capture_lost();
            }
            if matches!(self.hover, Some(WidgetId::Recent(_))) {
                self.set_hover(None);
            }
        }
        self.recent.entries = entries;
        if self.empty_visible() {
            self.sync_recent_view();
        }
    }

    pub(crate) fn sync_recent_view(&mut self) {
        let entries = continue_entries(&self.recent.entries);
        let Some(ui) = self.ui.as_mut() else { return };
        let request = ui.set_recent(&entries);
        self.dirty_empty = true;
        self.needs_commit = true;
        if !request.is_empty() {
            // One worker renders the rows one after the other; it is dropped as soon as a file opens.
            self.recent
                .thumbs
                .get_or_insert_with(|| {
                    ThumbWorker::spawn(
                        self.libmpv.clone(),
                        self.thumb_dir.clone(),
                        self.hwnd,
                        WM_RECENT_THUMBS,
                    )
                })
                .request(ThumbRequest::Recent(request));
        }
    }

    pub fn on_recent_thumbs(&mut self) {
        if let Some(ThumbResult::Recent(images)) = self
            .recent
            .thumbs
            .as_ref()
            .and_then(ThumbWorker::take_result)
            && let Some(ui) = self.ui.as_mut()
        {
            ui.set_recent_images(images);
            self.dirty_empty = true;
            self.flush();
        }
    }

    /// Drops the thumbnail worker (and its libmpv): nothing on the start screen needs it once a file opens.
    pub(crate) fn stop_recent_thumbs(&mut self) {
        if let Some(worker) = self.recent.thumbs.take() {
            worker.cancel();
        }
    }

    pub(crate) fn track_recent_progress(&mut self, state: &PlaybackState) {
        if !self.settings.remember_recent {
            return;
        }
        if let Some(progress) = self.recent.tracker.track(state, now()) {
            self.send_recent(Request::Touch(progress, self.recent.generation));
        }
    }

    /// The user seeked: from here on the playback position is real progress.
    pub(crate) fn recent_user_seeked(&mut self) {
        self.recent.tracker.user_seeked();
    }

    /// Saves where the open file is now, and goes on tracking it.
    pub(crate) fn save_recent_progress_now(&mut self) {
        if let Some(player) = self.engine.player() {
            self.track_recent_progress(&player.state());
        }
        if self.settings.remember_recent
            && let Some(progress) = self.recent.tracker.current()
        {
            self.send_recent(Request::Touch(progress, self.recent.generation));
        }
    }

    pub(crate) fn record_recent_progress(&mut self) {
        self.recent.pending_first_touch = false;
        if let Some(progress) = self.recent.tracker.finish()
            && self.settings.remember_recent
        {
            self.send_recent(Request::Touch(progress, self.recent.generation));
        }
    }

    pub(crate) fn recent_loaded(&mut self, info: &MediaInfo) {
        self.stop_recent_thumbs();
        self.record_recent_progress();
        let remember = self.settings.remember_recent && !self.opts.measure;
        let loaded = self.recent.tracker.loaded(info, remember, now());
        if let Some(pos) = loaded.seek_to {
            self.engine
                .run("continue watching", move |p| p.seek_absolute(pos));
            self.osd(Osd::Resume(pos));
        }
        if loaded.current.is_some() {
            self.recent.pending_first_touch = true;
            if !self.opts.starts_with_media || crate::platform::timing::first_frame_done() {
                self.touch_first_recent();
            }
        }
    }

    pub(crate) fn touch_first_recent(&mut self) {
        if std::mem::take(&mut self.recent.pending_first_touch)
            && let Some(progress) = self.recent.tracker.current()
        {
            self.send_recent(Request::Touch(progress, self.recent.generation));
        }
    }

    pub(crate) fn open_recent(&mut self, index: usize) {
        if self.empty_visible()
            && let Some(entry) = continue_entries(&self.recent.entries).get(index)
        {
            let path = entry.path.clone();
            let resume = resume_position(entry);
            self.open_path(path.clone());
            self.recent.tracker.continue_from(path, resume);
        }
    }

    pub(crate) fn cancel_recent_resume(&mut self) {
        self.recent.tracker.cancel_continue();
    }

    pub(crate) fn stop_recent(&mut self) -> bool {
        if let Some(player) = self.engine.player() {
            self.track_recent_progress(&player.state());
        }
        self.record_recent_progress();
        self.stop_recent_thumbs();
        self.recent
            .worker
            .take()
            .is_some_and(|worker| worker.stop().is_some())
    }
}
