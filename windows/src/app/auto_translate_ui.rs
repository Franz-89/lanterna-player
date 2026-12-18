//! Automatic subtitle translation. Cache and readiness replies are numbered so a late
//! answer cannot act on a different file, source or service.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use lanterna_core::speech::catalog::CpuCheck;
use lanterna_core::speech::TranslationModel;
use lanterna_core::{Track, TrackKind};
use windows::Win32::Foundation::HWND;

use super::App;
use super::translate_ui::{SubtitleSource, resolve_source};
use crate::dialogs::{self, Buttons};
use crate::engine::{CoreEvent, Events};
use crate::speech::auto::{self, AutoAction, CacheLookup, EnableAction, FileState, Inputs, Need};
use crate::speech::gpu::Hardware;
use crate::speech::logic;
use crate::speech::models;
use crate::speech::{TOutcome, TPhase, TranslateEvent, gpu, translate};
use crate::strings::{self, Key};

/// Tracks installation readiness (`llama-server` + model) for the active translation plan's model.
/// Bound to both generation and model so late replies from an older plan or probe are ignored.
#[derive(Default)]
struct ReadinessState {
    generation: u64,
    /// The model of the effective plan this state is about; none while no plan fits.
    plan: Option<TranslationModel>,
    probing: Option<TranslationModel>,
    known: Option<(TranslationModel, bool)>,
}

impl ReadinessState {
    fn invalidate(&mut self) {
        self.generation += 1;
        self.probing = None;
        self.known = None;
    }

    /// Every change of the effective plan (another model, or none at all) drops what was known and
    /// what is in flight.
    fn sync(&mut self, plan: Option<TranslationModel>) {
        if self.plan != plan {
            self.plan = plan;
            self.invalidate();
        }
    }

    fn begin(&mut self, model: TranslationModel) -> Option<u64> {
        if self.known.is_some_and(|(m, _)| m == model) || self.probing == Some(model) {
            return None;
        }
        self.generation += 1;
        self.plan = Some(model);
        self.probing = Some(model);
        self.known = None;
        Some(self.generation)
    }

    fn accept(&mut self, request: u64, model: TranslationModel, missing: bool) -> bool {
        if request == self.generation && self.probing == Some(model) && self.plan == Some(model) {
            self.probing = None;
            self.known = Some((model, missing));
            true
        } else {
            false
        }
    }

    fn missing_for(&self, model: TranslationModel) -> Option<bool> {
        self.known.and_then(|(m, missing)| (m == model).then_some(missing))
    }
}

#[derive(Default)]
pub(super) struct AutoUi {
    file: FileState,
    declined: HashSet<String>,
    asking: bool,
    enabling: bool,
    reached_translation: bool,
    waiting: bool,
    /// A queued swap must also respect a choice made before the player executes it.
    pub(super) took_over: Arc<AtomicBool>,
    session: Option<u64>,
    setup_only: bool,
    covered: Vec<(f64, f64)>,
    pub(super) hardware: Option<Arc<Hardware>>,
    detecting: bool,
    readiness: ReadinessState,
    request: u64,
    lookup: CacheLookup<(Option<SubtitleSource>, String)>,
    // Preserve the original source while mpv switches to a partial translation.
    resume: Option<SubtitleSource>,
    /// Counts file loads: a question, a queued request or a source lookup belongs to one of them.
    pub(super) file_gen: u64,
    /// The file load and subtitle the open question was asked about.
    question: Option<(u64, Option<SubtitleSource>)>,
    /// Closes the open question when set; the question is on screen until it is answered or this is set.
    question_stop: Option<Arc<AtomicBool>>,
    /// Counts the starts and ends of an opt-in, so that a run can tell whether its opt-in is still the current one.
    opt_in: u64,
    /// The opt-in the running automatic run was started under, if it was started under one.
    run_opt_in: Option<u64>,
    /// The graphics card is known for sure (false: only a provisional CPU fallback so far).
    hardware_definitive: bool,
    /// The provisional hardware was probed again for this opt-in.
    reprobed: bool,
    /// How often this opt-in met a start that found the PC not ready; it looks again once, not forever.
    not_ready: u8,
    /// The processor check of this session when a debug override keeps the saved one out of play.
    pub(super) session_check: Option<CpuCheck>,
}

