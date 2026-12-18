//! Automatic subtitle translation: when the subtitles shown are in another language than the one
//! wanted, the player asks to translate them (or, with the option on, does it by itself), keeps the
//! original out of sight until the first translated lines arrive, and tells the window when the part
//! being watched is still waiting for its translation. The decisions themselves are pure functions in
//! `speech::auto`; this is their state per file and the way they act on the player. Twin of
//! `windows/src/app/auto_translate_ui.rs`.
//!
//! Every step that reads the state and then acts on it runs under `Shared::auto_gate`, the way the
//! Windows window code runs on its one thread. Entry points (`auto_*`) take the gate; the internal
//! steps (`check`, `auto_start`, ...) expect the caller to hold it.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use lanterna_core as lc;

use super::{Inner, Shared, configured_form, lc_track, lock, resolve_track_source, subtitle_source};
use crate::speech::auto::{self, AutoAction, CacheLookup, EnableAction, FileState, FollowAction, Inputs, Need};
use crate::speech::form;
use crate::speech::legacy;
use crate::speech::{self, SpeechEvent, TOutcome, TPhase, TranslateEvent, gpu, logic, service, translate};

/// The subtitles a translation reads, as they are told apart across the file's life. The source
/// survives the selection of a partly translated track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum SubtitleSource {
    /// A track of the player.
    Track(i64),
    /// The generated text, by the key of its cache entry.
    Generated(String),
    /// No subtitles: only the engine is made ready (the option was switched on with nothing to translate).
    Setup,
}

/// The question that is on screen.
#[derive(Debug)]
struct OpenQuestion {
    id: u64,
    /// The file load and subtitle it was asked about.
    file_gen: u64,
    source: Option<SubtitleSource>,
    path: String,
    /// The host was told to close it.
    withdrawn: bool,
}

#[derive(Default)]
pub(super) struct AutoState {
    pub(super) file: FileState,
    /// Files the user said No to, for this session.
    declined: HashSet<String>,
    asking: bool,
    /// The user switched the option on and the engine is not set up yet.
    pub(super) enabling: bool,
    reached_translation: bool,
    /// The original subtitles are hidden until the translation shows.
    waiting: bool,
    /// A queued swap must also respect a choice made before the player executes it.
    pub(super) took_over: Arc<AtomicBool>,
    /// The automatic run in progress.
    pub(super) session: Option<u64>,
    setup_only: bool,
    covered: Vec<(f64, f64)>,
    probe: u64,
    probing: bool,
    /// The engine's files are missing (known after the probe).
    missing: Option<bool>,
    request: u64,
    lookup: CacheLookup<(Option<SubtitleSource>, String)>,
    /// The source of a partial translation that is shown: the rest is translated from it.
    resume: Option<SubtitleSource>,
    /// Counts file loads: a question or a lookup belongs to one of them.
    file_gen: u64,
    question: Option<OpenQuestion>,
    pub(super) loading: bool,
    pub(super) shutting_down: bool,
    settings_open: bool,
    /// What the window was last told about the indicator.
    working: bool,
}

impl AutoState {
    /// Only a worker's Track event confirms that setup succeeded. A player
    /// acknowledgement can also belong to a cached partial translation.
    fn track_produced(&mut self, session: u64) -> bool {
        if self.session != Some(session) {
            return true;
        }
        self.enabling = false;
        !self.loading && auto::select_produced(self.file, self.waiting, self.reached_translation)
    }

    fn question_asked(&mut self, id: u64, path: String, source: Option<SubtitleSource>) {
        self.asking = true;
        self.question = Some(OpenQuestion { id, file_gen: self.file_gen, source, path, withdrawn: false });
    }

    /// The open question no longer applies: its dialog closes and the answer that follows counts for
    /// nothing. `ask_again`: the subtitles it was about are not the ones shown, so the question may come
    /// again for those. Returns the question to tell the host to close, once; without an open one it does
    /// nothing.
    fn question_withdrawn(&mut self, ask_again: bool) -> Option<u64> {
        let question = self.question.as_mut()?;
        if ask_again {
            self.file.asked = false;
        }
        (!std::mem::replace(&mut question.withdrawn, true)).then_some(question.id)
    }

