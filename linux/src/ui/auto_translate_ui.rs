//! Automatic subtitle translation on the window side: the question offered when the subtitles
//! shown are in another language, the runs started by the option, the original subtitles hidden
//! while a translation is awaited, and the indicator. The decisions are pure functions in
//! `speech/auto.rs`. Same flow as `windows/src/app/auto_translate_ui.rs`; the choice of the local
//! engine is the one seam with the hardware checks (`auto_probe`, `auto_ready`).
//!
//! Replies of threads (cache lookups, the engine check, the answer of the question) are numbered,
//! so a late one cannot act on another file, subtitle or engine.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gtk::glib;
use gtk::prelude::*;
use lanterna_core::{Track, TrackKind};

use super::confirm::{self, Buttons};
use super::settings::ModelsView;
use super::translate_ui::Launch;
use super::translate_ui::{SubtitleSource, resolve_track_source};
use super::{Inner, alive};
use crate::speech::auto::{
    self, AutoAction, CacheLookup, FileState, FollowAction, Inputs, Local, Need,
};
use crate::speech::{
    Events, SpeechEvent, TOutcome, TPhase, TranslateEvent, engine, gpu, logic, models, translate,
};
use crate::strings::{self, Key};
use lanterna_core::Settings;
use lanterna_core::speech::CpuCheck;

/// How often the indicator turns (about 30 frames a second, as on Windows).
const WORKING_INTERVAL: Duration = Duration::from_millis(33);

#[derive(Default)]
pub(super) struct AutoUi {
    file: FileState,
    /// Files the user said No to (until the application closes).
    declined: HashSet<String>,
    asking: bool,
    /// The user opted in and the engine is being set up or the first run is on its way.
    enabling: bool,
    reached_translation: bool,
    /// The original subtitles are hidden until the translation shows.
    waiting: bool,
    /// A queued swap must also respect a choice made before the player executes it.
    took_over: Arc<AtomicBool>,
    session: Option<u64>,
    setup_only: bool,
    covered: Vec<(f64, f64)>,
    /// What the engine check found; `None` until it answers or after something changed.
    local: Option<Local>,
    probing: bool,
    local_request: u64,
    request: u64,
    lookup: CacheLookup<(Option<SubtitleSource>, String)>,
    /// The original source while mpv switches to a partial translation.
    resume: Option<SubtitleSource>,
    /// Counts file loads: a question, a queued request or a source lookup belongs to one of them.
    file_gen: u64,
    /// The file load and subtitle the open question was asked about.
    question: Option<(u64, Option<SubtitleSource>)>,
    /// Closes the open question when set.
    question_stop: Option<Arc<AtomicBool>>,
    /// Counts the starts and ends of an opt-in, so a run can tell whether its opt-in is still current.
    opt_in: u64,
    /// The opt-in the running automatic run was started under, if any.
    run_opt_in: Option<u64>,
    shutting_down: bool,
    /// The timer of the indicator runs.
    working_timer: bool,
    /// The processor check measured under a debug override: it counts for this session only.
    session_check: Option<CpuCheck>,
    /// The hardware is being read.
    hardware_reading: bool,
}

impl AutoUi {
    /// Only a worker's Track event confirms that setup succeeded. A player acknowledgement can
    /// also belong to a cached partial translation.
    pub(super) fn track_produced(&mut self, session: u64, loading: bool) -> bool {
        if self.session != Some(session) {
            return true;
        }
        if self.run_opt_in == Some(self.opt_in) {
            self.enabling = false;
        }
        !loading && auto::select_produced(self.file, self.waiting, self.reached_translation)
    }

    /// The user opted in (the settings switch or the question).
    fn opt_in_begins(&mut self) {
        self.opt_in += 1;
        self.enabling = true;
    }

    /// The opt-in is over, whatever the reason; a run of an earlier one no longer owns it.
    fn opt_in_ends(&mut self) {
        self.opt_in += 1;
        self.enabling = false;
        self.resume = None;
    }

    /// An automatic run starts: it belongs to the opt-in in progress, if there is one.
    fn run_begins(&mut self, session: u64, setup_only: bool) {
        self.session = Some(session);
        self.setup_only = setup_only;
        self.run_opt_in = self.enabling.then_some(self.opt_in);
    }

