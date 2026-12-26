//! The recent files as the controller keeps and reports them.

use super::*;

impl Controller {
    // ---- recent files

    /// The files to show: empty while "remember recent files" is off.
    pub fn recent_entries(&self) -> Vec<RecentEntry> {
        if self.settings.borrow().remember_recent {
            self.recent.borrow().entries.clone()
        } else {
            Vec::new()
        }
    }

    fn send_recent(&self, request: Request) {
        if !self.persist {
            return;
        }
        let mut state = self.recent.borrow_mut();
        if state.worker.is_none() {
            let bridge = self.bridge.clone();
            state.worker = recent::Worker::start(
                default_dirs().data_dir,
                move |generation, entries| {
                    bridge.push(Raw::Recent {
                        generation,
                        entries,
                    })
                },
                || {},
            );
        }
        if let Some(worker) = &state.worker {
            worker.send(request);
        }
    }

    /// Reads the list again (files that disappeared are dropped).
    pub fn refresh_recent(&self) {
        if self.settings.borrow().remember_recent && !self.closing.get() {
            let generation = self.recent.borrow().generation;
            self.send_recent(Request::Refresh(generation));
        }
    }

    /// Forgets every recent file.
    pub fn clear_recent(&self) {
        let generation = {
            let mut state = self.recent.borrow_mut();
            state.generation = state.generation.wrapping_add(1);
            state.entries.clear();
            state.generation
        };
        // The open file is not put back by its next progress save.
        let _ = self.recent.borrow_mut().tracker.finish();
        self.send_recent(Request::Clear(generation));
        self.notify(&Update::Recent);
    }

    pub(crate) fn on_recent(&self, generation: u64, entries: Vec<RecentEntry>) {
        if self.closing.get() {
            return;
        }
        {
            let mut state = self.recent.borrow_mut();
            if generation != state.generation || state.entries == entries {
                return;
            }
            state.entries = entries;
        }
        self.notify(&Update::Recent);
    }

    fn touch_recent(&self, progress: recent::Progress) {
        if self.settings.borrow().remember_recent {
            let generation = self.recent.borrow().generation;
            self.send_recent(Request::Touch(progress, generation));
        }
    }

    pub(crate) fn track_recent(&self, state: &PlaybackState) {
        if !self.settings.borrow().remember_recent {
            return;
        }
        let due = self.recent.borrow_mut().tracker.track(state, recent::now());
        if let Some(progress) = due {
            self.touch_recent(progress);
        }
    }

    pub(crate) fn recent_loaded(&self, info: &MediaInfo) {
        let remember = self.settings.borrow().remember_recent;
        let loaded = self
            .recent
            .borrow_mut()
            .tracker
            .loaded(info, remember, recent::now());
        for progress in [loaded.previous, loaded.current].into_iter().flatten() {
            self.touch_recent(progress);
        }
        if let Some(position) = loaded.seek_to {
            self.run("continue watching", None, move |p| {
                p.seek_absolute(position)
            });
            self.notify(&Update::Resumed(position));
        }
    }

    /// The window closes: the open file's progress is saved and the list's thread finishes.
    /// Returns the thread's handle: the caller joins it once the player is down, so the last save
    /// overlaps with the rest of the shutdown instead of delaying it.
    pub(crate) fn stop_recent(&self) -> Option<std::thread::JoinHandle<()>> {
        self.finish_recent();
        let worker = self.recent.borrow_mut().worker.take();
        worker.and_then(recent::Worker::stop)
    }

    /// The file ended or failed: its progress is saved for good (a finished file leaves "Continue
    /// watching") and it is not tracked any more.
    pub(crate) fn finish_recent(&self) {
        let state = self.state.borrow().clone();
        self.track_recent(&state);
        let last = self.recent.borrow_mut().tracker.finish();
        if let Some(progress) = last {
            self.touch_recent(progress);
        }
    }

    /// Saves where the open file is now, and goes on tracking it: the computer is about to go down.
    pub(crate) fn save_recent_now(&self) {
        let state = self.state.borrow().clone();
        self.track_recent(&state);
        let current = self.recent.borrow().tracker.current();
        if let Some(progress) = current {
            self.touch_recent(progress);
        }
    }

    /// Keeps the subtitles above the bar: `inset_px` is the height of the strip at the bottom of the
    /// window (physical pixels) they must stay above, `None` for the default place. Only the latest
    /// value of a burst reaches the player.
    pub fn set_subtitle_inset(&self, inset_px: Option<u32>, window_height_px: u32) {
        self.run("subtitle position", Some("subtitle-inset"), move |p| {
            p.set_subtitle_bottom_inset(inset_px, window_height_px)
        });
    }

    pub(crate) fn schedule_save(&self) {
        if !self.persist || self.save_timer.borrow().is_some() {
            return;
        }
        let me = self.me.clone();
        let id = glib::timeout_add_local_once(SAVE_DELAY, move || {
            if let Some(controller) = me.upgrade() {
                controller.save_timer.borrow_mut().take();
                controller.write_settings();
            }
        });
        *self.save_timer.borrow_mut() = Some(id);
    }

    fn write_settings(&self) {
        if !self.persist {
            return;
        }
        if self.invalid_file.replace(false) {
            Settings::set_aside_invalid(&self.config_dir);
        }
        if let Err(e) = self.settings.borrow().save(&self.config_dir) {
            eprintln!("lanterna: cannot save settings: {e}");
        }
    }

    /// Writes the settings (with the window size, if known) and the resume position now, and
    /// changes nothing else: unlike `save_on_close` it can be followed by playback going on, for
    /// example when a logout that was announced gets cancelled.
    pub fn checkpoint(&self, window: Option<WindowGeometry>) {
        if window.is_some() {
            self.settings.borrow_mut().window = window;
        }
        self.write_settings();
        if let Some(player) = self.player() {
            player.save_resume_now();
        }
    }

    /// The window is closing: remember its size and the volume.
    pub fn save_on_close(&self, window: Option<WindowGeometry>) {
        self.closing.set(true);
        if let Some(source) = self.save_timer.borrow_mut().take() {
            source.remove();
        }
        {
            let mut settings = self.settings.borrow_mut();
            if window.is_some() {
                settings.window = window;
            }
        }
        self.write_settings();
    }
}
