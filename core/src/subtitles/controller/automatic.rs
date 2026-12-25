//! The automatic translation: when the subtitles shown are in another language than the one wanted, it
//! is offered, or, with the option on, starts by itself. The original stays out of sight until the
//! first translated lines arrive, and a saved translation is shown at once. Every reply of a thread or
//! a dialog is numbered, so a late one cannot act on another file, subtitle or engine.

use std::collections::HashSet;

use super::translation::Start;
use super::*;
use crate::speech::run::TOutcome;
use crate::speech::runner::Local;
use crate::subtitles::auto_translate::{
    AutoAction, CacheLookup, EnableResult, FileState, Inputs, Need, decide, enable_result,
    feedback_active, may_setup, need_with_cache, needs_translation, position_covered,
    retry_cache_hit, select_cached, select_produced, takes_over, too_slow_turns_option_off,
};

/// What is known about the engine and the models on this computer.
#[derive(Debug, Default)]
pub(super) struct Engine {
    request: u64,
    probing: bool,
    /// What the last look found; `None` until it answers or after something changed.
    local: Option<Local>,
    /// The playback position of that look.
    looked_at: f64,
}

/// How far the playback goes on before little free memory is looked at again, in seconds.
const LOOK_AGAIN_SECS: f64 = 5.0;

impl Engine {
    /// A model, a file, a verdict or the choice changed: what is known no longer counts.
    pub fn refresh(&mut self) {
        self.request += 1;
        self.probing = false;
        self.local = None;
    }

    /// The number of a new look, unless one is under way or not needed.
    fn look(&mut self, position: f64) -> Option<u64> {
        if self.local.is_some() || self.probing {
            return None;
        }
        self.probing = true;
        self.looked_at = position;
        Some(self.request)
    }

    pub fn found(&mut self, request: u64, local: Local) {
        if self.probing && request == self.request {
            self.probing = false;
            self.local = Some(local);
        }
    }

    /// A run found too little free memory, or a part gone, that the look had seen: as if the look had
    /// said so.
    fn not_now(&mut self, position: f64) {
        self.refresh();
        self.looked_at = position;
        self.local = Some(Local {
            unavailable: true,
            ready: false,
            calibrates: false,
            definitive: true,
            passing: true,
        });
    }

    /// What kept it from running may be gone by now: it is to be looked at again. True once for each
    /// stretch of playback, as the memory can be read only by the look itself.
    pub fn may_be_back(&mut self, position: f64) -> bool {
        let passing = self.local.is_some_and(|l| l.unavailable && l.passing);
        let back = passing && (position - self.looked_at).abs() >= LOOK_AGAIN_SECS;
        if back {
            self.refresh();
        }
        back
    }

    #[cfg(test)]
    pub fn request(&self) -> u64 {
        self.request
    }

    /// It can start without a download or a question.
    pub fn ready(&self) -> bool {
        self.local.is_some_and(|l| l.ready && !l.unavailable)
    }
}

/// The offer that is on screen.
#[derive(Debug)]
struct Offer {
    id: u64,
    /// The file load and the subtitle it was made for.
    file: u64,
    path: String,
    source: Option<Shown>,
    /// The application was told to close it.
    withdrawn: bool,
}

/// How a run ended.
#[derive(Debug, Clone, Copy)]
pub(super) struct Ending {
    pub outcome: TOutcome,
    pub silent: bool,
    /// The user stopped it.
    pub stopped: bool,
}

