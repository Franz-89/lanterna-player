//! Whether automatic translation is ready: the processor check and the languages involved.

use super::*;

impl Inner {
    pub(crate) fn auto_ready(&self) -> bool {
        self.auto
            .borrow()
            .local
            .is_some_and(|l| l.ready && !l.unavailable)
    }

    fn subtitle_language(&self, track: &Track) -> Option<String> {
        if Some(track.id) == self.speech_track_id() {
            self.speech_language()
        } else if Some(track.id) == self.translated_id() {
            self.translate.borrow().target.clone()
        } else {
            track.lang.clone()
        }
    }

    pub(crate) fn auto_need(&self, target: &str, available: bool) -> Need {
        let selected = self.selected_subtitle();
        let current = self.controller.state().subtitle_track;
        Need {
            selected_lang: selected.as_ref().and_then(|t| self.subtitle_language(t)),
            selected_is_text: selected
                .as_ref()
                .is_some_and(|t| !logic::is_image_codec(t.codec.as_deref())),
            other_langs: self
                .controller
                .tracks()
                .iter()
                .filter(|t| t.kind == TrackKind::Subtitle && Some(t.id) != current)
                .map(|t| self.subtitle_language(t))
                .collect(),
            target: target.to_string(),
            available,
        }
    }

    pub(crate) fn auto_available(&self) -> bool {
        let media = self.controller.media();
        let playing = self.controller.state().path;
        auto::available(
            self.s.borrow().wanted && media.is_some(),
            self.cast_active(),
            media.as_ref().map(|i| i.path.as_str()),
            playing.as_deref(),
        )
    }

    /// Looks at the state of the file and decides whether to ask, start or do nothing.
    pub(crate) fn auto_check(self: &Rc<Self>) {
        if self.auto.borrow().shutting_down
            || self.s.borrow().loading > 0
            || self.translate_session().is_some()
        {
            return;
        }
        // mpv can publish the new sid before TrackAdded identifies it as generated.
        if self.speech_adding_track() {
            return;
        }
        let (enabling_now, file) = {
            let auto = self.auto.borrow();
            (auto.enabling, auto.file)
        };
        if !enabling_now && (file.took_over || file.started) {
            return;
        }
        let available = self.auto_available();
        let enabling = auto::may_setup(enabling_now, self.cast_active());
        if !available && !enabling {
            return;
        }
        let target = self.translation_target();
        {
            let mut auto = self.auto.borrow_mut();
            if auto.lookup.key().is_some_and(|(_, t)| *t != target) {
                auto.resume = None;
            }
        }
        let need = self.auto_need(&target, available);
        let mut source = self.auto.borrow().resume.clone();
        if available {
            let selected = self.subtitle_source();
            let key_changed = {
                let mut auto = self.auto.borrow_mut();
                let changed = auto.lookup.set_key((selected.clone(), target.clone()));
                if changed {
                    auto.request += 1;
                }
                changed
            };
            let _ = key_changed;
            if need.selected_is_text
                && source.is_none()
                && self.controller.state().subtitle_track != self.translated_id()
            {
                source = selected;
                if let Some(src) = source.as_ref()
                    && self.auto.borrow().lookup.needs_check()
                {
                    self.auto_lookup(src.clone(), target);
                    return;
                }
            }
        }
        if (available && self.auto.borrow().lookup.pending()) || (source.is_none() && !enabling) {
            return;
        }
        // The translated track may still be queued on the player thread, absent from the track list.
        let cached =
            self.translate.borrow().target.as_ref() == Some(&target) && self.translation_present();
        let (resume, option_on) = (
            self.auto.borrow().resume.is_some(),
            self.controller.settings().translate_auto,
        );
        let needed = auto::need_with_cache(&need, cached, resume, option_on);
        if !needed && !enabling {
            return;
        }
        self.auto_probe();
        // Nothing starts or is asked before the engine is known: unknown is not unavailable.
        let Some(local) = self.auto.borrow().local else {
            return;
        };
        if enabling {
            if needed && !file.took_over {
                if let Some(source) = source {
                    self.auto_start(target, source);
                }
            } else if !self.auto_ready() {
                self.auto_start(target, SubtitleSource::Setup);
            } else {
                self.auto.borrow_mut().enabling = false;
            }
            return;
        }
        let settings = self.controller.settings();
        let inputs = Inputs {
            needed,
            unavailable: local.unavailable,
            option_on: settings.translate_auto,
            never_ask: settings.translate_never_ask,
            engine_ready: self.auto_ready(),
            dialog_open: self.auto.borrow().asking
                || self.panel_open()
                || self.speech_may_be_asking(),
            running: self.translate_session().is_some(),
            file,
        };
        match auto::decide(&inputs) {
            AutoAction::Nothing => {}
            AutoAction::Ask => {
                self.auto_ask(need.selected_lang.as_deref().unwrap_or_default(), &target)
            }
            AutoAction::Start => {
                if let Some(source) = source {
                    self.auto_start(target, source);
                }
            }
        }
    }
}
