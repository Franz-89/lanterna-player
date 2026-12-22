//! Looking up a translation already made, asking the user and withdrawing the question.

use super::*;

impl Inner {
    /// Looks for a saved translation of the subtitle, off the window thread.
    pub(crate) fn auto_lookup(&self, source: SubtitleSource, target: String) {
        let Some(info) = self.controller.media() else {
            return;
        };
        let (path, duration) = (info.path, info.duration);
        let request = {
            let mut auto = self.auto.borrow_mut();
            auto.request += 1;
            auto.lookup.start();
            auto.request
        };
        let (dirs, events) = {
            let speech = self.speech.borrow();
            (speech.dirs.clone(), Arc::clone(&speech.events))
        };
        let lookup = move |tag: Option<String>| {
            std::thread::spawn(move || {
                let hit = tag.and_then(|tag| {
                    lookup_translation(&dirs.subtitles, Path::new(&path), &target, &tag, duration)
                });
                let complete = hit.as_ref().is_some_and(|(_, complete)| *complete);
                let srt = hit.map(|(srt, _)| srt);
                events.push(SpeechEvent::Translate(TranslateEvent::Cached {
                    request,
                    path,
                    target,
                    srt,
                    complete,
                }));
            });
        };
        match source {
            SubtitleSource::Generated(key) => lookup(Some(key)),
            SubtitleSource::Track(id) => {
                let pending = PendingLookup {
                    events: Arc::clone(&self.speech.borrow().events),
                    request: Some(request),
                };
                self.controller
                    .on_player("find saved subtitle translation", move |player| {
                        lookup(resolve_track_source(player, id).ok().map(|(_, tag)| tag));
                        pending.dispatched();
                    });
            }
            SubtitleSource::Setup => {}
        }
    }

    pub(crate) fn auto_lookup_abandoned(self: &Rc<Self>, request: u64) {
        {
            let mut auto = self.auto.borrow_mut();
            if auto.request != request || !auto.lookup.pending() {
                return;
            }
            auto.lookup.abandon();
        }
        self.auto_check();
    }

    pub(crate) fn auto_cached(
        self: &Rc<Self>,
        request: u64,
        path: String,
        target: String,
        srt: Option<PathBuf>,
        complete: bool,
    ) {
        {
            let auto = self.auto.borrow();
            if auto.request != request || !auto.lookup.pending() {
                return;
            }
        }
        if self.controller.media().is_none_or(|i| i.path != path) {
            self.auto_recheck_source();
            return;
        }
        let (lookup_source, took_over) = {
            let mut auto = self.auto.borrow_mut();
            auto.lookup.finish();
            (
                auto.lookup.key().and_then(|(source, _)| source.clone()),
                auto.file.took_over,
            )
        };
        if !took_over && lookup_source != self.subtitle_source() {
            self.auto.borrow_mut().lookup.recheck();
            self.auto_check();
            return;
        }
        if let Some(srt) = srt {
            let loading = self.s.borrow().loading > 0;
            if auto::retry_cache_hit(
                loading,
                self.translate_session().is_some(),
                target == self.translation_target(),
            ) {
                self.auto_recheck_source();
                return;
            }
            let select = auto::select_cached(
                self.controller.settings().translate_auto,
                self.auto.borrow().file,
            ) && !self.cast_active();
            if select && !complete && auto::needs_translation(&self.auto_need(&target, true)) {
                self.auto.borrow_mut().resume = lookup_source.clone();
            }
            {
                let mut translate = self.translate.borrow_mut();
                translate.target = Some(target);
                translate.original = lookup_source;
            }
            self.translate_show_track(srt, select);
        }
        self.auto_check();
    }

    pub(crate) fn auto_ask(self: &Rc<Self>, source: &str, target: &str) {
        let Some(info) = self.controller.media() else {
            return;
        };
        let name = |code: &str| {
            let language = code.trim().split(['-', '_']).next().unwrap_or(code);
            i18n::language_name(language).map_or_else(|| code.to_uppercase(), str::to_string)
        };
        let text = i18n::text_with(
            Key::TranslateAskText,
            &[("source", &name(source)), ("target", &name(target))],
        );
        let never_label = i18n::text(Key::TranslateAskNever);
        let events = Arc::clone(&self.speech.borrow().events);
        let source_now = self.subtitle_source();
        let stop = {
            let mut auto = self.auto.borrow_mut();
            auto.file.asked = true;
            auto.question_asked(source_now)
        };
        let path = info.path;
        let withdrawn = Arc::clone(&stop);
        confirm::ask_with_check(
            &self.window,
            &text,
            never_label,
            Buttons::Translate,
            stop,
            move |yes, never| {
                events.push(SpeechEvent::Translate(TranslateEvent::AutoAnswer {
                    path,
                    yes,
                    never,
                    withdrawn: withdrawn.load(Ordering::SeqCst),
                }));
            },
        );
    }

    /// The user starts translating the shown subtitles by hand: the question is moot.
    pub(crate) fn auto_manual_start(&self) {
        self.auto.borrow_mut().question_withdrawn(false);
    }

    /// The question is withdrawn when the shown subtitles are no longer the ones it was about.
    pub(crate) fn auto_withdraw_if_changed(&self) {
        let shown = self.subtitle_source();
        let mut auto = self.auto.borrow_mut();
        if auto
            .question
            .as_ref()
            .is_some_and(|(_, asked)| *asked != shown)
        {
            auto.question_withdrawn(true);
        }
    }
}
