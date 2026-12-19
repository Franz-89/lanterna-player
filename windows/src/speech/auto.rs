//! Decisions for automatic subtitle translation that need no window, process or disk.

use super::logic::is_local_file;
use super::models::{CpuState, Placement, Plan, Why};
use super::{TFail, TOutcome, TPhase};

use lanterna_core::speech::auto_translate as shared;
pub use lanterna_core::speech::auto_translate::{
    Answer, AutoAction, CacheLookup, EnableResult, FileState, FollowAction, Inputs, Need, answer,
    decide, feedback_active, follow_action, may_setup, need_with_cache, needs_translation,
    position_covered, retry_cache_hit, select_cached, select_produced, takes_over,
};

/// Whether the local translation engine can start without a download or calibration prompt:
/// a viable plan exists, its model and engine are installed, and on the CPU path the processor
/// verdict is passed or not yet known (the run then calibrates first, before translating).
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

/// Whether a run on this plan calibrates the processor first (CPU path, verdict not yet known).
pub fn calibrates_first(plan: Option<Plan>, cpu: CpuState) -> bool {
    matches!(
        plan,
        Some(Plan {
            placement: Placement::Cpu,
            ..
        })
    ) && cpu == CpuState::Untested
}

/// Only an explicit opt-in can authorize a download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnableAction {
    Wait,
    Unavailable,
    Start,
}

pub fn enable_action(hardware_known: bool, plan: Option<Plan>) -> EnableAction {
    if !hardware_known {
        EnableAction::Wait
    } else if plan.is_some() {
        EnableAction::Start
    } else {
        EnableAction::Unavailable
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

/// What to do when an opt-in finds no plan that fits this PC.
#[derive(Debug, PartialEq, Eq)]
pub enum UnavailableAction {
    /// The graphics card is not known for sure yet: probe again before deciding anything.
    Reprobe,
    /// Nothing lasting is known (little free memory now, or the card still unknown): tell the user,
    /// but leave the option as it is.
    Keep,
    /// The PC cannot do it: turn the option off.
    Disable,
}

pub fn unavailable_action(
    hardware_definitive: bool,
    reprobed: bool,
    why: Why,
) -> UnavailableAction {
    if !hardware_definitive && !reprobed {
        UnavailableAction::Reprobe
    } else if !hardware_definitive || why.is_temporary() {
        UnavailableAction::Keep
    } else {
        UnavailableAction::Disable
    }
}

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

/// Whether the end of a run that no opt-in owns turns the option off: a too slow processor found by the
/// calibration of the option already on. Debug overrides play no part: this always happens.
pub fn too_slow_turns_option_off(outcome: TOutcome, option_on: bool, shutting_down: bool) -> bool {
    outcome == TOutcome::TooSlow && option_on && !shutting_down
}

#[cfg(test)]
mod tests;