    /// The automatic run ended. True when the opt-in it was started under is still the one in
    /// progress, the only case in which its outcome may decide about it.
    fn run_ends(&mut self) -> bool {
        let owned = self.run_opt_in.take() == Some(self.opt_in) && self.enabling;
        self.session = None;
        owned
    }

    /// Returns the flag that withdraws the question.
    fn question_asked(&mut self, source: Option<SubtitleSource>) -> Arc<AtomicBool> {
        self.asking = true;
        self.question = Some((self.file_gen, source));
        let stop = Arc::new(AtomicBool::new(false));
        self.question_stop = Some(Arc::clone(&stop));
        stop
    }

    /// The open question no longer applies: its dialog closes within a fraction of a second, and
    /// the answer that follows counts for nothing. `ask_again`: the subtitles it was about are not
    /// the ones shown, so the question may come again for those. Without an open question it does
    /// nothing.
    fn question_withdrawn(&mut self, ask_again: bool) {
        let Some(stop) = &self.question_stop else {
            return;
        };
        stop.store(true, Ordering::SeqCst);
        if ask_again {
            self.file.asked = false;
        }
    }

    /// The answer closes the question; true when it was asked about this file load and subtitle.
    fn question_answered(&mut self, source: Option<SubtitleSource>) -> bool {
        self.asking = false;
        self.question_stop = None;
        self.question.take() == Some((self.file_gen, source))
    }

    /// A new file starts loading: what was asked, queued or being resolved for the old one is stale.
    fn file_load_begins(&mut self) {
        self.question_withdrawn(false);
        self.file_gen += 1;
    }
}

/// A player command may be discarded before it resolves the source: the lookup then reports it.
struct PendingLookup {
    events: Arc<Events>,
    request: Option<u64>,
}

impl PendingLookup {
    fn dispatched(mut self) {
        self.request = None;
    }
}

impl Drop for PendingLookup {
    fn drop(&mut self) {
        if let Some(request) = self.request {
            self.events
                .push(SpeechEvent::Translate(TranslateEvent::LookupAbandoned {
                    request,
                }));
        }
    }
}