    /// The answer closes the question: whether it was asked about this file load and this subtitle, and
    /// for which file. `None` for an answer to a question that is not the open one.
    fn question_answered(&mut self, id: u64, source: Option<SubtitleSource>) -> Option<(bool, String)> {
        if self.question.as_ref().is_none_or(|q| q.id != id) {
            return None;
        }
        self.asking = false;
        let question = self.question.take()?;
        Some((question.file_gen == self.file_gen && question.source == source, question.path))
    }

    /// A new file starts loading: what was asked, queued or being resolved for the old one is stale.
    fn file_load_begins(&mut self) -> Option<u64> {
        let id = self.question_withdrawn(false);
        self.file_gen += 1;
        id
    }
}

/// The subtitle track the player has selected.
fn selected_subtitle(inner: &Inner, st: &lc::PlaybackState) -> Option<lc::Track> {
    let id = st.subtitle_track?;
    inner.media.as_ref()?.tracks.iter().find(|t| t.kind == crate::TrackKind::Subtitle && t.id == id).map(lc_track)
}

/// The language of a subtitle track: the spoken language for the generated one, the target for the
/// translated one, the file's tag for the others.
fn subtitle_language(inner: &Inner, track: &lc::Track) -> Option<String> {
    if inner.track.as_ref().is_some_and(|t| t.id == Some(track.id)) {
        inner.language.clone()
    } else if inner.t_track.as_ref().is_some_and(|t| t.id == Some(track.id)) {
        inner.t_target.clone()
    } else {
        track.lang.clone()
    }
}

fn translated_id(inner: &Inner) -> Option<i64> {
    inner.t_track.as_ref()?.id
}

/// The translated track is in the player or on its way there.
fn translation_present(inner: &Inner) -> bool {
    inner.t_track.as_ref().is_some_and(|t| t.adding || t.id.is_some())
}

fn auto_need(inner: &Inner, st: &lc::PlaybackState, target: &str, available: bool) -> Need {
    let selected = selected_subtitle(inner, st);
    Need {
        selected_lang: selected.as_ref().and_then(|t| subtitle_language(inner, t)),
        selected_is_text: selected.as_ref().is_some_and(|t| !logic::is_image_codec(t.codec.as_deref())),
        other_langs: inner
            .media
            .iter()
            .flat_map(|m| &m.tracks)
            .map(lc_track)
            .filter(|t| t.kind == lc::TrackKind::Subtitle && Some(t.id) != st.subtitle_track)
            .map(|t| subtitle_language(inner, &t))
            .collect(),
        target: target.to_string(),
        available,
    }
}

/// What `check` decided under the lock.
enum Step {
    Done,
    Lookup(SubtitleSource),
    Decide { needed: bool, enabling: bool, need: Need, source: Option<SubtitleSource> },
}

impl Shared {
    // ------------------------------------------------------------ what the window reports

    /// A file is about to open.
    pub(super) fn auto_opening(&self) {
        let _gate = lock(&self.auto_gate);
        let withdraw = {
            let mut inner = lock(&self.inner);
            inner.auto.loading = true;
            inner.auto.file_load_begins()
        };
        self.withdraw(withdraw);
        self.auto_show_subtitles();
        self.sync_working();
    }

    /// The file is loaded: the decisions of the one before are forgotten.
    pub(super) fn auto_loaded(&self) {
        let _gate = lock(&self.auto_gate);
        let withdraw = {
            let mut inner = lock(&self.inner);
            inner.auto.loading = false;
            inner.auto.file_load_begins()
        };
        self.withdraw(withdraw);
        self.auto_show_subtitles();
        {
            let mut inner = lock(&self.inner);
            let declined = inner.media.as_ref().is_some_and(|m| inner.auto.declined.contains(&m.path));
            inner.auto.took_over = Arc::default();
            inner.auto.file = FileState { declined, ..FileState::default() };
            inner.auto.lookup = CacheLookup::default();
            inner.auto.covered.clear();
            inner.auto.reached_translation = false;
        }
        self.auto_recheck_source();
        self.auto_refresh_engine();
        self.check();
        self.sync_working();
    }

    /// The playback or the track list changed.
    pub(super) fn auto_check(&self) {
        let _gate = lock(&self.auto_gate);
        self.check();
        self.sync_working();
    }