#[derive(Debug, Default)]
pub(super) struct Automatic {
    pub engine: Engine,
    file: FileState,
    /// Files the user said No to, until the application closes.
    declined: HashSet<String>,
    offer: Option<Offer>,
    next_offer: u64,
    /// The user opted in and the engine is being set up, or the first run is on its way.
    enabling: bool,
    /// Counts the starts and ends of an opt-in, so that a run can tell whether its own is current.
    opt_in: u64,
    /// How often this opt-in met a start that found the computer not ready: it looks again once, not
    /// for ever.
    not_ready: u8,
    /// This opt-in read the hardware again because the card was not known for sure.
    reread: bool,
    /// The automatic run in progress, and the opt-in it was started under, if any.
    run: Option<(u64, Option<u64>)>,
    reached_translation: bool,
    /// The original subtitles are hidden until the translation shows.
    waiting: bool,
    /// They are not hidden only because another file was asked for: if that is refused, the translation is
    /// shown as if they had stayed hidden.
    interrupted: bool,
    user_chose: UserChose,
    covered: Vec<(f64, f64)>,
    request: u64,
    lookup: CacheLookup<(Option<Shown>, String)>,
    /// The source of a partial translation that is shown: the rest is translated from it.
    resume: Option<Shown>,
}

impl Automatic {
    /// Another load: nothing decided for the one before counts, but for the files declined.
    pub fn file_loaded(&mut self, path: Option<&str>) {
        self.file = FileState {
            declined: path.is_some_and(|p| self.declined.contains(p)),
            ..FileState::default()
        };
        self.user_chose = UserChose::default();
        self.covered.clear();
        self.reached_translation = false;
        self.interrupted = false;
        self.lookup = CacheLookup::default();
        self.look_again();
        self.engine.refresh();
    }

    /// What is saved for the subtitles shown is to be looked for again.
    pub fn look_again(&mut self) {
        self.request += 1;
        self.lookup.recheck();
        self.resume = None;
    }

    /// Another file is asked for.
    pub fn interrupt(&mut self) {
        self.interrupted |= self.waiting;
    }

    pub fn lookup_abandoned(&mut self, request: u64) {
        if self.request == request && self.lookup.pending() {
            self.lookup.abandon();
        }
    }

    /// The user opted in (the switch of the settings or the offer).
    fn opt_in_begins(&mut self) {
        self.opt_in += 1;
        self.enabling = true;
        self.not_ready = 0;
        self.reread = false;
    }

    /// The opt-in is over, whatever the reason; a run of an earlier one no longer owns it.
    pub fn opt_in_ends(&mut self) {
        self.opt_in += 1;
        self.enabling = false;
        self.resume = None;
    }

    #[cfg(test)]
    pub fn request(&self) -> u64 {
        self.request
    }

    /// Nothing is waited for but an answer of the user.
    #[cfg(test)]
    pub fn at_rest(&self) -> bool {
        !self.lookup.pending() && !self.engine.probing && self.run.is_none() && !self.waiting
    }

    #[cfg(test)]
    pub fn is_enabling(&self) -> bool {
        self.enabling
    }

    #[cfg(test)]
    pub fn file(&self) -> FileState {
        self.file
    }

    pub fn runs(&self, session: u64) -> bool {
        self.run.is_some_and(|(s, _)| s == session)
    }

    pub fn user_chose(&self) -> UserChose {
        self.user_chose.clone()
    }

    pub fn covered(&mut self, session: u64, ranges: Vec<(f64, f64)>) {
        if self.runs(session) {
            self.covered = ranges;
        }
    }

    /// The run `session` has text: whether its track is selected. Only the text of a worker says that
    /// an opt-in succeeded; an answer of the player can also belong to a saved partial translation.
    pub fn track_produced(&mut self, session: u64) -> bool {
        let Some((_, opt_in)) = self.run.filter(|(s, _)| *s == session) else {
            return true;
        };
        if opt_in == Some(self.opt_in) {
            self.enabling = false;
        }
        let waited = self.waiting || self.interrupted;
        select_produced(self.file, waited, self.reached_translation)
    }
}

impl Controller {
    // ----- the option and the offer

    pub(super) fn automatic_option(&mut self, on: bool, a: &mut Actions) {
        if on {
            self.opt_in(a);
        } else {
            self.auto.opt_in_ends();
            self.save(Change::TranslateAuto(false), a);
            a.push(Action::RefreshSettings);
        }
    }