impl Inner {
    pub(super) fn auto_took_over(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.auto.borrow().took_over)
    }

    pub(super) fn auto_session(&self, session: u64) -> bool {
        self.auto.borrow().session == Some(session)
    }

    pub(super) fn auto_track_produced(&self, session: u64) -> bool {
        let loading = self.s.borrow().loading > 0;
        self.auto.borrow_mut().track_produced(session, loading)
    }

    /// A file starts loading: what was asked, queued or being resolved for the old one is stale.
    pub(super) fn auto_file_loading(&self) {
        self.auto.borrow_mut().file_load_begins();
    }

    pub(super) fn auto_loaded(self: &Rc<Self>) {
        self.auto_show_subtitles();
        let path = self.controller.media().map(|i| i.path);
        {
            let mut auto = self.auto.borrow_mut();
            auto.took_over = Arc::default();
            auto.file = FileState {
                declined: path.is_some_and(|p| auto.declined.contains(&p)),
                ..FileState::default()
            };
            auto.lookup = CacheLookup::default();
        }
        self.auto_recheck_source();
        self.auto_refresh_engine();
        self.sync_working();
    }

    pub(super) fn auto_recheck_source(&self) {
        let mut auto = self.auto.borrow_mut();
        auto.request += 1;
        auto.lookup.recheck();
        auto.resume = None;
    }

    /// The installed engine or models changed (a download, a deletion): look again.
    pub(super) fn auto_refresh_engine(&self) {
        let mut auto = self.auto.borrow_mut();
        auto.local = None;
        auto.probing = false;
        auto.local_request += 1;
    }

    /// Looks at the hardware, the model the user chose and what is installed, once, off the window
    /// thread: the choice of the local engine from the hardware plugs in here.
    fn auto_probe(&self) {
        let request = {
            let mut auto = self.auto.borrow_mut();
            if auto.local.is_some() || auto.probing {
                return;
            }
            auto.probing = true;
            auto.local_request
        };
        let settings = self.controller.settings();
        let choice = settings.translation_choice;
        let check = self.translation_check(&settings);
        let (events, models_dir) = {
            let speech = self.speech.borrow();
            (Arc::clone(&speech.events), speech.dirs.models.clone())
        };
        std::thread::spawn(move || {
            // Reading the hardware loads the graphics driver: here, not on the window thread.
            let raw = gpu::hardware();
            let hardware = models::apply(&models::DebugOverrides::from_env(), &raw);
            let cap = models::capacity(&hardware, gpu::available_ram(), check.as_ref());
            let plan = translate::local_plan(engine::resolve_llama_here(&models_dir), &models_dir);
            let local = auto::local_state(&cap, choice, &plan, &models_dir);
            events.push(SpeechEvent::Translate(TranslateEvent::Local {
                request,
                local,
            }));
        });
    }

    /// Removes, once, the keys that older versions kept in the keyring for the online translation
    /// services. Off the window thread (the keyring may ask or wait); only a cleanup of the real
    /// schema is remembered, and one that could not reach the keyring is tried again next start.
    pub(super) fn install_credentials_cleanup(&self) {
        if self.controller.settings().credentials_cleaned {
            return;
        }
        let Some(schema) = crate::speech::keyring::schema_to_clean() else {
            return;
        };
        let events = Arc::clone(&self.speech.borrow().events);
        let spawned = std::thread::Builder::new()
            .name("lanterna-cred-cleanup".into())
            .spawn(move || match crate::speech::keyring::clear_all(&schema) {
                Ok(()) => {
                    log::info!("credentials cleanup: the old keys are removed");
                    if crate::speech::keyring::is_real(&schema) {
                        events.push(SpeechEvent::Translate(TranslateEvent::CredentialsCleaned));
                    }
                }
                Err(e) => log::warn!("credentials cleanup failed ({e}); will retry on next start"),
            });
        if let Err(e) = spawned {
            log::warn!("cannot start the credentials cleanup thread: {e}");
        }
    }

    /// The processor check in force: with the calibration-time debug override active a saved
    /// verdict (from real timing) is not consulted, and the one of this session only is.
    pub(super) fn translation_check(&self, settings: &Settings) -> Option<CpuCheck> {
        models::effective_cpu_check(
            &models::DebugOverrides::from_env(),
            settings.translation_cpu_check.as_ref(),
            self.auto.borrow().session_check.as_ref(),
        )
        .cloned()
    }

    /// What the settings show about the graphics card and the processor.
    pub(super) fn models_view(&self) -> ModelsView {
        self.models_view_for(&self.controller.settings())
    }

    pub(super) fn models_view_for(&self, settings: &Settings) -> ModelsView {
        let check = self.translation_check(settings);
        ModelsView::from_hardware(
            models::effective_hardware(),
            gpu::available_ram(),
            check.as_ref(),
        )
        .with_calibrating(self.translate.borrow().calibrating())
    }

    /// Reads the hardware off the window thread when that has not been done; the window hears of it
    /// by an event.
    pub(super) fn hardware_wanted(&self) {
        if gpu::known().is_some() {
            return;
        }
        {
            let mut auto = self.auto.borrow_mut();
            if auto.hardware_reading {
                return;
            }
            auto.hardware_reading = true;
        }
        let events = Arc::clone(&self.speech.borrow().events);
        std::thread::spawn(move || {
            let _ = gpu::hardware();
            events.push(SpeechEvent::Translate(TranslateEvent::Hardware));
        });
    }

    /// The hardware was read: the settings show it, the engine is judged from it, and a start that
    /// waited for it goes on (if the file it was for is still the loaded one).
    pub(super) fn on_hardware(self: &Rc<Self>) {
        self.auto.borrow_mut().hardware_reading = false;
        self.auto_refresh_engine();
        self.refresh_settings_rows();
        if let Some((target, source, how)) = self.translate_take_after_hardware() {
            self.translate_launch(target, source, how);
        }
        self.auto_check();
    }

    /// A processor check ended: a real verdict is saved, one measured under a debug override only
    /// kept for this session. Only the run that is current may bring one.
    pub(super) fn on_calibrated(
        self: &Rc<Self>,
        session: u64,
        check: Option<CpuCheck>,
        persist: bool,
    ) {
        if self.translate_session() != Some(session) {
            return;
        }
        self.translate.borrow_mut().set_calibrating(false);
        match check {
            Some(check) if persist => {
                let mut settings = self.controller.settings();
                settings.translation_cpu_check = Some(check);
                self.controller.update_settings(settings);
            }
            Some(check) => self.auto.borrow_mut().session_check = Some(check),
            None => {}
        }
        self.auto_refresh_engine();
        self.refresh_settings_rows();
    }

    /// The button of the processor check in the settings: measures the processor again.
    pub(super) fn auto_run_processor_check(self: &Rc<Self>) {
        if self.auto.borrow().shutting_down || self.translate_session().is_some() {
            return;
        }
        let target = self.translation_target();
        self.translate_launch(
            target,
            SubtitleSource::Setup,
            Launch {
                announce: false,
                silent: false,
                force_calibration: true,
            },
        );
    }

    pub(super) fn auto_local(self: &Rc<Self>, request: u64, local: Local) {
        {
            let mut auto = self.auto.borrow_mut();
            if request != auto.local_request || !auto.probing {
                return;
            }
            auto.probing = false;
            auto.local = Some(local);
        }
        self.auto_check();
    }

    fn auto_ready(&self) -> bool {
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

    fn auto_need(&self, target: &str, available: bool) -> Need {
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

    fn auto_available(&self) -> bool {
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
    pub(super) fn auto_check(self: &Rc<Self>) {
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

    /// Looks for a saved translation of the subtitle, off the window thread.
    fn auto_lookup(&self, source: SubtitleSource, target: String) {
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
                    translate::check_cache(&dirs, Path::new(&path), &target, &tag, duration)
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

    pub(super) fn auto_lookup_abandoned(self: &Rc<Self>, request: u64) {
        {
            let mut auto = self.auto.borrow_mut();
            if auto.request != request || !auto.lookup.pending() {
                return;
            }
            auto.lookup.abandon();
        }
        self.auto_check();
    }

    pub(super) fn auto_cached(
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
                self.auto.borrow_mut().resume = lookup_source;
            }
            self.translate.borrow_mut().target = Some(target);
            self.translate_show_track(srt, select);
        }
        self.auto_check();
    }

    fn auto_ask(self: &Rc<Self>, source: &str, target: &str) {
        let Some(info) = self.controller.media() else {
            return;
        };
        let name = |code: &str| {
            let language = code.trim().split(['-', '_']).next().unwrap_or(code);
            strings::language_name(language).map_or_else(|| code.to_uppercase(), str::to_string)
        };
        let text = strings::text_with(
            Key::TranslateAskText,
            &[("source", &name(source)), ("target", &name(target))],
        );
        let never_label = strings::text(Key::TranslateAskNever);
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
    pub(super) fn auto_manual_start(&self) {
        self.auto.borrow_mut().question_withdrawn(false);
    }

    /// The question is withdrawn when the shown subtitles are no longer the ones it was about.
    fn auto_withdraw_if_changed(&self) {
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

    pub(super) fn auto_answer(
        self: &Rc<Self>,
        path: String,
        yes: bool,
        never: bool,
        withdrawn: bool,
    ) {
        let source = self.subtitle_source();
        let current = self.auto.borrow_mut().question_answered(source);
        if self.auto.borrow().shutting_down {
            return;
        }
        match auto::answer(yes, never, current, withdrawn) {
            // Not an answer: nothing is declined, enabled or remembered.
            auto::Answer::Withdrawn => self.auto_check(),
            auto::Answer::Enable => self.auto_enable_from_settings(),
            auto::Answer::Stale { never_ask } => {
                if never_ask {
                    self.set_never_ask();
                }
                // What was asked is not what is open now: the question may come again for it.
                if !self.controller.settings().translate_auto {
                    self.auto.borrow_mut().file.asked = false;
                }
                self.auto_check();
            }
            auto::Answer::No {
                decline_file,
                never_ask,
            } => {
                if decline_file {
                    let mut auto = self.auto.borrow_mut();
                    auto.file.declined = true;
                    auto.declined.insert(path);
                }
                if never_ask {
                    self.set_never_ask();
                }
                self.auto_check();
            }
        }
    }

    fn set_never_ask(&self) {
        let mut settings = self.controller.settings();
        settings.translate_never_ask = true;
        self.controller.update_settings(settings);
    }

    pub(super) fn set_translate_auto(self: &Rc<Self>, on: bool) {
        let mut settings = self.controller.settings();
        settings.translate_auto = on;
        self.controller.update_settings(settings);
        self.refresh_settings_rows();
    }

    /// The user turned the option on (the settings switch or the answer Yes).
    pub(super) fn auto_enable_from_settings(self: &Rc<Self>) {
        self.auto.borrow_mut().question_withdrawn(false);
        self.set_translate_auto(true);
        {
            let mut auto = self.auto.borrow_mut();
            auto.opt_in_begins();
            auto.file.asked = true;
        }
        self.auto_check();
    }

    pub(super) fn auto_option_turned_off(&self) {
        self.auto.borrow_mut().opt_in_ends();
    }

    /// An explicit refusal (opt-in): the option goes off and the settings say so.
    fn auto_disable(self: &Rc<Self>) {
        self.auto_option_turned_off();
        self.set_translate_auto(false);
    }

    pub(super) fn auto_follow(&self) -> FollowAction {
        let took_over = self.auto.borrow().file.took_over;
        let action = auto::follow_action(
            self.controller.settings().translate_auto,
            took_over,
            self.auto_ready(),
        );
        if action == FollowAction::Retry {
            self.auto_probe();
        }
        action
    }

    pub(super) fn auto_start(self: &Rc<Self>, target: String, source: SubtitleSource) {
        let setup_only = source == SubtitleSource::Setup;
        let allowed = if setup_only {
            auto::may_setup(self.auto.borrow().enabling, self.cast_active())
        } else {
            self.auto_available()
        };
        if self.s.borrow().loading > 0 || !allowed {
            return;
        }
        // A run that checks the processor first is not silent: a too slow processor is told.
        let calibrates = self.auto.borrow().local.is_some_and(|l| l.calibrates);
        let silent = (!self.auto.borrow().enabling || self.auto_ready()) && !calibrates;
        self.translate_launch(
            target,
            source,
            Launch {
                announce: false,
                silent,
                force_calibration: false,
            },
        );
        let Some(session) = self.translate_session() else {
            self.auto.borrow_mut().enabling = false;
            return;
        };
        let mut auto = self.auto.borrow_mut();
        auto.run_begins(session, setup_only);
        auto.covered.clear();
        if !setup_only {
            auto.file.started = true;
            auto.resume = None;
        }
    }

    pub(super) fn auto_phase(self: &Rc<Self>, session: u64, phase: TPhase) {
        if !self.auto_session(session) {
            return;
        }
        {
            let auto = self.auto.borrow();
            if !auto::begins_feedback(phase, auto.setup_only, auto.reached_translation) {
                return;
            }
        }
        let feedback = {
            let mut auto = self.auto.borrow_mut();
            auto.reached_translation = true;
            auto::feedback_active(auto.reached_translation, auto.file)
        };
        if self.s.borrow().loading == 0 && feedback && !self.translation_present() {
            self.auto.borrow_mut().waiting = true;
            self.set_subtitle_visible(false);
        }
        self.sync_working();
    }

    /// Shows or hides the subtitles of the player, without touching what is saved for the file.
    fn set_subtitle_visible(&self, visible: bool) {
        self.controller
            .on_player("subtitle visibility", move |player| {
                if let Err(e) = player.set_subtitle_visibility(visible) {
                    log::warn!("translate: cannot change the subtitle visibility: {e}");
                }
            });
    }

    pub(super) fn auto_track_added(self: &Rc<Self>, id: Option<i64>) {
        self.auto_withdraw_if_changed();
        if id.is_some() || self.auto.borrow().session.is_none() {
            self.auto_show_subtitles();
        }
    }

    pub(super) fn auto_show_subtitles(&self) {
        if std::mem::take(&mut self.auto.borrow_mut().waiting) {
            self.set_subtitle_visible(true);
        }
    }

    /// The viewer picks a subtitle (menu, key, list): called before the choice is stored.
    pub(super) fn auto_user_chose_subtitle(self: &Rc<Self>) {
        self.auto.borrow_mut().question_withdrawn(true);
        self.auto_user_choice(false);
    }

    pub(super) fn auto_user_choice(self: &Rc<Self>, stopped: bool) {
        let takes = {
            let auto = self.auto.borrow();
            auto::takes_over(auto.file, auto.waiting, auto.session.is_some(), stopped)
        };
        if !takes {
            self.auto_recheck_source();
            return;
        }
        {
            let mut auto = self.auto.borrow_mut();
            auto.file.took_over = true;
            auto.took_over.store(true, Ordering::SeqCst);
            auto.resume = None;
        }
        self.auto_show_subtitles();
        self.sync_working();
    }

    /// The automatic run `session` ended. Returns whether it was a setup-only one.
    pub(super) fn auto_finished(
        self: &Rc<Self>,
        session: u64,
        outcome: TOutcome,
        stopped: bool,
    ) -> bool {
        if !self.auto_session(session) {
            return false;
        }
        let (owns_opt_in, shutting_down) = {
            let mut auto = self.auto.borrow_mut();
            let owned = auto.run_ends();
            auto.reached_translation = false;
            (owned, auto.shutting_down)
        };
        // A short translation can finish before the player acknowledges its first swap.
        if !matches!(outcome, TOutcome::Complete | TOutcome::UpTo) || !self.translation_present() {
            self.auto_show_subtitles();
        }
        // Only the opt-in this run was started under can be decided by its outcome.
        match auto::enable_result(owns_opt_in, outcome, stopped, shutting_down) {
            auto::EnableResult::Disable => self.auto_disable(),
            auto::EnableResult::Pending => {}
            auto::EnableResult::Done if owns_opt_in => self.auto.borrow_mut().enabling = false,
            auto::EnableResult::Done => {}
        }
        // A run of the option already on that found the processor too slow turns the option off, as
        // an opt-in does.
        let option_on = self.controller.settings().translate_auto;
        if !owns_opt_in && auto::too_slow_turns_option_off(outcome, option_on, shutting_down) {
            self.auto_disable();
        }
        if outcome == TOutcome::Complete {
            self.auto_refresh_engine();
        }
        self.sync_working();
        std::mem::take(&mut self.auto.borrow_mut().setup_only)
    }

    pub(super) fn auto_covered(self: &Rc<Self>, session: u64, ranges: Vec<(f64, f64)>) {
        if self.auto_session(session) {
            self.auto.borrow_mut().covered = ranges;
            self.sync_working();
        }
    }

    /// The window is closing: nothing is asked, enabled or started any more.
    pub(super) fn auto_shutdown(&self) {
        let mut auto = self.auto.borrow_mut();
        auto.question_withdrawn(false);
        auto.shutting_down = true;
        auto.opt_in_ends();
    }

    // ------------------------------------------------------------------ indicator

    /// An automatic translation is on and the position is not translated yet.
    fn auto_working(&self) -> bool {
        let auto = self.auto.borrow();
        auto::feedback_active(auto.reached_translation, auto.file)
            && !auto::position_covered(&auto.covered, self.controller.state().position)
    }

    /// Shows or hides "Translating subtitles…" and runs its timer while it is on screen.
    pub(super) fn sync_working(self: &Rc<Self>) {
        let show = {
            let s = self.s.borrow();
            s.wanted && s.loading == 0
        } && !self.is_audio()
            && !crate::window::is_pip()
            && self.auto_working();
        let text = show.then(|| strings::text(Key::TranslateWorking).to_string());
        let (w, h) = (self.layer.width() as f32, self.layer.height() as f32);
        let (changed, visible) = self.layer.with(|m| {
            let changed = m.set_working(text.as_deref());
            (changed, m.working_visible(m.content_width(w), h))
        });
        if changed {
            self.layer.queue_draw();
        }
        let start = {
            let mut auto = self.auto.borrow_mut();
            let start = visible && !auto.working_timer && !auto.shutting_down;
            if start {
                auto.working_timer = true;
            }
            start
        };
        if start {
            let weak = Rc::downgrade(self);
            glib::timeout_add_local(WORKING_INTERVAL, move || {
                let mut flow = glib::ControlFlow::Break;
                alive(&weak, |i| flow = i.on_working_tick());
                flow
            });
        }
    }

    fn on_working_tick(self: &Rc<Self>) -> glib::ControlFlow {
        let (w, h) = (self.layer.width() as f32, self.layer.height() as f32);
        let visible = self.layer.with(|m| {
            m.tick_working();
            m.working_visible(m.content_width(w), h)
        });
        if visible && !self.auto.borrow().shutting_down {
            self.layer.queue_draw();
            glib::ControlFlow::Continue
        } else {
            self.auto.borrow_mut().working_timer = false;
            glib::ControlFlow::Break
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speech::TFail;

    fn track(id: i64) -> Option<SubtitleSource> {
        Some(SubtitleSource::Track(id))
    }

    #[test]
    fn only_the_auto_worker_confirms_setup_with_text() {
        let mut ui = AutoUi::default();
        ui.opt_in_begins();
        ui.run_begins(7, false);
        assert!(ui.track_produced(6, false));
        assert!(ui.enabling);
        assert!(ui.track_produced(7, false));
        assert!(!ui.enabling);
    }

    #[test]
    fn a_run_of_an_older_opt_in_cannot_decide_about_a_newer_one() {
        let mut ui = AutoUi::default();
        ui.opt_in_begins();
        ui.run_begins(1, false);
        // The user turns the option off and on again while the run goes on.
        ui.opt_in_ends();
        ui.opt_in_begins();
        assert!(ui.enabling);
        assert!(
            !ui.run_ends(),
            "its outcome must not roll back the newer opt-in"
        );
        assert!(ui.enabling, "the newer opt-in is untouched");
        assert_eq!(ui.session, None);

        // A run started under the opt-in in progress owns it.
        ui.run_begins(2, false);
        assert!(ui.run_ends());
        // A run started before any opt-in never owns a later one.
        ui.opt_in_ends();
        ui.run_begins(3, false);
        ui.opt_in_begins();
        assert!(!ui.run_ends());
        assert!(ui.enabling);
    }

    #[test]
    fn a_late_track_of_an_older_run_does_not_end_a_newer_opt_in() {
        let mut ui = AutoUi::default();
        ui.opt_in_begins();
        ui.run_begins(1, false);
        ui.opt_in_ends();
        ui.opt_in_begins();
        ui.track_produced(1, false);
        assert!(
            ui.enabling,
            "the Track event of the old run leaves the newer opt-in alone"
        );
        ui.run_begins(2, false);
        ui.track_produced(2, false);
        assert!(!ui.enabling, "the run of this opt-in confirms it");
    }

    #[test]
    fn an_answer_counts_only_for_the_file_load_and_subtitle_it_was_asked_about() {
        let mut ui = AutoUi::default();
        ui.question_asked(track(2));
        assert!(ui.asking);
        assert!(ui.question_answered(track(2)));
        assert!(!ui.asking);

        // The same path opened again is another load.
        ui.question_asked(track(2));
        ui.file_load_begins();
        assert!(!ui.question_answered(track(2)));

        // Another subtitle of the same load is another question.
        ui.question_asked(track(2));
        assert!(!ui.question_answered(track(3)));

        // An answer with no question open is never current.
        assert!(!ui.question_answered(track(3)));
    }

    #[test]
    fn withdrawing_the_open_question_sets_its_flag_and_without_one_does_nothing() {
        let mut ui = AutoUi::default();
        ui.question_withdrawn(true);
        assert!(!ui.file.asked, "nothing open: nothing changes");

        let stop = ui.question_asked(track(2));
        ui.file.asked = true;
        ui.question_withdrawn(false);
        assert!(stop.load(Ordering::SeqCst));
        assert!(
            ui.file.asked,
            "the user decided for this file: it is not asked again"
        );

        let stop = ui.question_asked(track(2));
        assert!(
            !stop.load(Ordering::SeqCst),
            "a new question has its own flag"
        );
        ui.question_withdrawn(true);
        assert!(stop.load(Ordering::SeqCst));
        assert!(
            !ui.file.asked,
            "other subtitles are shown: the question may come again"
        );

        // Once answered there is nothing to withdraw.
        let stop = ui.question_asked(track(2));
        assert!(ui.question_answered(track(2)));
        ui.question_withdrawn(true);
        assert!(!stop.load(Ordering::SeqCst));

        // A file load withdraws the question too.
        let stop = ui.question_asked(track(2));
        ui.file_load_begins();
        assert!(stop.load(Ordering::SeqCst));
    }

    #[test]
    fn discarded_lookup_reports_its_request() {
        let events = Events::new();
        let pending = PendingLookup {
            events: Arc::clone(&events),
            request: Some(42),
        };
        let job = move || pending.dispatched();
        drop(job);
        assert!(matches!(
            events.take().as_slice(),
            [SpeechEvent::Translate(TranslateEvent::LookupAbandoned {
                request: 42
            })]
        ));
        // A lookup that ran says nothing more.
        let pending = PendingLookup {
            events: Arc::clone(&events),
            request: Some(43),
        };
        pending.dispatched();
        assert!(events.take().is_empty());
    }

    #[test]
    fn a_failed_download_is_a_refusal_of_the_opt_in_but_a_failed_engine_is_not() {
        assert_eq!(
            auto::enable_result(true, TOutcome::Failed(TFail::Engine), false, false),
            auto::EnableResult::Done
        );
    }
}
