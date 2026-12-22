//! Automatic translation: the state kept between checks, questions and runs.

use crate::speech::auto::{self, CacheLookup, FileState};
use crate::speech::gpu::Hardware;
use crate::speech::translate_ui::SubtitleSource;
use crate::speech::{SpeechEvent, TranslateEvent};
use crate::video::engine::{CoreEvent, Events};
use lanterna_core::speech::TranslationModel;
use lanterna_core::speech::catalog::CpuCheck;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Tracks installation readiness (`llama-server` + model) for the active translation plan's model.
/// Bound to both generation and model so late replies from an older plan or probe are ignored.
#[derive(Default)]
pub(crate) struct ReadinessState {
    generation: u64,
    /// The model of the effective plan this state is about; none while no plan fits.
    plan: Option<TranslationModel>,
    probing: Option<TranslationModel>,
    known: Option<(TranslationModel, bool)>,
}

impl ReadinessState {
    pub(crate) fn invalidate(&mut self) {
        self.generation += 1;
        self.probing = None;
        self.known = None;
    }

    /// Every change of the effective plan (another model, or none at all) drops what was known and
    /// what is in flight.
    pub(crate) fn sync(&mut self, plan: Option<TranslationModel>) {
        if self.plan != plan {
            self.plan = plan;
            self.invalidate();
        }
    }

    pub(crate) fn begin(&mut self, model: TranslationModel) -> Option<u64> {
        if self.known.is_some_and(|(m, _)| m == model) || self.probing == Some(model) {
            return None;
        }
        self.generation += 1;
        self.plan = Some(model);
        self.probing = Some(model);
        self.known = None;
        Some(self.generation)
    }

    pub(crate) fn accept(&mut self, request: u64, model: TranslationModel, missing: bool) -> bool {
        if request == self.generation && self.probing == Some(model) && self.plan == Some(model) {
            self.probing = None;
            self.known = Some((model, missing));
            true
        } else {
            false
        }
    }

    pub(crate) fn missing_for(&self, model: TranslationModel) -> Option<bool> {
        self.known
            .and_then(|(m, missing)| (m == model).then_some(missing))
    }
}

#[derive(Default)]
pub(crate) struct AutoUi {
    pub(crate) file: FileState,
    pub(crate) declined: HashSet<String>,
    pub(crate) asking: bool,
    pub(crate) enabling: bool,
    pub(crate) reached_translation: bool,
    pub(crate) waiting: bool,
    /// A queued swap must also respect a choice made before the player executes it.
    pub(crate) took_over: Arc<AtomicBool>,
    pub(crate) session: Option<u64>,
    pub(crate) setup_only: bool,
    pub(crate) covered: Vec<(f64, f64)>,
    pub(crate) hardware: Option<Arc<Hardware>>,
    pub(crate) detecting: bool,
    pub(crate) readiness: ReadinessState,
    pub(crate) request: u64,
    pub(crate) lookup: CacheLookup<(Option<SubtitleSource>, String)>,
    // Preserve the original source while mpv switches to a partial translation.
    pub(crate) resume: Option<SubtitleSource>,
    /// Counts file loads: a question, a queued request or a source lookup belongs to one of them.
    pub(crate) file_gen: u64,
    /// The file load and subtitle the open question was asked about.
    pub(crate) question: Option<(u64, Option<SubtitleSource>)>,
    /// Closes the open question when set; the question is on screen until it is answered or this is set.
    question_stop: Option<Arc<AtomicBool>>,
    /// Counts the starts and ends of an opt-in, so that a run can tell whether its opt-in is still the current one.
    opt_in: u64,
    /// The opt-in the running automatic run was started under, if it was started under one.
    run_opt_in: Option<u64>,
    /// The graphics card is known for sure (false: only a provisional CPU fallback so far).
    pub(crate) hardware_definitive: bool,
    /// The provisional hardware was probed again for this opt-in.
    pub(crate) reprobed: bool,
    /// How often this opt-in met a start that found the PC not ready; it looks again once, not forever.
    not_ready: u8,
    /// The processor check of this session when a debug override keeps the saved one out of play.
    pub(crate) session_check: Option<CpuCheck>,
}