    /// The option goes on: the engine is set up if it has to be, and what is shown is translated.
    fn opt_in(&mut self, a: &mut Actions) {
        self.withdraw_question(false, a);
        self.save(Change::TranslateAuto(true), a);
        a.push(Action::RefreshSettings);
        self.auto.opt_in_begins();
        self.auto.file.asked = true;
    }

    /// The option goes off again by itself: a refusal, or a computer that cannot do it.
    fn opt_out(&mut self, a: &mut Actions) {
        self.automatic_option(false, a);
    }

    fn offer(&mut self, language: String, target: String, a: &mut Actions) {
        let Some(path) = self.media.as_ref().map(|m| m.path.clone()) else {
            return;
        };
        self.auto.next_offer += 1;
        let id = self.auto.next_offer;
        self.auto.file.asked = true;
        self.auto.offer = Some(Offer {
            id,
            file: self.file,
            path,
            source: self.shown(),
            withdrawn: false,
        });
        a.push(Action::AskAutomatic {
            id,
            source: language,
            target,
        });
    }

    /// The offer on screen no longer applies: its dialog closes and the answer counts for nothing.
    /// `ask_again`: the subtitles it was about are not the ones shown, so it may come again for those.
    pub(super) fn withdraw_question(&mut self, ask_again: bool, a: &mut Actions) {
        let Some(offer) = self.auto.offer.as_mut() else {
            return;
        };
        if ask_again {
            self.auto.file.asked = false;
        }
        if !std::mem::replace(&mut offer.withdrawn, true) {
            a.push(Action::WithdrawQuestion { id: offer.id });
        }
    }

    /// The offer to translate is on screen, or closing.
    pub(super) fn offers(&self) -> bool {
        self.auto.offer.is_some()
    }

    pub(super) fn question_answered(&mut self, id: u64, yes: bool, never: bool, a: &mut Actions) {
        let Some(offer) = self.auto.offer.take_if(|o| o.id == id) else {
            return;
        };
        // Taken back: nothing is declined, enabled or remembered, and what is shown now may be asked
        // about.
        if offer.withdrawn {
            return;
        }
        let current = offer.file == self.file && offer.source == self.shown();
        if yes && current {
            self.opt_in(a);
            return;
        }
        if never && !yes {
            self.save(Change::TranslateNeverAsk, a);
        }
        if current {
            self.auto.file.declined = true;
            self.auto.declined.insert(offer.path);
        } else if !self.settings.translate_auto {
            // What was asked about is not what is open now: the question may come again for it.
            self.auto.file.asked = false;
        }
    }

    // ----- the user

    /// The viewer picks a subtitle (menu, key, list). It is not shown yet, so the offer cannot be
    /// compared with it.
    pub(super) fn user_chose_subtitle(&mut self, a: &mut Actions) {
        self.withdraw_question(true, a);
        self.generated.leave_unselected();
        self.translated.leave_unselected();
        self.user_took_over(false, a);
        self.now.choosing = true;
    }

    /// The user took the subtitles into their own hands (a track picked, a run stopped): nothing is
    /// selected or restarted for this file any more.
    pub(super) fn user_took_over(&mut self, stopped: bool, a: &mut Actions) {
        let auto = &mut self.auto;
        if !takes_over(auto.file, auto.waiting, auto.run.is_some(), stopped) {
            auto.look_again();
            return;
        }
        auto.file.took_over = true;
        auto.user_chose.set();
        auto.resume = None;
        self.show_original(a);
    }

    /// The original subtitles come back, if they were hidden.
    pub(super) fn show_original(&mut self, a: &mut Actions) {
        if std::mem::take(&mut self.auto.waiting) {
            a.push(Action::Player(PlayerWork::ShowSubtitles(true)));
        }
    }

    // ----- the engine

    pub(super) fn probe_engine(&mut self, a: &mut Actions) {
        if let Some(request) = self.auto.engine.look(self.now.position) {
            a.push(Action::Work(Work::ProbeEngine {
                request,
                choice: self.settings.translation_choice,
                verdicts: self.verdicts(),
            }));
        }
    }

