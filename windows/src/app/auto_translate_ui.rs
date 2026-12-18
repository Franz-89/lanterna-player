//! Automatic subtitle translation. Cache and readiness replies are numbered so a late
//! answer cannot act on a different file, source or service.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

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
    probing: Option<TranslationModel>,
    known: Option<(TranslationModel, bool)>,
}

impl ReadinessState {
    fn invalidate(&mut self) {
        self.generation += 1;
        self.probing = None;
        self.known = None;
    }

    fn begin(&mut self, model: TranslationModel) -> Option<u64> {
        if self.known.is_some_and(|(m, _)| m == model) || self.probing == Some(model) {
            return None;
        }
        self.generation += 1;
        self.probing = Some(model);
        self.known = None;
        Some(self.generation)
    }

    fn accept(&mut self, request: u64, model: TranslationModel, missing: bool) -> bool {
        if request == self.generation && self.probing == Some(model) {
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
}

impl AutoUi {
    /// Only a worker's Track event confirms that setup succeeded. A player
    /// acknowledgement can also belong to a cached partial translation.
    pub(super) fn track_produced(&mut self, session: u64, loading: bool) -> bool {
        if self.session != Some(session) {
            return true;
        }
        self.enabling = false;
        !loading && auto::select_produced(self.file, self.waiting, self.reached_translation)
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
            let raw = gpu::hardware();
            let hw = models::apply(&models::DebugOverrides::from_env(), &raw);
            events.push(CoreEvent::Translate(TranslateEvent::Hardware(Arc::new(hw))));
        });
    }

    fn translation_capacity(&self) -> Option<models::Capacity> {
        let hw = self.auto.hardware.as_ref()?;
        Some(models::capacity(hw, gpu::available_ram(), self.settings.translation_cpu_check.as_ref()))
    }

    fn translation_plan(&self) -> Option<models::Plan> {
        let cap = self.translation_capacity()?;
        models::choose(self.settings.translation_choice, &cap)
    }

    fn auto_probe(&mut self) {
        self.hardware_probe();
        let Some(plan) = self.translation_plan() else {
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

    pub(super) fn auto_hardware(&mut self, hw: Arc<Hardware>) {
        self.auto.hardware = Some(hw);
        self.auto.detecting = false;
    }

    pub(super) fn auto_readiness(&mut self, request: u64, model: TranslationModel, missing: bool) {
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
        if enabling {
            match auto::enable_action(hardware_known, plan) {
                EnableAction::Wait => return,
                EnableAction::Unavailable => {
                    let why = cap
                        .and_then(|c| models::availability(TranslationModel::Light, &c).err())
                        .unwrap_or(models::Why::TooSlow);
                    self.auto_disable();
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
        self.auto.asking = true;
        std::thread::spawn(move || {
            let (yes, never) = dialogs::ask_with_check(HWND(owner as *mut _), &text, Buttons::Translate, never_label);
            events.push(CoreEvent::Translate(TranslateEvent::AutoAnswer { path, yes, never }));
        });
    }

    pub(super) fn auto_answer(&mut self, path: String, yes: bool, never: bool) {
        self.auto.asking = false;
        if self.shutting_down {
            return;
        }
        let same_path = self.info.as_ref().is_some_and(|i| i.path == path);
        match auto::answer(yes, never, same_path) {
            auto::Answer::Enable => self.auto_enable_from_settings(),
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
        self.settings.translate_auto = true;
        self.commit_settings(true);
        self.auto.enabling = true;
        self.auto.file.asked = true;
        self.auto_check();
    }

    pub(super) fn auto_option_turned_off(&mut self) {
        self.auto.enabling = false;
        self.auto.resume = None;
    }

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
        self.translate_begin(target, source, !self.auto.enabling || self.auto_ready(), false, false);
        let Some(session) = self.translate_session() else {
            self.auto.enabling = false;
            return;
        };
        self.auto.session = Some(session);
        self.auto.setup_only = setup_only;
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
        self.auto.session = None;
        self.auto.reached_translation = false;
        // A short translation can finish before the player acknowledges its first swap.
        if !matches!(outcome, TOutcome::Complete | TOutcome::UpTo) || !self.translation_present() {
            self.auto_show_subtitles();
        }
        match auto::enable_result(self.auto.enabling, outcome, stopped, self.shutting_down) {
            auto::EnableResult::Disable => self.auto_disable(),
            auto::EnableResult::Pending => {}
            auto::EnableResult::Done => self.auto.enabling = false,
        }
        if outcome == TOutcome::Complete && !self.auto_ready() {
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
        let mut ui = AutoUi { session: Some(7), enabling: true, ..AutoUi::default() };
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
