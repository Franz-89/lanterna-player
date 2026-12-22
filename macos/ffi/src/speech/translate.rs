//! The words of a local translation run on the Mac.

use std::path::Path;

use lanterna_core::speech::catalog::{self, Component};

use super::logic;
use super::models::Why;
use crate::strings::{self, Key};

/// Why local translation cannot run on this Mac, in the user's words.
pub fn unavailable_reason_text(why: Why) -> String {
    let reason = match why {
        Why::NoAppleChip => strings::text(Key::TranslationNeedsAppleChip).to_string(),
        Why::NeedsMemory { ram_gib } => {
            strings::text_with(Key::TranslationNeedsGpu, &[("size", &ram_gib.to_string())])
        }
    };
    strings::text_with(Key::TranslationUnavailable, &[("reason", &reason)])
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
pub fn confirm_text(components: &[&Component], folder: &Path) -> String {
    let items: Vec<String> = components
        .iter()
        .map(|c| {
            let name = match c.id {
                id if id == catalog::HY_MT3_ACCURATE.id => Key::TranslationComponentModelAccurate,
                id if id == catalog::HY_MT3_LIGHT.id => Key::TranslationComponentModelLight,
                _ => Key::TranslationComponentEngine,
            };
            strings::text_with(
                Key::SpeechDownloadItem,
                &[
                    ("name", strings::text(name)),
                    ("size", &catalog::megabytes(c.size).to_string()),
                ],
            )
        })
        .collect();
    let total = catalog::megabytes(catalog::total_bytes(components)).to_string();
    let mut text = strings::text_with(
        Key::TranslationConfirmDownload,
        &[
            ("items", &items.join("\n")),
            ("total", &total),
            ("folder", &folder.to_string_lossy()),
        ],
    );
    if !catalog::legacy_translation_files(folder).is_empty() {
        let size = catalog::megabytes(catalog::legacy_translation_bytes(folder)).to_string();
        text.push('\n');
        text.push_str(&strings::text_with(
            Key::TranslationConfirmDeleteOld,
            &[("size", &size)],
        ));
    }
    text
}

#[cfg(test)]
mod tests;