    // ----- the decision

    /// The file that plays here is the loaded one, on a disk of this computer.
    fn available(&self) -> bool {
        self.playing_here() && !self.casting && self.media.as_ref().is_some_and(|m| m.local)
    }

    fn need(&self, target: &str, available: bool) -> Need {
        let selected = self.selected_subtitle();
        let tracks = self.media.iter().flat_map(|m| &m.tracks);
        let language = |t: &Track| self.subtitle_language(t).map(str::to_string);
        Need {
            selected_lang: selected.and_then(language),
            selected_is_text: selected
                .is_some_and(|t| !crate::speech::source::is_image_codec(t.codec.as_deref())),
            other_langs: tracks
                .filter(|t| t.kind == TrackKind::Subtitle && Some(t.id) != self.now.subtitle)
                .map(language)
                .collect(),
            target: target.to_string(),
            available,
        }
    }

    /// Decides what to do now: nothing, look for a saved translation, look at the engine, ask, or
    /// start. Called after every change; the cheap answers come first.
    pub(super) fn check(&mut self, a: &mut Actions) {
        // The player can select the new track before it is known as the generated one.
        // A run of this feature would end the one of another that is using the models. The
        // surroundings that free them call this again.
        if self.abilities.measuring
            || self.models_in_use
            || self.loading
            || self.now.choosing
            || self.translation.is_some()
            || self.generated.adding()
            || self.deleting != Deleting::No
        {
            return;
        }
        let file = self.auto.file;
        if !self.auto.enabling && (file.took_over || file.started) {
            return;
        }
        let available = self.available();
        let enabling = may_setup(self.auto.enabling, self.casting);
        if !available && !enabling {
            return;
        }
        let target = self.target();
        let key = self.auto.lookup.key();
        if key.is_some_and(|(_, known)| *known != target) {
            self.auto.resume = None;
        }
        let need = self.need(&target, available);
        let mut source = self.auto.resume.clone();
        if available {
            let shown = self.shown();
            if self.auto.lookup.set_key((shown.clone(), target.clone())) {
                self.auto.request += 1;
            }
            let translated = self.translated.is(self.now.subtitle);
            if need.selected_is_text && source.is_none() && !translated {
                source = shown;
                if let Some(shown) = source.clone()
                    && self.auto.lookup.needs_check()
                {
                    self.look_up_translation(shown, target, a);
                    return;
                }
            }
            if self.auto.lookup.pending() {
                return;
            }
        }
        if source.is_none() && !enabling {
            return;
        }
        // The translated track may still be on its way, absent from the list of the player.
        let cached = self.translated.present()
            && self.translated.latest().is_some_and(|e| e.target == target);
        let resumes = self.auto.resume.is_some();
        let needed = need_with_cache(&need, cached, resumes, self.settings.translate_auto);
        if !needed && !enabling {
            return;
        }
        // With the option off there is only the offer, and none is left to make: whatever the engine
        // is, nothing follows.
        let settled = self.settings.translate_never_ask || file.asked || file.declined;
        if !enabling && !self.settings.translate_auto && settled {
            return;
        }
        self.probe_engine(a);
        // Unknown is not unavailable: nothing starts or is asked before the engine is known.
        let Some(local) = self.auto.engine.local else {
            return;
        };
        if enabling {
            if local.unavailable && !local.definitive && !self.auto.reread {
                self.auto.reread = true;
                self.auto.engine.refresh();
                self.probe_engine(a);
            } else if needed && !file.took_over {
                if source.is_some() {
                    self.start_automatic(source, target, a);
                }
            } else if !self.auto.engine.ready() {
                self.start_automatic(None, target, a);
            } else {
                self.auto.enabling = false;
            }
            return;
        }
        let inputs = Inputs {
            needed,
            unavailable: local.unavailable,
            option_on: self.settings.translate_auto,
            never_ask: self.settings.translate_never_ask,
            engine_ready: self.auto.engine.ready(),
            dialog_open: self.auto.offer.is_some() || self.panel_open || self.may_be_asking(),
            running: false,
            file,
        };
        match decide(&inputs) {
            AutoAction::Nothing => {}
            AutoAction::Ask => self.offer(need.selected_lang.unwrap_or_default(), target, a),
            AutoAction::Start => {
                self.start_automatic(source, target, a);
            }
        }
    }

