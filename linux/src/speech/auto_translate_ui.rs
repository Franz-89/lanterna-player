//! Automatic subtitle translation on the window side: the question offered when the subtitles
//! shown are in another language, the runs started by the option, the original subtitles hidden
//! while a translation is awaited, and the indicator. The decisions are pure functions in
//! `speech/auto.rs`. Same flow as `windows/src/speech/auto_translate_ui.rs`; the choice of the local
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

use super::translate_ui::Launch;
use super::translate_ui::{SubtitleSource, resolve_track_source};
use crate::app::state::{Inner, alive};
use crate::dialogs::confirm;
use crate::dialogs::confirm::Buttons;
use crate::i18n;
use crate::i18n::Key;
use crate::panels::settings::ModelsView;
use crate::speech::auto::{
    self, AutoAction, CacheLookup, FileState, FollowAction, Inputs, Local, Need,
};
use crate::speech::{
    Events, SpeechEvent, TOutcome, TPhase, TranslateEvent, gpu, logic, models, translate,
};
use lanterna_core::Settings;
use lanterna_core::speech::CpuCheck;
use lanterna_core::speech::runtime::{self, RuntimeKind};

mod check;
mod indicator;
mod lookup;
mod options;

/// How often the indicator turns (about 30 frames a second, as on Windows).
const WORKING_INTERVAL: Duration = Duration::from_millis(33);

#[derive(Default)]
pub(crate) struct AutoUi {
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
    /// How often this opt-in met a start that found the computer not ready: it looks again once,
    /// not forever.
    not_ready: u8,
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
        self.not_ready = 0;
    }

    /// A start of the opt-in found the computer not ready: true when it already did once before.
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

    pub(crate) fn auto_loaded(self: &Rc<Self>) {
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

    pub(crate) fn auto_recheck_source(&self) {
        let mut auto = self.auto.borrow_mut();
        auto.request += 1;
        auto.lookup.recheck();
        auto.resume = None;
    }

    /// The installed engine or models changed (a download, a deletion): look again.
    pub(crate) fn auto_refresh_engine(&self) {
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
            let plan = translate::local_plan(
                runtime::resolve_runtime_here(&models_dir, RuntimeKind::Llama),
                &models_dir,
            );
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
    pub(crate) fn install_credentials_cleanup(&self) {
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
    pub(crate) fn models_view(&self) -> ModelsView {
        self.models_view_for(&self.controller.settings())
    }

    pub(crate) fn models_view_for(&self, settings: &Settings) -> ModelsView {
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
    pub(crate) fn hardware_wanted(&self) {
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
    pub(crate) fn auto_run_processor_check(self: &Rc<Self>) {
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
        let not_ready_twice =
            outcome == TOutcome::NotReady && self.auto.borrow_mut().not_ready_again();
        // A short translation can finish before the player acknowledges its first swap.
        if !matches!(outcome, TOutcome::Complete | TOutcome::UpTo) || !self.translation_present() {
            self.auto_show_subtitles();
        }
        // Only the opt-in this run was started under can be decided by its outcome.
        match auto::enable_result(owns_opt_in, outcome, stopped, shutting_down) {
            auto::EnableResult::Disable => self.auto_disable(),
            // Looked at twice and still not ready: the opt-in gives up cleanly.
            auto::EnableResult::Pending if not_ready_twice => {
                self.auto.borrow_mut().enabling = false
            }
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
        match outcome {
            // What was found missing may be there now (or the memory free again): the engine is
            // looked at once more, and the opt-in goes on with the answer.
            TOutcome::NotReady => {
                self.auto_refresh_engine();
                self.auto_probe();
            }
            TOutcome::Complete | TOutcome::TooSlow => self.auto_refresh_engine(),
            _ => {}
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
}

#[cfg(test)]
mod tests;
