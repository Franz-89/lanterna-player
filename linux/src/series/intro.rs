//! "Mark the intro": the user marks where the opening starts and ends in one episode, the core
//! fingerprints that stretch, and the same sound is looked for in the other episodes of the folder.
//! The rules and the state are the core's; this file gives the session its search (workers at a
//! low priority that report through the controller's bridge) and the open file as the search
//! needs it.

use std::rc::Rc;
use std::sync::Arc;

use lanterna_core::MediaInfo;
use lanterna_core::media::intro::session::{DiskScanner, IntroReport, IntroSession};
use lanterna_core::media::series_session::{IntroFile, intro_file};

use crate::app::controller::Raw;
use crate::app::state::Inner;
use crate::menus::IntroMenu;

/// What the intro worker threads tell the window.
pub(crate) type Event = IntroReport;

/// Lowers the priority of the calling worker thread; the ffmpeg it starts inherits it, so a
/// search never competes with playback.
fn lower_priority() {
    // SAFETY: setpriority only reads its integer arguments; `who` 0 is the calling thread.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 15);
    }
}

impl Inner {
    /// Gives the session what searches and keeps the marks, once, before the first file.
    pub(crate) fn series_attach_intro(&self) {
        let dir = self.speech.borrow().dirs().data.join("intro");
        let scanner =
            DiskScanner::new(dir, crate::cast::find_ffmpeg).with_thread_hook(lower_priority);
        let bridge = self.controller.bridge();
        let session = IntroSession::new(
            Arc::new(scanner),
            Arc::new(move |report| bridge.push(Raw::Intro(report))),
        );
        self.series.borrow_mut().session.attach_intro(session);
    }

    /// `info` as the intro search needs it, when its sound can be fingerprinted.
    pub(super) fn intro_file_of(&self, info: &MediaInfo) -> Option<IntroFile> {
        intro_file(info, self.controller.state().audio_track)
    }

    /// The open file as the intro search needs it.
    fn intro_file_now(&self) -> Option<IntroFile> {
        let info = self.controller.media()?;
        self.intro_file_of(&info)
    }

    /// The playback state changed: a file whose audio track was not known when it opened gets its
    /// intro looked up now.
    pub(crate) fn intro_state_changed(self: &Rc<Self>) {
        // The state ticks often: a file already looked up costs nothing here.
        if !self.series.borrow().session.intro_wanted() {
            return;
        }
        let file = self.intro_file_now();
        self.series_call(|s, f| {
            s.intro_state_changed(file.as_ref(), f);
            Vec::new()
        });
    }

    /// What the "Series intro" menu shows.
    pub(crate) fn intro_menu_state(&self) -> IntroMenu {
        let file = self.intro_file_now();
        let facts = self.series_facts();
        self.series
            .borrow()
            .session
            .intro_menu(file.as_ref(), &facts)
    }

    /// Shift+X: the first press marks where the intro starts, the second where it ends.
    pub(crate) fn mark_intro(self: &Rc<Self>) {
        let file = self.intro_file_now();
        let position = self.watched_position();
        self.series_call(|s, f| s.mark_intro(file.as_ref(), position, f));
    }

    pub(crate) fn mark_intro_start(self: &Rc<Self>) {
        let file = self.intro_file_now();
        let position = self.watched_position();
        self.series_call(|s, f| s.mark_intro_start(file.as_ref(), position, f));
    }

    pub(crate) fn mark_intro_end(self: &Rc<Self>) {
        let file = self.intro_file_now();
        let position = self.watched_position();
        self.series_call(|s, f| s.mark_intro_end(file.as_ref(), position, f));
    }

    /// Forgets the mark of the series, the answers kept for it and the intro offered now.
    pub(crate) fn clear_intro(self: &Rc<Self>) {
        let file = self.intro_file_now();
        self.series_call(|s, f| s.clear_intro(file.as_ref(), f));
    }

    /// A report of the intro workers arrived.
    pub(crate) fn on_intro_event(self: &Rc<Self>, report: Event) {
        let file = self.intro_file_now();
        self.series_call(|s, f| s.intro_reported(report, file.as_ref(), f));
    }
}