    /// A question about the models may be on screen, or about to be.
    fn may_be_asking(&self) -> bool {
        self.generation
            .as_ref()
            .is_some_and(|run| run.phase == Phase::Preparing)
    }

    // ----- the saved translation

    fn look_up_translation(&mut self, source: Shown, target: String, a: &mut Actions) {
        let Some(media) = &self.media else {
            return;
        };
        self.auto.request += 1;
        self.auto.lookup.start();
        let mut lookup = TranslationLookup {
            request: self.auto.request,
            path: media.path.clone(),
            duration: media.duration,
            target,
            source_tag: String::new(),
        };
        a.push(match source {
            Shown::Generated(key) => {
                lookup.source_tag = key;
                Action::Work(Work::LookUpTranslation(lookup))
            }
            Shown::Track(track) => Action::Player(PlayerWork::FindSaved {
                file: self.file,
                track,
                lookup,
            }),
        });
    }

    pub(super) fn saved_translation_found(
        &mut self,
        request: u64,
        target: String,
        srt: Option<PathBuf>,
        complete: bool,
        a: &mut Actions,
    ) {
        if self.auto.request != request || !self.auto.lookup.pending() {
            return;
        }
        self.auto.lookup.finish();
        let source = self.auto.lookup.key().and_then(|(s, _)| s.clone());
        if !self.auto.file.took_over && source != self.shown() {
            self.auto.lookup.recheck();
            return;
        }
        let (Some(srt), Some(original)) = (srt, source) else {
            return;
        };
        let running = self.translation.is_some();
        if retry_cache_hit(self.loading, running, target == self.target()) {
            self.auto.look_again();
            return;
        }
        let select = select_cached(self.settings.translate_auto, self.auto.file) && !self.casting;
        if select && !complete && needs_translation(&self.need(&target, true)) {
            self.auto.resume = Some(original.clone());
        }
        let entry = Translated {
            target,
            original,
            by_hand: false,
        };
        let select = match select {
            true => Select::New,
            false => Select::No,
        };
        self.show_translated(srt, entry, select, a);
    }

    // ----- the run

    /// The option is on and the user did not take over: a translation that had caught up goes on.
    pub(super) fn still_wanted(&self) -> bool {
        self.settings.translate_auto && !self.auto.file.took_over
    }

    /// Starts a translation by itself, of `source` or, without one, only to get the engine ready.
    pub(super) fn start_automatic(
        &mut self,
        source: Option<Shown>,
        target: String,
        a: &mut Actions,
    ) {
        let setup_only = source.is_none();
        let allowed = match setup_only {
            true => may_setup(self.auto.enabling, self.casting),
            false => self.available(),
        };
        if self.loading || !allowed {
            return;
        }
        // A run that measures the processor first is not silent: a too slow one is told to the user.
        let calibrates = self.auto.engine.local.is_some_and(|l| l.calibrates);
        let how = Start {
            source,
            silent: (!self.auto.enabling || self.auto.engine.ready()) && !calibrates,
            announced: false,
            measure: false,
        };
        let Some(session) = self.begin_translation(how, target, a) else {
            self.auto.enabling = false;
            return;
        };
        let opt_in = self.auto.enabling.then_some(self.auto.opt_in);
        self.auto.run = Some((session, opt_in));
        self.auto.covered.clear();
        self.auto.interrupted = false;
        if !setup_only {
            self.auto.file.started = true;
            self.auto.resume = None;
        }
    }