impl AutoUi {
    /// Only a worker's Track event confirms that setup succeeded. A player
    /// acknowledgement can also belong to a cached partial translation.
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
        self.reprobed = false;
        self.not_ready = 0;
    }

    /// A start of the opt-in found the PC not ready: true when it already did once before.
    fn not_ready_again(&mut self) -> bool {
        self.not_ready = self.not_ready.saturating_add(1);
        self.not_ready > 1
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

    /// The automatic run ended. True when the opt-in it was started under is still the one in progress,
    /// the only case in which its outcome may decide about it.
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

    /// The open question no longer applies: its dialog closes within a fraction of a second, and the answer
    /// that follows counts for nothing. `ask_again`: the subtitles it was about are not the ones shown, so the
    /// question may come again for those. Without an open question it does nothing.
    pub(super) fn question_withdrawn(&mut self, ask_again: bool) {
        let Some(stop) = &self.question_stop else { return };
        stop.store(true, Ordering::SeqCst);
        if ask_again {
            self.file.asked = false;
        }
    }

    /// The answer closes the question; true when it was asked about this file load and this subtitle.
    fn question_answered(&mut self, source: Option<SubtitleSource>) -> bool {
        self.asking = false;
        self.question_stop = None;
        self.question.take() == Some((self.file_gen, source))
    }

    /// A new file starts loading: what was asked, queued or being resolved for the old one is stale.
    pub(super) fn file_load_begins(&mut self) {
        self.question_withdrawn(false);
        self.file_gen += 1;
    }
}

/// A player command may be discarded before it resolves the source.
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
            self.events.push(CoreEvent::Translate(TranslateEvent::LookupAbandoned { request }));
        }
    }
}

impl App {
    pub(super) fn auto_loaded(&mut self) {
        self.auto.file_load_begins();
        self.auto_show_subtitles();
        self.auto.took_over = Arc::default();
        self.auto.file = FileState {
            declined: self.info.as_ref().is_some_and(|i| self.auto.declined.contains(&i.path)),
            ..FileState::default()
        };
        self.auto.lookup = CacheLookup::default();
        self.auto_recheck_source();
        self.auto_refresh_engine();
    }

    pub(super) fn auto_recheck_source(&mut self) {
        self.auto.request += 1;
        self.auto.lookup.recheck();
        self.auto.resume = None;
    }

    pub(super) fn auto_refresh_engine(&mut self) {
        self.auto.readiness.invalidate();
    }

    pub(super) fn auto_downloaded(&mut self) {
        self.auto_refresh_engine();
        self.auto_probe();
    }

    /// Starts a single background hardware probe (applying debug overrides in debug builds).
    pub(super) fn hardware_probe(&mut self) {
        if self.auto.hardware.is_some() || self.auto.detecting {
            return;
        }
        self.auto.detecting = true;
        let events = Arc::clone(&self.events);
        std::thread::spawn(move || {
            // A retryable Vulkan enumeration is tried again here, off the window thread, before the
            // window is told that the card is not known.
            let (raw, definitive) = gpu::probe_until_definitive(6, std::time::Duration::from_millis(1500), gpu::hardware_status);
            let hw = models::apply(&models::DebugOverrides::from_env(), &raw);
            events.push(CoreEvent::Translate(TranslateEvent::Hardware { hardware: Arc::new(hw), definitive }));
        });
    }

    /// The processor check in force: with the calibration-time debug override active the saved one is
    /// not consulted and the one of this session (never saved) is.
    pub(super) fn translation_cpu_check(&self) -> Option<&CpuCheck> {
        models::effective_cpu_check(&models::DebugOverrides::from_env(), self.settings.translation_cpu_check.as_ref(), self.auto.session_check.as_ref())
    }