    pub(super) fn auto_shutdown(&self) {
        let _gate = lock(&self.auto_gate);
        let withdraw = {
            let mut inner = lock(&self.inner);
            inner.auto.shutting_down = true;
            inner.auto.question_withdrawn(false)
        };
        self.withdraw(withdraw);
        self.auto_option_turned_off();
    }

    pub(super) fn auto_settings_open(&self, open: bool) {
        lock(&self.inner).auto.settings_open = open;
        if !open {
            self.auto_check();
        }
    }

    pub(super) fn auto_subtitle_mode_changed(&self) {
        let _gate = lock(&self.auto_gate);
        self.auto_recheck_source();
    }

    pub(super) fn auto_engine_changed(&self) {
        let _gate = lock(&self.auto_gate);
        self.auto_refresh_engine();
        self.check();
    }

    /// The user turned the switch of the settings on or off.
    pub(super) fn auto_switched(&self, on: bool) {
        let _gate = lock(&self.auto_gate);
        if on {
            self.auto_enable();
        } else {
            self.auto_option_turned_off();
        }
        self.sync_working();
    }

    pub(super) fn auto_user_chose_subtitle(&self) {
        let _gate = lock(&self.auto_gate);
        // Called before the choice is stored, so the shown subtitles cannot be compared yet.
        let withdraw = lock(&self.inner).auto.question_withdrawn(true);
        self.withdraw(withdraw);
        self.auto_user_choice(false);
        self.sync_working();
    }

    /// The user starts translating the shown subtitles by hand: the question is moot.
    pub(super) fn auto_manual_start(&self) {
        let withdraw = lock(&self.inner).auto.question_withdrawn(false);
        self.withdraw(withdraw);
    }

    /// The online service dialog ended: `saved` says whether a service was set up.
    pub(super) fn auto_setup_done(&self, saved: bool) {
        let _gate = lock(&self.auto_gate);
        if saved {
            self.auto_refresh_engine();
            // A remote service may still need the user's consent to send text.
            if self.auto_ready() {
                lock(&self.inner).auto.enabling = false;
            }
            self.check();
        } else if lock(&self.inner).auto.enabling {
            self.auto_disable();
        }
    }

    pub(super) fn auto_answer(&self, id: u64, yes: bool, never: bool, withdrawn: bool) {
        let _gate = lock(&self.auto_gate);
        let answered = {
            let mut inner = lock(&self.inner);
            let st = self.player.state();
            let source = subtitle_source(&inner, &st);
            inner.auto.question_answered(id, source)
        };
        let Some((current, path)) = answered else { return };
        if lock(&self.inner).auto.shutting_down {
            return;
        }
        match auto::answer(yes, never, current, withdrawn) {
            // Not an answer: nothing is declined, enabled or remembered; what is shown now may be asked about.
            auto::Answer::Withdrawn => self.check(),
            auto::Answer::Enable => self.auto_enable(),
            auto::Answer::Stale { never_ask } => {
                if never_ask {
                    self.remember_never_ask();
                }
                // What was asked is not what is open now: the question may come again for it.
                if !self.settings().translate_auto {
                    lock(&self.inner).auto.file.asked = false;
                }
                self.check();
            }
            auto::Answer::No { decline_file, never_ask } => {
                if decline_file {
                    let mut inner = lock(&self.inner);
                    inner.auto.file.declined = true;
                    inner.auto.declined.insert(path);
                }
                if never_ask {
                    self.remember_never_ask();
                }
                self.check();
            }
        }
        self.sync_working();
    }

    // ------------------------------------------------------------ the settings

    fn remember_never_ask(&self) {
        let mut settings = self.settings();
        settings.translate_never_ask = true;
        self.update_settings(settings);
    }

    /// The option goes on (from the question or the switch): translation starts as soon as the engine is ready.
    fn auto_enable(&self) {
        let withdraw = lock(&self.inner).auto.question_withdrawn(false);
        self.withdraw(withdraw);
        let mut settings = self.settings();
        settings.translate_auto = true;
        self.update_settings(settings);
        {
            let mut inner = lock(&self.inner);
            inner.auto.enabling = true;
            inner.auto.file.asked = true;
        }
        self.check();
    }

