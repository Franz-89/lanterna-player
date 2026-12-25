//! The words of a local translation run on the Mac.

use std::path::Path;

use lanterna_core::common::messages::Word;
use lanterna_core::speech::catalog::Component;
use lanterna_core::speech::texts;

use super::logic;
use super::models::Why;
use crate::strings::{self, Key};

/// What this Mac lacks for a translation model.
pub fn reason_text(why: Why) -> String {
    match why {
        Why::NoAppleChip => strings::text(Key::TranslationNeedsAppleChip).to_string(),
        Why::NeedsMemory { ram_gib } => texts::needs_gpu_reason(&strings::word, ram_gib as f32),
    }
}

/// Why local translation cannot run on this Mac, in the user's words.
pub fn unavailable_reason_text(why: Why) -> String {
    texts::unavailable(&strings::word, &reason_text(why))
}

/// The reason a request to the local translation server failed, in the user's language.
pub fn failure_text(fail: logic::TranslateFail) -> String {
    use logic::TranslateFail as F;
    let key = match fail {
        F::Network => Key::TranslationReasonNetwork,
        F::Timeout => Key::TranslationReasonTimeout,
        F::Server(code) => {
            return strings::text_with(
                Key::TranslationReasonServer,
                &[("code", &code.to_string())],
            );
        }
        F::Other => Key::TranslationReasonOther,
    };
    strings::text(key).to_string()
}

/// What the confirmation of the local model says: the parts, the total, the folder, and a note
/// about the old translation model when one is on disk (it is deleted once the new one is verified).
pub fn confirm_text(question: Word, components: &[&Component], folder: &Path) -> String {
    texts::confirm_download(&strings::word, question, components, folder)
}

#[cfg(test)]
mod tests;