    fn translation_capacity(&self) -> Option<models::Capacity> {
        let hw = self.auto.hardware.as_ref()?;
        Some(models::capacity(hw, gpu::available_ram(), self.translation_cpu_check()))
    }

    fn translation_plan(&self) -> Option<models::Plan> {
        let cap = self.translation_capacity()?;
        models::choose(self.settings.translation_choice, &cap)
    }

    /// The plan in force now; a change of it (to another model or to none) drops the cached readiness.
    fn auto_plan(&mut self) -> Option<models::Plan> {
        let plan = self.translation_plan();
        self.auto.readiness.sync(plan.map(|p| p.model));
        plan
    }

    fn auto_probe(&mut self) {
        self.hardware_probe();
        let Some(plan) = self.auto_plan() else {
            return;
        };
        let Some(request) = self.auto.readiness.begin(plan.model) else {
            return;
        };
        let (events, models_dir, model) = (Arc::clone(&self.events), self.speech.dirs.models.clone(), plan.model);
        std::thread::spawn(move || {
            let missing = !logic::missing_translation_components(&models_dir, model).is_empty();
            events.push(CoreEvent::Translate(TranslateEvent::Readiness { request, model, missing }));
        });
    }

    pub(super) fn auto_hardware(&mut self, hw: Arc<Hardware>, definitive: bool) {
        self.auto.hardware = Some(hw);
        self.auto.hardware_definitive = definitive;
        self.auto.detecting = false;
    }

    pub(super) fn auto_readiness(&mut self, request: u64, model: TranslationModel, missing: bool) {
        // The reply is accepted only for the plan in force now.
        self.auto_plan();
        if self.auto.readiness.accept(request, model, missing) {
            self.auto_check();
        }
    }

    fn auto_ready(&self) -> bool {
        let Some(cap) = self.translation_capacity() else {
            return false;
        };
        let plan = models::choose(self.settings.translation_choice, &cap);
        let missing = plan.and_then(|p| self.auto.readiness.missing_for(p.model)).unwrap_or(true);
        auto::engine_ready(plan, missing, cap.cpu)
    }

    fn subtitle_language(&self, track: &Track) -> Option<String> {
        if Some(track.id) == self.speech_track_id() {
            self.speech_language()
        } else if Some(track.id) == self.translated_id() {
            self.translate.target.clone()
        } else {
            track.lang.clone()
        }
    }

    fn auto_need(&self, target: &str, available: bool) -> Need {
        let selected = self.selected_subtitle();
        Need {
            selected_lang: selected.and_then(|t| self.subtitle_language(t)),
            selected_is_text: selected.is_some_and(|t| !logic::is_image_codec(t.codec.as_deref())),
            other_langs: self.info.iter().flat_map(|i| &i.tracks)
                .filter(|t| t.kind == TrackKind::Subtitle && Some(t.id) != self.st.subtitle_track)
                .map(|t| self.subtitle_language(t)).collect(),
            target: target.to_string(),
            available,
        }
    }

    fn auto_available(&self) -> bool {
        auto::available(self.has_media, self.cast_active(), self.info.as_ref().map(|i| i.path.as_str()), self.st.path.as_deref())
    }