    fn auto_option_turned_off(&self) {
        let mut inner = lock(&self.inner);
        inner.auto.enabling = false;
        inner.auto.resume = None;
    }

    /// An explicit failure: the option goes off and the settings say so.
    fn auto_disable(&self) {
        self.auto_option_turned_off();
        let mut settings = self.settings();
        settings.translate_auto = false;
        self.update_settings(settings);
    }

    // ------------------------------------------------------------ the decision

    fn withdraw(&self, id: Option<u64>) {
        if let Some(id) = id {
            self.host.auto_withdraw(id);
        }
    }

    fn auto_recheck_source(&self) {
        let mut inner = lock(&self.inner);
        inner.auto.request += 1;
        inner.auto.lookup.recheck();
        inner.auto.resume = None;
    }

    fn auto_refresh_engine(&self) {
        let mut inner = lock(&self.inner);
        inner.auto.probe += 1;
        inner.auto.probing = false;
        inner.auto.missing = None;
    }

    /// The engine's files were downloaded: look again.
    pub(super) fn auto_downloaded(&self) {
        self.auto_refresh_engine();
        self.auto_probe();
    }

    /// Looks, on a thread of its own, whether the engine's files are there.
    fn auto_probe(&self) {
        let request = {
            let mut inner = lock(&self.inner);
            if inner.auto.probing || inner.auto.missing.is_some() {
                return;
            }
            inner.auto.probing = true;
            inner.auto.probe
        };
        let (events, models) = (Arc::clone(&self.events), self.dirs.models.clone());
        let spawned = std::thread::Builder::new().name("lanterna-translate-probe".into()).spawn(move || {
            let missing = translate::local_missing(&models);
            events.push(SpeechEvent::Translate(TranslateEvent::Readiness { request, missing }));
        });
        if let Err(e) = spawned {
            log::warn!("translate: cannot look for the engine: {e}");
            lock(&self.inner).auto.probing = false;
        }
    }

    pub(super) fn auto_readiness(&self, request: u64, missing: bool) {
        {
            let mut inner = lock(&self.inner);
            if request != inner.auto.probe {
                return;
            }
            inner.auto.probing = false;
            inner.auto.missing = Some(missing);
        }
        self.check();
    }

    /// The engine can start without a download, a setup or a question.
    fn auto_ready(&self) -> bool {
        let online = legacy::online();
        let form = configured_form(&online);
        let notice_ok = form
            .as_ref()
            .is_some_and(|f| service::is_local_address(&f.address) || online.notice.contains(&form::notice_id(f)));
        let missing = lock(&self.inner).auto.missing.unwrap_or(true);
        auto::engine_ready(online.engine, Some(gpu::detect()), missing, form.is_some(), notice_ok)
    }

    fn auto_available(&self, inner: &Inner, st: &lc::PlaybackState) -> bool {
        auto::available(
            inner.media.is_some(),
            self.host.cast_active(),
            inner.media.as_ref().map(|m| m.path.as_str()),
            st.path.as_deref(),
        )
    }

    /// Decides what to do now: nothing, ask, or start a translation. Called at every change that can matter.
    pub(super) fn check(&self) {
        let st = self.player.state();
        let settings = self.settings();
        let cast = self.host.cast_active();
        {
            let inner = lock(&self.inner);
            let auto = &inner.auto;
            if auto.shutting_down || auto.loading || inner.setting_up || inner.t_run.is_some() {
                return;
            }
            // mpv can publish the new track number before the track is known as generated.
            if inner.track.as_ref().is_some_and(|t| t.adding) {
                return;
            }
            if !auto.enabling && (auto.file.took_over || auto.file.started) {
                return;
            }
        }
        let target = self.translation_target();
        let step = {
            let mut guard = lock(&self.inner);
            let inner = &mut *guard;
            let available = self.auto_available(inner, &st);
            let enabling = auto::may_setup(inner.auto.enabling, cast);
            if !available && !enabling {
                return;
            }
            if inner.auto.lookup.key().is_some_and(|(_, t)| *t != target) {
                inner.auto.resume = None;
            }
            let need = auto_need(inner, &st, &target, available);
            let mut source = inner.auto.resume.clone();
            let mut lookup = None;
            if available {
                let selected = subtitle_source(inner, &st);
                if inner.auto.lookup.set_key((selected.clone(), target.clone())) {
                    inner.auto.request += 1;
                }
                if need.selected_is_text && source.is_none() && st.subtitle_track != translated_id(inner) {
                    source = selected;
                    if let Some(src) = source.as_ref()
                        && inner.auto.lookup.needs_check()
                    {
                        lookup = Some(src.clone());
                    }
                }
            }
            if let Some(src) = lookup {
                Step::Lookup(src)
            } else if (available && inner.auto.lookup.pending()) || (source.is_none() && !enabling) {
                Step::Done
            } else {
                // The translated track may still be queued for the player, absent from the track list.
                let cached = inner.t_target.as_ref() == Some(&target) && translation_present(inner);
                let needed = auto::need_with_cache(&need, cached, inner.auto.resume.is_some(), settings.translate_auto);
                if !needed && !enabling { Step::Done } else { Step::Decide { needed, enabling, need, source } }
            }
        };
        match step {
            Step::Done => {}
            Step::Lookup(source) => self.auto_lookup(source, target),
            Step::Decide { needed, enabling, need, source } => {
                self.auto_decide(&settings, target, needed, enabling, need, source);
            }
        }
    }

