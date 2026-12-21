//! What the translation reports: cancel, the loaded file and the progress of the run.

use super::*;

impl Inner {
    /// Ends the translation. `notice` shows that it was stopped.
    pub(crate) fn translate_cancel(self: &Rc<Self>, notice: bool) {
        let run = {
            let mut translate = self.translate.borrow_mut();
            translate.pending = None;
            translate.follow = None;
            translate.run.take()
        };
        let Some(run) = run else {
            return;
        };
        run.handle.cancel();
        if run.calibrating {
            self.refresh_settings_rows();
        }
        if notice && self.controller.media().is_some_and(|i| i.path == run.path) {
            self.auto_user_choice(true);
        }
        self.auto_finished(run.session, TOutcome::Cancelled, notice);
        if notice {
            let key = if run.phase == TPhase::Downloading {
                Key::OsdSpeechDownloadCancelled
            } else {
                Key::OsdTranslateStopped
            };
            self.osd(move || i18n::text(key).to_string(), theme::OSD_HOLD);
        }
        self.refresh_menu_if_closed();
    }

    /// A file is being opened: the swap on its way is forgotten (its answer would be discarded).
    pub(crate) fn translate_forget_swap(&self) {
        if let Some(track) = self.translate.borrow_mut().track.as_mut() {
            track.adding = false;
            track.reload = false;
            track.in_flight = None;
        }
    }

    /// Ends the run for a file that is being opened or loaded; a translation waiting for the
    /// generated text to grow stays (it only goes on for the same file).
    pub(crate) fn translate_cancel_keeping_follow(self: &Rc<Self>) {
        let follow = self.translate.borrow_mut().follow.take();
        self.translate_cancel(false);
        self.translate.borrow_mut().follow = follow;
    }

    /// A file was loaded: a translation belongs to the file it started on.
    pub(crate) fn translate_loaded(self: &Rc<Self>, info: &MediaInfo) {
        // A run belongs to the load it started on, a reload of the same path included.
        self.translate_cancel_keeping_follow();
        let mut translate = self.translate.borrow_mut();
        // A file that was just loaded has none of the tracks added to the one before.
        if translate
            .track
            .as_ref()
            .is_some_and(|t| t.path != info.path)
        {
            translate.target = None;
        }
        translate.track = None;
        translate.original = None;
        if translate
            .follow
            .as_ref()
            .is_some_and(|f| f.automatic || f.path != info.path)
        {
            translate.follow = None;
        }
    }

    /// The playback state changed: the translation follows the position.
    pub(crate) fn translate_state(&self) {
        let translate = self.translate.borrow();
        if translate.run.is_some() {
            translate
                .position
                .store(self.controller.state().position.to_bits(), Ordering::SeqCst);
        }
    }
}
