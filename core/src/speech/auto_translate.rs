//! The decisions of automatic subtitle translation that need no window, process or disk: whether an
//! existing subtitle needs translating, whether to ask the user or start silently, how an answer
//! applies to the current file, when a cached result can take over and when a cache lookup is made
//! again. What depends on the application (how ready the local engine is, the words of its worker
//! outcomes) stays in each application, which feeds the results in as plain values.

use super::lang::is_same_language;
use super::planner::GAP_EPS;
use super::run::{TFail, TOutcome};

/// What the local translation engine looks like on this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Local {
    /// It cannot translate here at all (no engine to be had, or no model fits the hardware).
    pub unavailable: bool,
    /// It can start without a download: the engine and the model are installed and, on the
    /// processor, the processor check did not fail.
    pub ready: bool,
    /// The next run checks the processor first (processor path, no verdict yet).
    pub calibrates: bool,
    /// The graphics card is known for sure: without it "unavailable" may be wrong.
    pub definitive: bool,
}

/// A trimmed subtitle language tag, if it names a known language.
pub fn known_language(tag: Option<&str>) -> Option<&str> {
    let tag = tag?.trim();
    (!tag.is_empty()
        && !["und", "mis", "mul", "zxx"]
            .iter()
            .any(|unknown| tag.eq_ignore_ascii_case(unknown)))
    .then_some(tag)
}

/// The selected subtitle and alternatives for the current file.
#[derive(Debug, Clone)]
pub struct Need {
    /// Language of the subtitle track being shown.
    pub selected_lang: Option<String>,
    /// Whether the shown track has text that can be translated.
    pub selected_is_text: bool,
    /// Languages of all other subtitle tracks, including generated and translated ones.
    pub other_langs: Vec<Option<String>>,
    /// The desired subtitle language.
    pub target: String,
    /// Whether the file is local and playback is on this computer.
    pub available: bool,
}

/// Whether the file needs a translation into the target language.
pub fn needs_translation(need: &Need) -> bool {
    need.available
        && need.selected_is_text
        && known_language(need.selected_lang.as_deref())
            .is_some_and(|lang| !is_same_language(lang, &need.target))
        && !need
            .other_langs
            .iter()
            .filter_map(|lang| known_language(lang.as_deref()))
            .any(|lang| is_same_language(lang, &need.target))
}

/// The automatic translation decisions already made for this file load.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct FileState {
    /// The question was shown.
    pub asked: bool,
    /// The user answered No to the question.
    pub declined: bool,
    /// The user picked a track by hand or stopped the run.
    pub took_over: bool,
    /// An automatic run was started.
    pub started: bool,
}

/// What automatic translation should do at the current state change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoAction {
    /// Leave playback as it is.
    Nothing,
    /// Ask whether to enable automatic translation.
    Ask,
    /// Begin an automatic translation.
    Start,
}

/// Current playback, settings and file state for an automatic translation decision.
#[derive(Debug, Clone, Copy)]
pub struct Inputs {
    /// Whether the selected subtitle needs translation.
    pub needed: bool,
    /// Whether local translation is known to be unavailable on this computer.
    pub unavailable: bool,
    /// Whether automatic translation is enabled.
    pub option_on: bool,
    /// Whether the user chose not to be asked again.
    pub never_ask: bool,
    /// Whether the local engine and model are installed and usable without setup.
    pub engine_ready: bool,
    /// Whether another dialog is open.
    pub dialog_open: bool,
    /// Whether a translation is already running.
    pub running: bool,
    /// Decisions already made for this file load.
    pub file: FileState,
}

/// Chooses whether to ask, start a run, or leave playback as it is.
pub fn decide(i: &Inputs) -> AutoAction {
    if !i.needed || i.unavailable || i.file.took_over || i.running {
        return AutoAction::Nothing;
    }
    if i.option_on {
        return if i.engine_ready && !i.file.started {
            AutoAction::Start
        } else {
            AutoAction::Nothing
        };
    }
    if i.never_ask || i.file.asked || i.file.declined || i.dialog_open {
        AutoAction::Nothing
    } else {
        AutoAction::Ask
    }
}

/// Whether the playback position is within a covered range, allowing for the planner's tolerance.
pub fn position_covered(covered: &[(f64, f64)], position: f64) -> bool {
    covered
        .iter()
        .any(|&(start, end)| position >= start - GAP_EPS && position <= end + GAP_EPS)
}

/// A cached track suppresses the question even before mpv reports the new track list.
/// A partial translation can still resume from its original source.
pub fn need_with_cache(need: &Need, cached: bool, resume: bool, option_on: bool) -> bool {
    if resume {
        need.available && option_on
    } else {
        !cached && needs_translation(need)
    }
}

/// The opt-in may set the engine up without a file to translate, but not while casting.
pub fn may_setup(enabling: bool, casting: bool) -> bool {
    enabling && !casting
}

pub fn feedback_active(reached_translation: bool, file: FileState) -> bool {
    reached_translation && !file.took_over
}

