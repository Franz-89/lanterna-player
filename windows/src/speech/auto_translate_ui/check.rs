//! Automatic translation: deciding whether a file needs a translation and looking for a cached one.

use crate::app::App;
use crate::dialogs::{self, Buttons};
use crate::speech::auto::{self, AutoAction, EnableAction, Inputs};
use crate::speech::auto_translate_ui::PendingLookup;
use crate::speech::translate_ui::{SubtitleSource, resolve_source};
use crate::speech::{SpeechEvent, TranslateEvent, models, translate};
use crate::video::engine::CoreEvent;
use lanterna_core::speech::TranslationModel;
use lanterna_core::speech::cache::lookup_translation;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use windows::Win32::Foundation::HWND;

impl App {
    pub(crate) fn auto_check(&mut self) {
        if self.shutting_down
            || self.loading
            || self.opts.measure
            || self.translate_session().is_some()
        {
            return;
        }
        // mpv can publish the new sid before TrackAdded identifies it as generated.
        if self.speech_adding_track() {
            return;
        }
        if !self.auto.enabling && (self.auto.file.took_over || self.auto.file.started) {
            return;
        }
        let available = self.auto_available();
        let enabling = auto::may_setup(self.auto.enabling, self.cast_active());
        if !available && !enabling {
            return;
        }
        let target = self.translation_target();
        if self.auto.lookup.key().is_some_and(|(_, t)| *t != target) {
            self.auto.resume = None;
        }
        let need = self.auto_need(&target, available);
        let mut source = self.auto.resume.clone();
        if available {
            let selected = self.subtitle_source();
            if self.auto.lookup.set_key((selected.clone(), target.clone())) {
                self.auto.request += 1;
            }
            if need.selected_is_text
                && source.is_none()
                && self.st.subtitle_track != self.translated_id()
            {
                source = selected;
                if let Some(src) = source.as_ref()
                    && self.auto.lookup.needs_check()
                {
                    self.auto_lookup(src.clone(), target);
                    return;
                }
            }
        }
        if (available && self.auto.lookup.pending()) || (source.is_none() && !enabling) {
            return;
        }
        // The translated track may still be queued on the player thread, absent from info.tracks.
        let cached = self.translate.target.as_ref() == Some(&target) && self.translation_present();
        let needed = auto::need_with_cache(
            &need,
            cached,
            self.auto.resume.is_some(),
            self.settings.translate_auto,
        );
        if !needed && !enabling {
            return;
        }
        self.auto_probe();
        let hardware_known = self.auto.hardware.is_some();
        let cap = self.translation_capacity();
        let plan = cap.and_then(|c| models::choose(self.settings.translation_choice, &c));
        self.auto.readiness.sync(plan.map(|p| p.model));
        if enabling {
            match auto::enable_action(hardware_known, plan) {
                EnableAction::Wait => return,
                EnableAction::Unavailable => {
                    let why = cap
                        .and_then(|c| models::availability(TranslationModel::Light, &c).err())
                        .unwrap_or(models::Why::TooSlow);
                    match auto::unavailable_action(
                        self.auto.hardware_definitive,
                        self.auto.reprobed,
                        why,
                    ) {
                        auto::UnavailableAction::Reprobe => {
                            self.auto.reprobed = true;
                            self.auto.hardware = None;
                            self.hardware_probe();
                            return;
                        }
                        auto::UnavailableAction::Keep => self.auto_option_turned_off(),
                        auto::UnavailableAction::Disable => self.auto_disable(),
                    }
                    let (owner, text) = (
                        self.hwnd.0 as isize,
                        translate::unavailable_reason_text(why),
                    );
                    std::thread::spawn(move || {
                        dialogs::ask(HWND(owner as *mut _), &text, Buttons::OkCancel);
                    });
                    return;
                }
                EnableAction::Start => {
                    let Some(plan) = plan else { return };
                    if self.auto.readiness.missing_for(plan.model).is_none() {
                        return;
                    }
                    if needed && !self.auto.file.took_over {
                        if let Some(source) = source {
                            self.auto_start(target, source);
                        }
                    } else if !self.auto_ready() {
                        self.auto_start(target, SubtitleSource::Setup);
                    } else {
                        self.auto.enabling = false;
                    }
                    return;
                }
            }
        }
        // Automatic offers and runs wait until hardware is probed; never treat unknown as unavailable.
        if !hardware_known {
            return;
        }
        let inputs = Inputs {
            needed,
            unavailable: plan.is_none(),
            option_on: self.settings.translate_auto,
            never_ask: self.settings.translate_never_ask,
            engine_ready: self.auto_ready(),
            dialog_open: self.auto.asking || self.settings_open || self.speech_may_be_asking(),
            running: self.translate_session().is_some(),
            file: self.auto.file,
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

    fn auto_lookup(&mut self, source: SubtitleSource, target: String) {
        let Some(info) = &self.info else { return };
        let (path, duration) = (info.path.clone(), info.duration);
        self.auto.request += 1;
        self.auto.lookup.start();
        let (request, dirs, events) = (
            self.auto.request,
            self.speech.dirs.clone(),
            Arc::clone(&self.events),
        );
        let lookup = move |tag: Option<String>| {
            std::thread::spawn(move || {
                let hit = tag.and_then(|tag| {
                    lookup_translation(&dirs.subtitles, Path::new(&path), &target, &tag, duration)
                });
                let complete = hit.as_ref().is_some_and(|(_, complete)| *complete);
                let srt = hit.map(|(srt, _)| srt);
                events.push(CoreEvent::Speech(SpeechEvent::Translate(
                    TranslateEvent::Cached {
                        request,
                        path,
                        target,
                        srt,
                        complete,
                    },
                )));
            });
        };
        match source {
            SubtitleSource::Generated(key) => lookup(Some(key)),
            SubtitleSource::Track(id) => {
                let pending = PendingLookup {
                    events: Arc::clone(&self.events),
                    request: Some(request),
                };
                self.engine
                    .run("find saved subtitle translation", move |p| {
                        lookup(resolve_source(p, id).ok().map(|(_, tag)| tag));
                        pending.dispatched();
                        Ok(())
                    });
            }
            SubtitleSource::Setup => unreachable!(),
        }
    }

    pub(crate) fn auto_lookup_abandoned(&mut self, request: u64) {
        if self.auto.request == request && self.auto.lookup.pending() {
            self.auto.lookup.abandon();
            self.auto_check();
        }
    }

    pub(crate) fn auto_cached(
        &mut self,
        request: u64,
        path: String,
        target: String,
        srt: Option<PathBuf>,
        complete: bool,
    ) {
        if self.auto.request != request || !self.auto.lookup.pending() {
            return;
        }
        if self.info.as_ref().is_none_or(|i| i.path != path) {
            self.auto_recheck_source();
            return;
        }
        self.auto.lookup.finish();
        let lookup_source = self
            .auto
            .lookup
            .key()
            .and_then(|(source, _)| source.clone());
        if !self.auto.file.took_over && lookup_source != self.subtitle_source() {
            self.auto.lookup.recheck();
            self.auto_check();
            return;
        }
        if let Some(srt) = srt {
            if auto::retry_cache_hit(
                self.loading,
                self.translate_session().is_some(),
                target == self.translation_target(),
            ) {
                self.auto_recheck_source();
                return;
            }
            let select = auto::select_cached(self.settings.translate_auto, self.auto.file)
                && !self.cast_active();
            if select && !complete && auto::needs_translation(&self.auto_need(&target, true)) {
                self.auto.resume = lookup_source.clone();
            }
            self.translate.target = Some(target);
            self.translate.original = lookup_source;
            self.translate_show_track(srt, select);
        }
        self.auto_check();
    }
}
