//! Texts the translation reports: why it is unavailable and what it asks to confirm.

use crate::strings;
use lanterna_core::common::messages::Word;
use lanterna_core::speech::catalog::Component;
use lanterna_core::speech::model_policy::Why;
use lanterna_core::speech::texts;
use std::path::Path;

/// Human-readable message explaining why local translation cannot run on this PC.
pub fn unavailable_reason_text(why: Why) -> String {
    texts::unavailable_reason(&strings::word, why)
}

/// What the offer to delete the model of a too slow processor says.
pub(crate) fn calibration_slow_text(secs: f64, limit: f64, model_bytes: u64) -> String {
    texts::calibration_slow(&strings::word, secs, limit, model_bytes)
}

/// What the confirmation of the local model says: the parts, the total, the folder, and a note
/// about deleting a legacy model when one is on disk.
pub fn confirm_text(question: Word, components: &[&Component], folder: &Path) -> String {
    texts::confirm_download(&strings::word, question, components, folder)
}