pub fn select_produced(file: FileState, waiting: bool, reached_translation: bool) -> bool {
    !file.took_over && (waiting || !reached_translation)
}

pub fn takes_over(file: FileState, waiting: bool, automatic: bool, stopped: bool) -> bool {
    stopped || waiting || file.started || automatic
}

#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    Enable,
    No {
        decline_file: bool,
        never_ask: bool,
    },
    /// The question was about another file or subtitle than the current one: only a ticked "never
    /// ask again" survives; the choice itself is not applied to what is open now.
    Stale {
        never_ask: bool,
    },
    /// The question was taken back because it no longer applies: nothing is declined, enabled or remembered.
    Withdrawn,
}

/// `current`: the question was asked for the file load and the subtitle that are selected now.
/// `withdrawn`: the question was closed by the application, not answered by the user.
pub fn answer(yes: bool, never: bool, current: bool, withdrawn: bool) -> Answer {
    if withdrawn {
        Answer::Withdrawn
    } else if !current {
        Answer::Stale {
            never_ask: !yes && never,
        }
    } else if yes {
        Answer::Enable
    } else {
        Answer::No {
            decline_file: true,
            never_ask: never,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum EnableResult {
    /// The opt-in is undone: the option goes off again.
    Disable,
    /// The run was cut short without a refusal: the opt-in goes on.
    Pending,
    Done,
}

/// How the end of a run decides about the opt-in it was started under (`owner`); `stopped`: the user
/// stopped it.
pub fn enable_result(owner: bool, outcome: TOutcome, stopped: bool) -> EnableResult {
    match outcome {
        _ if !owner => EnableResult::Done,
        TOutcome::Declined | TOutcome::TooSlow | TOutcome::Failed(TFail::Download(_)) => {
            EnableResult::Disable
        }
        TOutcome::Cancelled if stopped => EnableResult::Disable,
        // Not ready is no refusal: the opt-in goes on and the window looks again.
        TOutcome::Cancelled | TOutcome::NotReady => EnableResult::Pending,
        _ => EnableResult::Done,
    }
}

/// Whether the end of a run that no opt-in owns turns the option off: a too slow processor found by
/// the check of the option already on. Debug overrides play no part: this always happens.
pub fn too_slow_turns_option_off(outcome: TOutcome, option_on: bool) -> bool {
    outcome == TOutcome::TooSlow && option_on
}

pub fn retry_cache_hit(loading: bool, running: bool, same_target: bool) -> bool {
    loading || running || !same_target
}

#[derive(Debug, Default, PartialEq, Eq)]
enum LookupStatus {
    #[default]
    Unchecked,
    Pending,
    Checked,
    Exhausted,
}

/// A cache check and its retry budget for the current source and target of a file load.
#[derive(Debug)]
pub struct CacheLookup<K> {
    key: Option<K>,
    status: LookupStatus,
    retried: bool,
}

impl<K> Default for CacheLookup<K> {
    fn default() -> Self {
        Self {
            key: None,
            status: LookupStatus::Unchecked,
            retried: false,
        }
    }
}

impl<K: PartialEq> CacheLookup<K> {
    pub fn set_key(&mut self, key: K) -> bool {
        if self.key.as_ref() == Some(&key) {
            return false;
        }
        *self = Self {
            key: Some(key),
            ..Self::default()
        };
        true
    }

    pub fn key(&self) -> Option<&K> {
        self.key.as_ref()
    }

    pub fn needs_check(&self) -> bool {
        self.status == LookupStatus::Unchecked
    }

    pub fn pending(&self) -> bool {
        self.status == LookupStatus::Pending
    }

    pub fn start(&mut self) {
        self.status = LookupStatus::Pending;
    }

    pub fn finish(&mut self) {
        self.status = LookupStatus::Checked;
    }

    pub fn recheck(&mut self) {
        if self.status != LookupStatus::Exhausted {
            self.status = LookupStatus::Unchecked;
        }
    }

    pub fn abandon(&mut self) {
        self.status = if std::mem::replace(&mut self.retried, true) {
            LookupStatus::Exhausted
        } else {
            LookupStatus::Unchecked
        };
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum FollowAction {
    Drop,
    Retry,
    Start,
}

pub fn follow_action(option_on: bool, took_over: bool, ready: bool) -> FollowAction {
    if !option_on || took_over {
        FollowAction::Drop
    } else if ready {
        FollowAction::Start
    } else {
        FollowAction::Retry
    }
}

pub fn select_cached(option_on: bool, file: FileState) -> bool {
    option_on && !file.took_over
}

/// Playback is of a local file on this computer, and it is the file the player holds. `is_local`
/// says whether a path names a file on a disk (its spelling depends on the system).
pub fn available(
    has_media: bool,
    casting: bool,
    loaded: Option<&str>,
    playing: Option<&str>,
    is_local: impl Fn(&str) -> bool,
) -> bool {
    has_media && !casting && loaded == playing && loaded.is_some_and(is_local)
}

#[cfg(test)]
mod tests;
