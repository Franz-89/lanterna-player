//! Texts the translation reports: why it is unavailable and what it asks to confirm.

use super::TOutcome;
use crate::speech::models::Why;
use crate::strings;
use lanterna_core::speech::catalog::Component;
use lanterna_core::speech::texts;
use std::path::Path;

/// Human-readable message explaining why local translation cannot run on this PC.
pub fn unavailable_reason_text(why: Why) -> String {
    texts::unavailable_reason(&strings::word, why)
}

/// How a run ends when no plan fits: a lasting reason is a refusal that undoes an opt-in, a passing one
/// (little free memory right now) is only not-ready.
pub(crate) fn unavailable_outcome(why: Why) -> TOutcome {
    if why.is_temporary() {
        TOutcome::NotReady
    } else {
        TOutcome::Declined
    }
}

pub(crate) fn calibration_slow_text(secs: f64, limit: f64, model_bytes: u64) -> String {
    texts::calibration_slow(&strings::word, secs, limit, model_bytes)
}

/// What the confirmation of the local model says: the parts, the total, the folder, and a note
/// about deleting a legacy model when one is on disk.
pub fn confirm_text(components: &[&Component], folder: &Path) -> String {
    texts::confirm_download(&strings::word, components, folder)
}
