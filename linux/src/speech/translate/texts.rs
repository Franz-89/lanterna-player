//! The texts of a translation run: the reasons it cannot start, the question before a download and the messages of the calibration.

use super::*;

/// The words that say why local translation cannot run on this computer.
pub fn unavailable_reason_text(why: Why) -> String {
    lanterna_core::speech::texts::unavailable_reason(&i18n::word, why)
}

/// What the offer to delete the model of a too slow processor says.
pub fn calibration_slow_text(secs: f64, limit: f64, model_bytes: u64) -> String {
    lanterna_core::speech::texts::calibration_slow(&i18n::word, secs, limit, model_bytes)
}

/// What the confirmation of the local model says: the parts, the total, the folder, and a note
/// about deleting the old model when one is on disk.
pub fn confirm_text(question: Word, components: &[&Component], folder: &Path) -> String {
    lanterna_core::speech::texts::confirm_download(&i18n::word, question, components, folder)
}
