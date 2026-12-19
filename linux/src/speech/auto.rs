//! Decisions for automatic subtitle translation that need no window, process or disk. Same rules
//! as the other applications (the shared decisions are in `lanterna_core::speech::auto_translate`): the
//! local engine is judged from the hardware plan (see
//! [`Local`], [`engine_ready`], [`calibrates_first`]).

use std::path::Path;

use lanterna_core::speech::TranslationChoice;

use super::logic::{self, is_local_file};
use super::models::{self, Capacity, CpuState, Placement, Plan};
use super::translate::LocalPlan;
use super::{TFail, TOutcome, TPhase};

use lanterna_core::speech::auto_translate as shared;
pub use lanterna_core::speech::auto_translate::{
    Answer, AutoAction, CacheLookup, EnableResult, FileState, FollowAction, Inputs, Need, answer,
    decide, feedback_active, follow_action, may_setup, need_with_cache, needs_translation,
    position_covered, retry_cache_hit, select_cached, select_produced, takes_over,
};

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
}

/// Whether the local translation engine can start without a download prompt: a plan exists, its
/// model and engine are installed, and on the processor path the verdict is passed or not yet known
/// (the run then checks the processor first, before translating).
pub fn engine_ready(plan: Option<Plan>, missing: bool, cpu: CpuState) -> bool {
    match plan {
        Some(Plan {
            placement: Placement::Gpu,
            ..
        }) => !missing,
        Some(Plan {
            placement: Placement::Cpu,
            ..
        }) => !missing && cpu.usable(),
        None => false,
    }
}

/// Whether a run on this plan checks the processor first (processor path, verdict not yet known).
pub fn calibrates_first(plan: Option<Plan>, cpu: CpuState) -> bool {
    matches!(
        plan,
        Some(Plan {
            placement: Placement::Cpu,
            ..
        })
    ) && cpu == CpuState::Untested
}

/// Whether the end of a run that no opt-in owns turns the option off: a too slow processor found by
/// the check of the option already on. Debug overrides play no part: this always happens.
pub fn too_slow_turns_option_off(outcome: TOutcome, option_on: bool, shutting_down: bool) -> bool {
    outcome == TOutcome::TooSlow && option_on && !shutting_down
}

/// The state of the local engine from the hardware (`cap`), the model the user chose, where the
/// engine comes from and what is installed in `models`.
pub fn local_state(
    cap: &Capacity,
    choice: TranslationChoice,
    plan: &LocalPlan,
    models: &Path,
) -> Local {
    let nothing = Local {
        unavailable: true,
        ready: false,
        calibrates: false,
    };
    let LocalPlan::Ready { download, .. } = plan else {
        return nothing;
    };
    let Some(chosen) = models::choose(choice, cap) else {
        return nothing;
    };
    let missing =
        !logic::missing_translation_components(models, *download, chosen.model).is_empty();
    Local {
        unavailable: false,
        ready: engine_ready(Some(chosen), missing, cap.cpu),
        calibrates: calibrates_first(Some(chosen), cap.cpu),
    }
}

/// Playback is of a local file on this computer, and it is the file the player holds.
pub fn available(
    has_media: bool,
    casting: bool,
    loaded: Option<&str>,
    playing: Option<&str>,
) -> bool {
    shared::available(has_media, casting, loaded, playing, is_local_file)
}

pub fn begins_feedback(phase: TPhase, setup_only: bool, reached_translation: bool) -> bool {
    phase == TPhase::Translating && !setup_only && !reached_translation
}

/// How the end of a run decides about the opt-in it was started under.
pub fn enable_result(
    enabling: bool,
    outcome: TOutcome,
    stopped: bool,
    shutting_down: bool,
) -> EnableResult {
    if !enabling || shutting_down {
        return EnableResult::Done;
    }
    match outcome {
        TOutcome::Declined | TOutcome::TooSlow | TOutcome::Failed(TFail::Download(_)) => {
            EnableResult::Disable
        }
        TOutcome::Cancelled if stopped => EnableResult::Disable,
        // Not ready is no refusal: the opt-in goes on and the window looks again.
        TOutcome::Cancelled | TOutcome::NotReady => EnableResult::Pending,
        _ => EnableResult::Done,
    }
}

#[cfg(test)]
mod tests;
