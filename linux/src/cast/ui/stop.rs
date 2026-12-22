//! Stopping a cast, leaving it for a new file and shutting it down.

use super::*;

impl Inner {
    // ------------------------------------------------------------------ stopping

    /// The user asks to stop: the TV is stopped on a worker and playback resumes here from where it was.
    pub(crate) fn stop_cast(self: &Rc<Self>) {
        let stopping = {
            let mut c = self.cast.borrow_mut();
            let Some(active) = c.active.as_mut().filter(|a| !a.leaving) else {
                return;
            };
            active.leaving = true;
            active.cancel.store(true, Ordering::SeqCst);
            (active.id, cast::release_controller(&active.slot))
        };
        log::info!("cast: stopping on request");
        cast::stop_in_background(stopping.1, &self.cast_events, stopping.0, true);
        self.sync_bar();
    }

    /// Leaves the cast mode. `stop_tv`: the TV still has to be stopped (on a worker). `notice` says
    /// why, with how serious that is.
    pub(crate) fn end_cast(
        self: &Rc<Self>,
        resume: Resume,
        notice: Option<(Key, Severity)>,
        stop_tv: bool,
    ) {
        let active = {
            let mut c = self.cast.borrow_mut();
            if let Some(timer) = c.recast_timer.take() {
                timer.remove();
            }
            c.active.take()
        };
        let Some(active) = active else { return };
        active.cancel.store(true, Ordering::SeqCst);
        if stop_tv {
            cast::stop_in_background(
                cast::release_controller(&active.slot),
                &self.cast_events,
                active.id,
                false,
            );
        }
        log::info!("cast: left the cast mode ({resume:?})");
        match resume {
            Resume::Play(pos) | Resume::Pause(pos) => {
                self.controller.seek_exact(pos);
                self.controller
                    .set_paused(!matches!(resume, Resume::Play(_)));
            }
            Resume::Restore => self.controller.set_paused(active.was_paused),
        }
        // Dropping `active` here gives the computer back its permission to suspend.
        drop(active);
        if let Some((key, severity)) = notice {
            // Even a plain one (the video ended) stays long enough to be read.
            let hold = severity.hold().max(theme::OSD_HOLD_LONG);
            self.osd_as(severity, move || i18n::text(key).to_owned(), hold);
        }
        self.sync_bar();
        self.refresh_cast_menus();
        self.speech_surroundings_changed();
        self.schedule_idle();
    }

    /// Another file is being opened: the TV stops, the new file plays here.
    pub(crate) fn cast_leave_for_new_file(self: &Rc<Self>) {
        if self.cast_active() {
            self.end_cast(Resume::Restore, None, true);
        }
    }

    /// A file finished loading: if it is not the one being cast, the cast is over.
    pub(crate) fn cast_file_loaded(self: &Rc<Self>, path: &str) {
        let other = self
            .cast
            .borrow()
            .active
            .as_ref()
            .is_some_and(|a| a.path != Path::new(path));
        if other {
            self.cast_leave_for_new_file();
        }
    }

    /// Closing the application: the TV is stopped before the process goes, within a few seconds.
    pub(crate) fn cast_shutdown(&self, session_ending: bool) {
        let limit = if session_ending {
            SESSION_END_WAIT
        } else {
            EXIT_WAIT
        };
        let started = Instant::now();
        let active = {
            let mut c = self.cast.borrow_mut();
            c.closed = true;
            for timer in [c.search_timer.take(), c.recast_timer.take()]
                .into_iter()
                .flatten()
            {
                timer.remove();
            }
            c.active.take()
        };
        if let Some(active) = active {
            active.cancel.store(true, Ordering::SeqCst);
            if let Some(controller) = cast::release_controller(&active.slot) {
                cast::disconnect_within(controller, limit);
            }
        }
        // A stop the user asked for earlier may still be on its way to the TV.
        cast::wait_for_stops(limit.saturating_sub(started.elapsed()));
    }
}