    fn auto_decide(&self, settings: &lc::Settings, target: String, needed: bool, enabling: bool, need: Need, source: Option<SubtitleSource>) {
        self.auto_probe();
        if enabling {
            if lock(&self.inner).auto.missing.is_none() {
                return;
            }
            let online = legacy::online();
            match auto::enable_action(online.engine, Some(gpu::detect()), configured_form(&online).is_some()) {
                EnableAction::Wait => {}
                EnableAction::Setup => self.setup_online(),
                EnableAction::Start => {
                    let took_over = lock(&self.inner).auto.file.took_over;
                    if needed && !took_over {
                        if let Some(source) = source {
                            self.auto_start(target, source);
                        }
                    } else if !self.auto_ready() {
                        self.auto_start(target, SubtitleSource::Setup);
                    } else {
                        lock(&self.inner).auto.enabling = false;
                    }
                }
            }
            return;
        }
        let inputs = {
            let inner = lock(&self.inner);
            Inputs {
                needed,
                option_on: settings.translate_auto,
                never_ask: settings.translate_never_ask,
                engine_ready: false,
                dialog_open: inner.auto.asking
                    || inner.setting_up
                    || inner.auto.settings_open
                    || inner.deleting
                    || inner.run.as_ref().is_some_and(|r| r.phase == speech::Phase::Preparing),
                running: inner.t_run.is_some(),
                file: inner.auto.file,
            }
        };
        let inputs = Inputs { engine_ready: self.auto_ready(), ..inputs };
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

    // ------------------------------------------------------------ the saved translation

    /// Looks, on a thread of its own, for a translation of this source that was saved before.
    fn auto_lookup(&self, source: SubtitleSource, target: String) {
        let (path, duration) = match lock(&self.inner).media.as_ref() {
            Some(media) => (media.path.clone(), media.duration),
            None => return,
        };
        let request = {
            let mut inner = lock(&self.inner);
            inner.auto.request += 1;
            inner.auto.lookup.start();
            inner.auto.request
        };
        let (dirs, events, player) = (self.dirs.clone(), Arc::clone(&self.events), Arc::clone(&self.player));
        let spawned = std::thread::Builder::new().name("lanterna-translate-cache".into()).spawn(move || {
            let tag = match source {
                SubtitleSource::Generated(key) => Some(key),
                SubtitleSource::Track(id) => resolve_track_source(&player, id).ok().map(|(_, tag)| tag),
                SubtitleSource::Setup => None,
            };
            let hit = tag.and_then(|tag| translate::check_cache(&dirs, Path::new(&path), &target, &tag, duration));
            let complete = hit.as_ref().is_some_and(|(_, complete)| *complete);
            let srt = hit.map(|(srt, _)| srt);
            events.push(SpeechEvent::Translate(TranslateEvent::Cached { request, path, target, srt, complete }));
        });
        if let Err(e) = spawned {
            log::warn!("translate: cannot look for a saved translation: {e}");
            self.auto_lookup_abandoned(request);
        }
    }

    fn auto_lookup_abandoned(&self, request: u64) {
        {
            let mut inner = lock(&self.inner);
            if inner.auto.request != request || !inner.auto.lookup.pending() {
                return;
            }
            inner.auto.lookup.abandon();
        }
        self.check();
    }

    pub(super) fn auto_cached(&self, request: u64, path: String, target: String, srt: Option<std::path::PathBuf>, complete: bool) {
        let st = self.player.state();
        let settings = self.settings();
        let (lookup_source, same_source) = {
            let mut inner = lock(&self.inner);
            if inner.auto.request != request || !inner.auto.lookup.pending() {
                return;
            }
            if inner.media.as_ref().is_none_or(|m| m.path != path) {
                drop(inner);
                self.auto_recheck_source();
                return;
            }
            inner.auto.lookup.finish();
            let lookup_source = inner.auto.lookup.key().and_then(|(source, _)| source.clone());
            let shown = subtitle_source(&inner, &st);
            let same = inner.auto.file.took_over || lookup_source == shown;
            if !same {
                inner.auto.lookup.recheck();
            }
            (lookup_source, same)
        };
        if !same_source {
            self.check();
            return;
        }
        if let Some(srt) = srt {
            let (loading, running) = {
                let inner = lock(&self.inner);
                (inner.auto.loading, inner.t_run.is_some())
            };
            if auto::retry_cache_hit(loading, running, target == self.translation_target()) {
                self.auto_recheck_source();
                return;
            }
            let file = lock(&self.inner).auto.file;
            let select = auto::select_cached(settings.translate_auto, file) && !self.host.cast_active();
            if select && !complete {
                let needs = {
                    let inner = lock(&self.inner);
                    auto::needs_translation(&auto_need(&inner, &st, &target, true))
                };
                if needs {
                    lock(&self.inner).auto.resume = lookup_source;
                }
            }
            lock(&self.inner).t_target = Some(target);
            self.translate_show_track(srt, select);
        }
        self.check();
    }

    // ------------------------------------------------------------ the question

    fn auto_ask(&self, source: &str, target: &str) {
        let st = self.player.state();
        let (path, subtitle, id) = {
            let inner = lock(&self.inner);
            let Some(media) = inner.media.as_ref() else { return };
            (media.path.clone(), subtitle_source(&inner, &st), self.next_question.fetch_add(1, Ordering::SeqCst))
        };
        {
            let mut inner = lock(&self.inner);
            inner.auto.file.asked = true;
            inner.auto.question_asked(id, path, subtitle);
        }
        self.host.auto_ask(id, source.to_string(), target.to_string());
    }

    /// The question is withdrawn when the shown subtitles are no longer the ones it was about.
    fn auto_withdraw_if_changed(&self) {
        let st = self.player.state();
        let withdraw = {
            let mut inner = lock(&self.inner);
            let changed = inner.auto.question.as_ref().is_some_and(|q| q.source != subtitle_source(&inner, &st));
            if changed { inner.auto.question_withdrawn(true) } else { None }
        };
        self.withdraw(withdraw);
    }

    // ------------------------------------------------------------ the run

    pub(super) fn auto_follow(&self) -> FollowAction {
        let settings = self.settings();
        let took_over = lock(&self.inner).auto.file.took_over;
        let action = auto::follow_action(settings.translate_auto, took_over, self.auto_ready());
        if action == FollowAction::Retry {
            self.auto_probe();
        }
        action
    }

    pub(super) fn auto_start(&self, target: String, source: SubtitleSource) {
        let setup_only = source == SubtitleSource::Setup;
        let cast = self.host.cast_active();
        let st = self.player.state();
        let allowed = {
            let inner = lock(&self.inner);
            if setup_only { auto::may_setup(inner.auto.enabling, cast) } else { self.auto_available(&inner, &st) }
        };
        if lock(&self.inner).auto.loading || !allowed {
            return;
        }
        let enabling = lock(&self.inner).auto.enabling;
        let silent = !enabling || self.auto_ready();
        let session = self.translate_begin(target, source, silent, false);
        let mut inner = lock(&self.inner);
        let Some(session) = session else {
            inner.auto.enabling = false;
            return;
        };
        inner.auto.session = Some(session);
        inner.auto.setup_only = setup_only;
        inner.auto.covered.clear();
        if !setup_only {
            inner.auto.file.started = true;
            inner.auto.resume = None;
        }
    }

    pub(super) fn auto_phase(&self, session: u64, phase: TPhase) {
        let hide = {
            let mut inner = lock(&self.inner);
            let auto = &inner.auto;
            if auto.session != Some(session) || !auto::begins_feedback(phase, auto.setup_only, auto.reached_translation) {
                return;
            }
            inner.auto.reached_translation = true;
            let hide = !inner.auto.loading
                && auto::feedback_active(inner.auto.reached_translation, inner.auto.file)
                && !translation_present(&inner);
            if hide {
                inner.auto.waiting = true;
            }
            hide
        };
        if hide && let Err(e) = self.player.set_subtitle_visibility(false) {
            log::warn!("translate: cannot hide the subtitles: {e}");
        }
    }

    /// The translated track was added (or could not be): the original comes back unless a run is still waiting.
    pub(super) fn auto_track_added(&self, id: Option<i64>) {
        self.auto_withdraw_if_changed();
        if id.is_some() || lock(&self.inner).auto.session.is_none() {
            self.auto_show_subtitles();
        }
    }

    pub(super) fn auto_track_produced(&self, session: u64) -> bool {
        lock(&self.inner).auto.track_produced(session)
    }

    pub(super) fn auto_show_subtitles(&self) {
        if std::mem::take(&mut lock(&self.inner).auto.waiting)
            && let Err(e) = self.player.set_subtitle_visibility(true)
        {
            log::warn!("translate: cannot show the subtitles: {e}");
        }
    }

    /// The user took the subtitles into their own hands (a track picked, a run stopped): nothing is
    /// selected or restarted for this file any more.
    pub(super) fn auto_user_choice(&self, stopped: bool) {
        {
            let mut inner = lock(&self.inner);
            let auto = &mut inner.auto;
            if !auto::takes_over(auto.file, auto.waiting, auto.session.is_some(), stopped) {
                drop(inner);
                self.auto_recheck_source();
                return;
            }
            auto.file.took_over = true;
            auto.took_over.store(true, Ordering::SeqCst);
            auto.resume = None;
        }
        self.auto_show_subtitles();
    }

    /// An automatic run ended. True when it only prepared the engine.
    pub(super) fn auto_finished(&self, session: u64, outcome: TOutcome, stopped: bool) -> bool {
        let (enabling, shutting_down, missing) = {
            let mut inner = lock(&self.inner);
            if inner.auto.session != Some(session) {
                return false;
            }
            inner.auto.session = None;
            inner.auto.reached_translation = false;
            (inner.auto.enabling, inner.auto.shutting_down, inner.auto.missing)
        };
        // A short translation can finish before the player acknowledges its first swap.
        let present = translation_present(&lock(&self.inner));
        if !matches!(outcome, TOutcome::Complete | TOutcome::UpTo) || !present {
            self.auto_show_subtitles();
        }
        match auto::enable_result(enabling, outcome, stopped, shutting_down) {
            auto::EnableResult::Disable => self.auto_disable(),
            auto::EnableResult::Pending => {}
            auto::EnableResult::Done => lock(&self.inner).auto.enabling = false,
        }
        if missing == Some(true) && outcome == TOutcome::Complete {
            self.auto_downloaded();
        }
        std::mem::take(&mut lock(&self.inner).auto.setup_only)
    }

    pub(super) fn auto_covered(&self, session: u64, ranges: Vec<(f64, f64)>) {
        let mut inner = lock(&self.inner);
        if inner.auto.session == Some(session) {
            inner.auto.covered = ranges;
        }
    }

    // ------------------------------------------------------------ the indicator

    /// Tells the window when the indicator must show or hide: an automatic run is under way and the
    /// position being watched has no translation yet.
    pub(super) fn sync_working(&self) {
        let position = self.player.state().position;
        let visible = {
            let mut inner = lock(&self.inner);
            let auto = &inner.auto;
            let visible = !auto.shutting_down
                && !auto.loading
                && inner.media.is_some()
                && auto::feedback_active(auto.reached_translation, auto.file)
                && !auto::position_covered(&auto.covered, position);
            if visible == inner.auto.working {
                return;
            }
            inner.auto.working = visible;
            visible
        };
        self.host.working_changed(visible);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: i64) -> Option<SubtitleSource> {
        Some(SubtitleSource::Track(id))
    }

    #[test]
    fn only_the_auto_worker_confirms_setup_with_text() {
        let mut state = AutoState { session: Some(7), enabling: true, ..AutoState::default() };
        assert!(state.track_produced(6));
        assert!(state.enabling);
        assert!(state.track_produced(7));
        assert!(!state.enabling);
    }

    #[test]
    fn a_track_of_an_automatic_run_is_selected_only_while_the_original_waits() {
        let mut state = AutoState { session: Some(7), waiting: true, ..AutoState::default() };
        assert!(state.track_produced(7), "the hidden original gives way to the translation");
        state.file.took_over = true;
        assert!(!state.track_produced(7), "the user took over: no selection");
        state.file.took_over = false;
        state.loading = true;
        assert!(!state.track_produced(7), "a file is loading");
    }

    #[test]
    fn an_answer_counts_only_for_the_file_load_and_subtitle_it_was_asked_about() {
        let mut state = AutoState::default();
        state.question_asked(1, "a.mkv".into(), track(2));
        assert!(state.asking);
        assert_eq!(state.question_answered(1, track(2)), Some((true, "a.mkv".into())));
        assert!(!state.asking);

        // The same path opened again is another load.
        state.question_asked(2, "a.mkv".into(), track(2));
        state.file_load_begins();
        assert_eq!(state.question_answered(2, track(2)), Some((false, "a.mkv".into())));

        // Another subtitle of the same load is another question.
        state.question_asked(3, "a.mkv".into(), track(2));
        assert_eq!(state.question_answered(3, track(3)), Some((false, "a.mkv".into())));

        // An answer with no question open, or to another one, is nothing.
        assert_eq!(state.question_answered(3, track(3)), None);
        state.question_asked(4, "a.mkv".into(), track(2));
        assert_eq!(state.question_answered(9, track(2)), None);
        assert!(state.asking, "the open question stays open");
    }

    #[test]
    fn withdrawing_the_open_question_names_it_once_and_without_one_does_nothing() {
        let mut state = AutoState::default();
        assert_eq!(state.question_withdrawn(true), None);
        assert!(!state.file.asked, "nothing open: nothing changes");

        state.question_asked(1, "a.mkv".into(), track(2));
        state.file.asked = true;
        assert_eq!(state.question_withdrawn(false), Some(1));
        assert_eq!(state.question_withdrawn(false), None, "the host is told once");
        assert!(state.file.asked, "the user decided for this file: it is not asked again");

        state.question_asked(2, "a.mkv".into(), track(2));
        assert_eq!(state.question_withdrawn(true), Some(2), "a new question can be withdrawn on its own");
        assert!(!state.file.asked, "other subtitles are shown: the question may come again");

        // Once answered there is nothing to withdraw.
        state.question_asked(3, "a.mkv".into(), track(2));
        assert!(state.question_answered(3, track(2)).is_some());
        assert_eq!(state.question_withdrawn(true), None);

        // A file load withdraws the question too.
        state.question_asked(4, "a.mkv".into(), track(2));
        assert_eq!(state.file_load_begins(), Some(4));
    }

    #[test]
    fn sources_tell_tracks_generated_text_and_setup_apart() {
        assert_ne!(SubtitleSource::Track(1), SubtitleSource::Generated("1".into()));
        assert_ne!(SubtitleSource::Setup, SubtitleSource::Generated(String::new()));
    }

    #[test]
    fn a_failing_cache_lookup_is_retried_once() {
        let mut lookup = CacheLookup::<(Option<SubtitleSource>, String)>::default();
        assert!(lookup.set_key((track(1), "it".into())));
        assert!(lookup.needs_check());
        lookup.start();
        assert!(lookup.pending());
        lookup.abandon();
        assert!(lookup.needs_check(), "tried again");
        lookup.start();
        lookup.abandon();
        assert!(!lookup.needs_check() && !lookup.pending(), "then given up");
        lookup.recheck();
        assert!(!lookup.needs_check(), "an exhausted lookup is not reopened");
    }
}
