//! The speech models on disk: free space, deleting them and shutting the generation down.

use super::*;

impl Inner {
    /// Bytes the speech models use on the disk.
    pub(crate) fn speech_space(&self) -> u64 {
        catalog::space_used(&self.speech.borrow().dirs.models)
    }

    /// While the models are being deleted no run may start (it would resolve or download files the
    /// deletion removes): says so and returns true.
    pub(crate) fn speech_deleting_notice(self: &Rc<Self>) -> bool {
        if !self.speech.borrow().deleting {
            return false;
        }
        self.osd_warning(|| i18n::text(Key::SpeechDeleteBusy).to_string());
        true
    }

    /// The Delete button of the settings: asks, then removes the models. Refused while a run uses them.
    pub(crate) fn speech_delete_models(self: &Rc<Self>) {
        let phase = self.speech.borrow().run.as_ref().map(|r| r.phase);
        if logic::models_busy(phase, self.translate.borrow().phase()) {
            self.osd_warning(|| i18n::text(Key::SpeechDeleteBusy).to_string());
            return;
        }
        if std::mem::replace(&mut self.speech.borrow_mut().deleting, true) {
            return;
        }
        let text = i18n::text_with(
            Key::SpeechDeleteConfirm,
            &[("size", &logic::megabytes(self.speech_space()).to_string())],
        );
        let (events, root) = {
            let speech = self.speech.borrow();
            (Arc::clone(&speech.events), speech.dirs.models.clone())
        };
        let this = Rc::clone(self);
        confirm::ask(&self.window, &text, Buttons::YesNo, move |yes| {
            if !yes {
                events.push(SpeechEvent::ModelsDeleted(None));
                return;
            }
            // Only now, when the user agreed: a run that only waits (for the playback, for the text)
            // goes away with its server. Saying no leaves everything running.
            this.speech_cancel(false);
            this.translate_cancel(false);
            let events = Arc::clone(&events);
            let spawned = std::thread::Builder::new()
                .name("lanterna-speech-delete".into())
                .spawn({
                    let (events, root) = (Arc::clone(&events), root);
                    move || {
                        let removed = catalog::remove_all(&root);
                        if let Err(e) = &removed {
                            log::warn!("speech: cannot delete {}: {e}", root.display());
                        }
                        events.push(SpeechEvent::ModelsDeleted(Some(removed.is_ok())));
                    }
                });
            if let Err(e) = spawned {
                log::warn!("speech: cannot start the deletion: {e}");
                events.push(SpeechEvent::ModelsDeleted(Some(false)));
            }
        });
    }

    /// The window is closing: nothing may keep running.
    pub(crate) fn speech_shutdown(self: &Rc<Self>) {
        self.speech_cancel(false);
    }
}
