//! Decisions for automatic subtitle translation that need no window, process or disk.

use lanterna_core::speech::TranslationModel;

use super::logic::is_local_file;
use super::{TFail, TOutcome, TPhase};

use lanterna_core::speech::auto_translate as shared;
pub use lanterna_core::speech::auto_translate::{
    Answer, AutoAction, CacheLookup, EnableResult, FileState, FollowAction, Inputs, Need, answer,
    decide, feedback_active, follow_action, may_setup, need_with_cache, needs_translation,
    position_covered, retry_cache_hit, select_cached, select_produced, takes_over,
};

/// Whether the translation engine can start without a download or a prompt: `model` is the model the
/// settings and this Mac's memory pick (`None` when the Mac cannot translate locally), `missing` whether
/// its files, or the engine's, are not all on the disk.
pub fn engine_ready(model: Option<TranslationModel>, missing: bool) -> bool {
    model.is_some() && !missing
}

/// Only an explicit opt-in can authorize a setup or a download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnableAction {
    /// This Mac cannot translate locally: say why and turn the option off.
    Unavailable,
    /// Translate, downloading what is missing (the run asks first).
    Start,
}

pub fn enable_action(model: Option<TranslationModel>) -> EnableAction {
    if model.is_some() {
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