    pub(super) fn auto_check(&mut self) {
        if self.shutting_down || self.loading || self.opts.measure || self.translate_session().is_some() {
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
            if need.selected_is_text && source.is_none() && self.st.subtitle_track != self.translated_id() {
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
        let needed = auto::need_with_cache(&need, cached, self.auto.resume.is_some(), self.settings.translate_auto);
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
                    match auto::unavailable_action(self.auto.hardware_definitive, self.auto.reprobed, why) {
                        auto::UnavailableAction::Reprobe => {
                            self.auto.reprobed = true;
                            self.auto.hardware = None;
                            self.hardware_probe();
                            return;
                        }
                        auto::UnavailableAction::Keep => self.auto_option_turned_off(),
                        auto::UnavailableAction::Disable => self.auto_disable(),
                    }
                    let (owner, text) = (self.hwnd.0 as isize, translate::unavailable_reason_text(why));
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
            AutoAction::Ask => self.auto_ask(need.selected_lang.as_deref().unwrap_or_default(), &target),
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
        let (request, dirs, events) = (self.auto.request, self.speech.dirs.clone(), Arc::clone(&self.events));
        let lookup = move |tag: Option<String>| {
            std::thread::spawn(move || {
                let hit = tag.and_then(|tag| translate::check_cache(&dirs, Path::new(&path), &target, &tag, duration));
                let complete = hit.as_ref().is_some_and(|(_, complete)| *complete);
                let srt = hit.map(|(srt, _)| srt);
                events.push(CoreEvent::Translate(TranslateEvent::Cached { request, path, target, srt, complete }));
            });
        };
        match source {
            SubtitleSource::Generated(key) => lookup(Some(key)),
            SubtitleSource::Track(id) => {
                let pending = PendingLookup { events: Arc::clone(&self.events), request: Some(request) };
                self.engine.run("find saved subtitle translation", move |p| {
                    lookup(resolve_source(p, id).ok().map(|(_, tag)| tag));
                    pending.dispatched();
                    Ok(())
                });
            }
            SubtitleSource::Setup => unreachable!(),
        }
    }

    pub(super) fn auto_lookup_abandoned(&mut self, request: u64) {
        if self.auto.request == request && self.auto.lookup.pending() {
            self.auto.lookup.abandon();
            self.auto_check();
        }
    }

    pub(super) fn auto_cached(&mut self, request: u64, path: String, target: String, srt: Option<PathBuf>, complete: bool) {
        if self.auto.request != request || !self.auto.lookup.pending() {
            return;
        }
        if self.info.as_ref().is_none_or(|i| i.path != path) {
            self.auto_recheck_source();
            return;
        }
        self.auto.lookup.finish();
        let lookup_source = self.auto.lookup.key().and_then(|(source, _)| source.clone());
        if !self.auto.file.took_over && lookup_source != self.subtitle_source() {
            self.auto.lookup.recheck();
            self.auto_check();
            return;
        }
        if let Some(srt) = srt {
            if auto::retry_cache_hit(self.loading, self.translate_session().is_some(), target == self.translation_target()) {
                self.auto_recheck_source();
                return;
            }
            let select = auto::select_cached(self.settings.translate_auto, self.auto.file) && !self.cast_active();
            if select && !complete && auto::needs_translation(&self.auto_need(&target, true)) {
                self.auto.resume = lookup_source;
            }
            self.translate.target = Some(target);
            self.translate_show_track(srt, select);
        }
        self.auto_check();
    }

    fn auto_ask(&mut self, source: &str, target: &str) {
        let Some(info) = &self.info else { return };
        let name = |code: &str| {
            let language = code.trim().split(['-', '_']).next().unwrap_or(code);
            strings::language_name(language).map_or_else(|| code.to_uppercase(), str::to_string)
        };
        let text = strings::text_with(Key::TranslateAskText, &[("source", &name(source)), ("target", &name(target))]);
        let never_label = strings::text(Key::TranslateAskNever);
        let (path, events, owner) = (info.path.clone(), Arc::clone(&self.events), self.hwnd.0 as isize);
        self.auto.file.asked = true;
        let source = self.subtitle_source();
        let stop = self.auto.question_asked(source);
        std::thread::spawn(move || {
            let (yes, never) = dialogs::ask_with_check(HWND(owner as *mut _), &text, Buttons::Translate, never_label, Some(&stop));
            let withdrawn = stop.load(Ordering::SeqCst);
            events.push(CoreEvent::Translate(TranslateEvent::AutoAnswer { path, yes, never, withdrawn }));
        });
    }

    /// The user starts translating the shown subtitles by hand: the question is moot, and not asked again for this file.
    pub(super) fn auto_manual_start(&mut self) {
        self.auto.question_withdrawn(false);
    }

    /// The question is withdrawn when the shown subtitles are no longer the ones it was about.
    fn auto_withdraw_if_changed(&mut self) {
        if self.auto.question.as_ref().is_some_and(|(_, asked)| *asked != self.subtitle_source()) {
            self.auto.question_withdrawn(true);
        }
    }

    pub(super) fn auto_answer(&mut self, path: String, yes: bool, never: bool, withdrawn: bool) {
        let source = self.subtitle_source();
        let current = self.auto.question_answered(source);
        if self.shutting_down {
            return;
        }
        match auto::answer(yes, never, current, withdrawn) {
            // Not an answer: nothing is declined, enabled or remembered; what is shown now may be asked about.
            auto::Answer::Withdrawn => self.auto_check(),
            auto::Answer::Enable => self.auto_enable_from_settings(),
            auto::Answer::Stale { never_ask } => {
                if never_ask {
                    self.settings.translate_never_ask = true;
                    self.commit_settings(false);
                }
                // What was asked is not what is open now: the question may come again for it.
                if !self.settings.translate_auto {
                    self.auto.file.asked = false;
                }
                self.auto_check();
            }
            auto::Answer::No { decline_file, never_ask } => {
                if decline_file {
                    self.auto.file.declined = true;
                    self.auto.declined.insert(path);
                }
                if never_ask {
                    self.settings.translate_never_ask = true;
                    self.commit_settings(false);
                }
                self.auto_check();
            }
        }
    }

    pub(super) fn auto_enable_from_settings(&mut self) {
        self.auto.question_withdrawn(false);
        self.settings.translate_auto = true;
        self.commit_settings(true);
        self.auto.opt_in_begins();
        self.auto.file.asked = true;
        self.auto_check();
    }

    pub(super) fn auto_option_turned_off(&mut self) {
        self.auto.opt_in_ends();
    }

    /// An explicit failure (opt-in or a run that calibrated first): the option goes off and the settings
    /// say so. Debug overrides never persist a verdict, but they do not keep the option on.
    fn auto_disable(&mut self) {
        self.auto_option_turned_off();
        self.settings.translate_auto = false;
        self.commit_settings(true);
    }

    pub(super) fn auto_follow(&mut self) -> auto::FollowAction {
        let action = auto::follow_action(self.settings.translate_auto, self.auto.file.took_over, self.auto_ready());
        if action == auto::FollowAction::Retry {
            self.auto_probe();
        }
        action
    }

    pub(super) fn auto_start(&mut self, target: String, source: SubtitleSource) {
        let setup_only = source == SubtitleSource::Setup;
        let allowed = if setup_only { auto::may_setup(self.auto.enabling, self.cast_active()) } else { self.auto_available() };
        if self.loading || !allowed {
            return;
        }
        // A run that calibrates first is not silent: a too slow processor is told to the user.
        let calibrates = self.translation_capacity().is_some_and(|cap| auto::calibrates_first(models::choose(self.settings.translation_choice, &cap), cap.cpu));
        self.translate_begin(target, source, (!self.auto.enabling || self.auto_ready()) && !calibrates, false, false);
        let Some(session) = self.translate_session() else {
            self.auto.enabling = false;
            return;
        };
        self.auto.run_begins(session, setup_only);
        self.auto.covered.clear();
        if !setup_only {
            self.auto.file.started = true;
            self.auto.resume = None;
        }
    }

    pub(super) fn auto_phase(&mut self, session: u64, phase: TPhase) {
        if !self.auto_session(session) || !auto::begins_feedback(phase, self.auto.setup_only, self.auto.reached_translation) {
            return;
        }
        self.auto.reached_translation = true;
        if !self.loading && auto::feedback_active(self.auto.reached_translation, self.auto.file) && !self.translation_present() {
            self.auto.waiting = true;
            self.engine.run("hide subtitles while translating", |p| p.set_subtitle_visibility(false));
        }
    }

    pub(super) fn auto_session(&self, session: u64) -> bool {
        self.auto.session == Some(session)
    }

    pub(super) fn auto_track_added(&mut self, id: Option<i64>) {
        self.auto_withdraw_if_changed();
        if id.is_some() || self.auto.session.is_none() {
            self.auto_show_subtitles();
        }
    }

    pub(super) fn auto_show_subtitles(&mut self) {
        if std::mem::take(&mut self.auto.waiting) {
            self.engine.run("show subtitles", |p| p.set_subtitle_visibility(true));
        }
    }

    pub(super) fn auto_user_chose_subtitle(&mut self) {
        // Called before the choice is stored, so the shown subtitles cannot be compared yet.
        self.auto.question_withdrawn(true);
        self.auto_user_choice(false);
    }

    pub(super) fn auto_user_choice(&mut self, stopped: bool) {
        if !auto::takes_over(self.auto.file, self.auto.waiting, self.auto.session.is_some(), stopped) {
            self.auto_recheck_source();
            return;
        }
        self.auto.file.took_over = true;
        self.auto.took_over.store(true, Ordering::SeqCst);
        self.auto.resume = None;
        self.auto_show_subtitles();
    }

    pub(super) fn auto_finished(&mut self, session: u64, outcome: TOutcome, stopped: bool) -> bool {
        if !self.auto_session(session) {
            return false;
        }
        let owns_opt_in = self.auto.run_ends();
        self.auto.reached_translation = false;
        // A short translation can finish before the player acknowledges its first swap.
        if !matches!(outcome, TOutcome::Complete | TOutcome::UpTo) || !self.translation_present() {
            self.auto_show_subtitles();
        }
        // Only the opt-in this run was started under can be decided by its outcome: one that was turned
        // off and on again meanwhile is a new one.
        match auto::enable_result(owns_opt_in, outcome, stopped, self.shutting_down) {
            auto::EnableResult::Disable => self.auto_disable(),
            auto::EnableResult::Pending if outcome == TOutcome::NotReady && self.auto.not_ready_again() => self.auto.enabling = false,
            auto::EnableResult::Pending => {}
            // A run of the option already on that found the processor too slow turns the option off, as an opt-in does.
            auto::EnableResult::Done if auto::too_slow_turns_option_off(outcome, self.settings.translate_auto, self.shutting_down) => self.auto_disable(),
            auto::EnableResult::Done if owns_opt_in => self.auto.enabling = false,
            auto::EnableResult::Done => {}
        }
        if (outcome == TOutcome::Complete && !self.auto_ready()) || outcome == TOutcome::NotReady {
            self.auto_downloaded();
        } else if outcome == TOutcome::TooSlow {
            self.auto_refresh_engine();
        }
        std::mem::take(&mut self.auto.setup_only)
    }

    pub(super) fn auto_covered(&mut self, session: u64, ranges: Vec<(f64, f64)>) {
        if self.auto_session(session) {
            self.auto.covered = ranges;
        }
    }

    pub(super) fn auto_working(&self) -> bool {
        auto::feedback_active(self.auto.reached_translation, self.auto.file) && !auto::position_covered(&self.auto.covered, self.st.position)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn discarded_lookup_reports_its_request() {
        let events = Events::new();
        let pending = PendingLookup { events: Arc::clone(&events), request: Some(42) };
        let job = move || pending.dispatched();
        drop(job);
        assert!(matches!(events.drain().as_slice(), [CoreEvent::Translate(TranslateEvent::LookupAbandoned { request: 42 })]));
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
        assert!(!ui.run_ends(), "its outcome must not roll back the newer opt-in");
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
        assert!(ui.enabling, "the Track event of the old run leaves the newer opt-in alone");
        ui.run_begins(2, false);
        ui.track_produced(2, false);
        assert!(!ui.enabling, "the run of this opt-in confirms it");
    }

    #[test]
    fn an_opt_in_looks_again_after_a_start_that_was_not_ready_but_only_once() {
        let mut ui = AutoUi::default();
        ui.opt_in_begins();
        assert!(!ui.not_ready_again());
        assert!(ui.not_ready_again());
        ui.opt_in_begins();
        assert!(!ui.not_ready_again(), "a new opt-in starts afresh");
    }

    #[test]
    fn an_answer_counts_only_for_the_file_load_and_subtitle_it_was_asked_about() {
        let track = |id| Some(SubtitleSource::Track(id));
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
        let track = |id| Some(SubtitleSource::Track(id));
        let mut ui = AutoUi::default();
        ui.question_withdrawn(true);
        assert!(!ui.file.asked, "nothing open: nothing changes");

        let stop = ui.question_asked(track(2));
        ui.file.asked = true;
        ui.question_withdrawn(false);
        assert!(stop.load(Ordering::SeqCst));
        assert!(ui.file.asked, "the user decided for this file: it is not asked again");

        let stop = ui.question_asked(track(2));
        assert!(!stop.load(Ordering::SeqCst), "a new question has its own flag");
        ui.question_withdrawn(true);
        assert!(stop.load(Ordering::SeqCst));
        assert!(!ui.file.asked, "other subtitles are shown: the question may come again");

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
    fn readiness_is_dropped_when_the_plan_changes_or_disappears() {
        let mut r = ReadinessState::default();
        let req = r.begin(TranslationModel::Light).expect("probe starts");
        // The plan disappears while the probe is in flight: its reply must not be accepted afterwards.
        r.sync(None);
        assert!(!r.accept(req, TranslationModel::Light, false));
        assert_eq!(r.missing_for(TranslationModel::Light), None);

        // The same plan coming back is a new plan: what was known before is not trusted.
        let req = r.begin(TranslationModel::Light).expect("a new probe starts");
        assert!(r.accept(req, TranslationModel::Light, false));
        assert_eq!(r.missing_for(TranslationModel::Light), Some(false));
        r.sync(Some(TranslationModel::Light));
        assert_eq!(r.missing_for(TranslationModel::Light), Some(false), "same plan, same knowledge");
        r.sync(None);
        assert_eq!(r.missing_for(TranslationModel::Light), None);
        r.sync(Some(TranslationModel::Light));
        assert_eq!(r.missing_for(TranslationModel::Light), None);
    }

    #[test]
    fn readiness_of_another_model_is_ignored() {
        let mut r = ReadinessState::default();
        let req1 = r.begin(TranslationModel::Light).expect("first probe starts");
        assert_eq!(r.begin(TranslationModel::Light), None, "duplicate in-flight probe is suppressed");

        // Reply for the wrong model with the same request number is ignored.
        assert!(!r.accept(req1, TranslationModel::Accurate, false));
        assert_eq!(r.missing_for(TranslationModel::Light), None);
        assert_eq!(r.missing_for(TranslationModel::Accurate), None);

        // Switching the effective plan to Accurate starts a new generation; late Light reply is ignored.
        let req2 = r.begin(TranslationModel::Accurate).expect("plan change starts a fresh probe");
        assert_ne!(req1, req2);
        assert!(!r.accept(req1, TranslationModel::Light, false));
        assert!(!r.accept(req2, TranslationModel::Light, false));

        // Matching request and model is accepted and only answers for that model.
        assert!(r.accept(req2, TranslationModel::Accurate, false));
        assert_eq!(r.missing_for(TranslationModel::Accurate), Some(false));
        assert_eq!(r.missing_for(TranslationModel::Light), None);

        // Invalidation drops known readiness and rejects stale replies.
        r.invalidate();
        assert_eq!(r.missing_for(TranslationModel::Accurate), None);
        assert!(!r.accept(req2, TranslationModel::Accurate, true));
    }
}