    pub(super) fn automatic_phase(&mut self, session: u64, phase: TPhase, a: &mut Actions) {
        let setup_only = self.translation.as_ref().is_some_and(|t| t.setup_only());
        if !self.auto.runs(session)
            || phase != TPhase::Translating
            || setup_only
            || self.auto.reached_translation
        {
            return;
        }
        self.auto.reached_translation = true;
        if self.auto.file.took_over || self.translated.present() {
            return;
        }
        if self.loading {
            self.auto.interrupted = true;
        } else {
            self.auto.waiting = true;
            a.push(Action::Player(PlayerWork::ShowSubtitles(false)));
        }
    }

    /// The translated track was added, or could not be: the original comes back unless a run still
    /// has text to bring.
    pub(super) fn translation_added(&mut self, id: Option<i64>, a: &mut Actions) {
        let shown = self.shown();
        if self.auto.offer.as_ref().is_some_and(|o| o.source != shown) {
            self.withdraw_question(true, a);
        }
        if id.is_some() || self.auto.run.is_none() {
            self.show_original(a);
        }
    }

    /// The run `session` is over. True when it was the automatic one: then its end decides about the
    /// opt-in it was started under, and about no other (the option may have been turned off and on
    /// again meanwhile).
    pub(super) fn automatic_ended(
        &mut self,
        session: u64,
        ending: Ending,
        a: &mut Actions,
    ) -> bool {
        let Some((_, opt_in)) = self.auto.run.take_if(|(s, _)| *s == session) else {
            return false;
        };
        let Ending {
            outcome,
            silent,
            stopped,
        } = ending;
        let owner = self.auto.enabling && opt_in == Some(self.auto.opt_in);
        self.auto.reached_translation = false;
        // A short translation can finish before the player answers its first swap.
        let finished = matches!(outcome, TOutcome::Complete | TOutcome::UpTo);
        if !finished || !self.translated.present() {
            self.show_original(a);
        }
        let known = self.auto.engine.local;
        match enable_result(owner, outcome, stopped) {
            // The card may still turn up: the opt-in ends, the option stays.
            EnableResult::Disable
                if outcome == TOutcome::Declined
                    && known.is_some_and(|l| l.unavailable && !l.definitive) =>
            {
                self.auto.enabling = false;
            }
            EnableResult::Disable => self.opt_out(a),
            // A run that is not silent has told the user why. A silent one found something gone that
            // was there a moment ago: that is looked at once more.
            EnableResult::Pending if outcome == TOutcome::NotReady => {
                self.auto.not_ready += 1;
                if !silent || self.auto.not_ready > 1 {
                    self.auto.enabling = false;
                }
            }
            EnableResult::Pending => {}
            // A run of the option already on that found the processor too slow turns the option off, as
            // an opt-in does.
            EnableResult::Done
                if too_slow_turns_option_off(outcome, self.settings.translate_auto) =>
            {
                self.opt_out(a);
            }
            EnableResult::Done => self.auto.enabling &= !owner,
        }
        // What the last look said about the engine is not true, or not any more.
        if outcome == TOutcome::NotReady && silent && opt_in.is_none() {
            // Nobody asked for this one, and nobody was told: it starts again when the engine can.
            self.auto.file.started = false;
            self.auto.engine.not_now(self.now.position);
        } else if matches!(outcome, TOutcome::NotReady | TOutcome::TooSlow)
            || (outcome == TOutcome::Complete && !self.auto.engine.ready())
        {
            self.auto.engine.refresh();
        }
        true
    }

    // ----- the indicator

    /// The indicator shows while an automatic run is under way and what is being watched has no
    /// translation yet.
    pub(super) fn sync_working(&mut self, a: &mut Actions) {
        let auto = &self.auto;
        let working = !self.loading
            && self.media.is_some()
            && feedback_active(auto.reached_translation, auto.file)
            && !position_covered(&auto.covered, self.now.position);
        if working != self.working {
            self.working = working;
            a.push(Action::Working(working));
        }
    }
}