impl AutoUi {
    /// Only a worker's Track event confirms that setup succeeded. A player
    /// acknowledgement can also belong to a cached partial translation.
    pub(crate) fn track_produced(&mut self, session: u64, loading: bool) -> bool {
        if self.session != Some(session) {
            return true;
        }
        if self.run_opt_in == Some(self.opt_in) {
            self.enabling = false;
        }
        !loading && auto::select_produced(self.file, self.waiting, self.reached_translation)
    }

    /// The user opted in (the settings switch or the question).
    pub(crate) fn opt_in_begins(&mut self) {
        self.opt_in += 1;
        self.enabling = true;
        self.reprobed = false;
        self.not_ready = 0;
    }

    /// A start of the opt-in found the PC not ready: true when it already did once before.
    pub(crate) fn not_ready_again(&mut self) -> bool {
        self.not_ready = self.not_ready.saturating_add(1);
        self.not_ready > 1
    }

    /// The opt-in is over, whatever the reason; a run of an earlier one no longer owns it.
    pub(crate) fn opt_in_ends(&mut self) {
        self.opt_in += 1;
        self.enabling = false;
        self.resume = None;
    }

    /// An automatic run starts: it belongs to the opt-in in progress, if there is one.
    pub(crate) fn run_begins(&mut self, session: u64, setup_only: bool) {
        self.session = Some(session);
        self.setup_only = setup_only;
        self.run_opt_in = self.enabling.then_some(self.opt_in);
    }

    /// The automatic run ended. True when the opt-in it was started under is still the one in progress,
    /// the only case in which its outcome may decide about it.
    pub(crate) fn run_ends(&mut self) -> bool {
        let owned = self.run_opt_in.take() == Some(self.opt_in) && self.enabling;
        self.session = None;
        owned
    }

    /// Returns the flag that withdraws the question.
    pub(crate) fn question_asked(&mut self, source: Option<SubtitleSource>) -> Arc<AtomicBool> {
        self.asking = true;
        self.question = Some((self.file_gen, source));
        let stop = Arc::new(AtomicBool::new(false));
        self.question_stop = Some(Arc::clone(&stop));
        stop
    }

    /// The open question no longer applies: its dialog closes within a fraction of a second, and the answer
    /// that follows counts for nothing. `ask_again`: the subtitles it was about are not the ones shown, so the
    /// question may come again for those. Without an open question it does nothing.
    pub(crate) fn question_withdrawn(&mut self, ask_again: bool) {
        let Some(stop) = &self.question_stop else {
            return;
        };
        stop.store(true, Ordering::SeqCst);
        if ask_again {
            self.file.asked = false;
        }
    }

    /// The answer closes the question; true when it was asked about this file load and this subtitle.
    pub(crate) fn question_answered(&mut self, source: Option<SubtitleSource>) -> bool {
        self.asking = false;
        self.question_stop = None;
        self.question.take() == Some((self.file_gen, source))
    }

    /// A new file starts loading: what was asked, queued or being resolved for the old one is stale.
    pub(crate) fn file_load_begins(&mut self) {
        self.question_withdrawn(false);
        self.file_gen += 1;
    }
}

/// A player command may be discarded before it resolves the source.
pub(crate) struct PendingLookup {
    pub(crate) events: Arc<Events>,
    pub(crate) request: Option<u64>,
}

impl PendingLookup {
    pub(crate) fn dispatched(mut self) {
        self.request = None;
    }
}

impl Drop for PendingLookup {
    fn drop(&mut self) {
        if let Some(request) = self.request {
            self.events.push(CoreEvent::Speech(SpeechEvent::Translate(
                TranslateEvent::LookupAbandoned { request },
            )));
        }
    }
}
