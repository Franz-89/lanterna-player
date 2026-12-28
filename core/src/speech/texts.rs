//! The sentences of a generation or a local translation run that carry values: why it cannot start, the
//! question before a download and the warning after a slow calibration. The words come from the shared translation files
//! through the app's [`Lookup`]; the rules (which reason, which size, how a number is written) are here.

use std::path::Path;

use super::catalog::{self, Component, ComponentKind};
use super::model_policy::{CpuReason, Why};
use crate::common::messages::{Lookup, Word, format_gib, format_one_decimal};
use crate::common::text::{TemplateMode, format_template};

fn fill(text: Lookup, word: Word, values: &[(&str, &str)]) -> String {
    format_template(text(word), values, TemplateMode::SinglePass)
}

/// The reason a translation model cannot run here, as a phrase ("needs 5.5 GB of graphics memory").
pub fn why_reason(text: Lookup, why: Why) -> String {
    match why {
        Why::NeedsGpu { gib_needed } => needs_gpu_reason(text, gib_needed),
        Why::Cpu(CpuReason::NoAvx2) => text(Word::TranslationCpuNoAvx2).to_string(),
        Why::Cpu(CpuReason::FewProcessors) => text(Word::TranslationCpuFewProcessors).to_string(),
        Why::Cpu(CpuReason::LittleRam) => text(Word::TranslationCpuLittleRam).to_string(),
        Why::Cpu(CpuReason::LowFreeRam) => text(Word::TranslationCpuLowFreeRam).to_string(),
        Why::TooSlow => text(Word::TranslationTooSlowReason).to_string(),
    }
}

/// "Needs N GB", with the size written in the language's decimal separator.
pub fn needs_gpu_reason(text: Lookup, gib_needed: f32) -> String {
    fill(
        text,
        Word::TranslationNeedsGpu,
        &[("size", &format_gib(text, gib_needed))],
    )
}

/// The sentence that tells local translation is not available, with the reason.
pub fn unavailable(text: Lookup, reason: &str) -> String {
    fill(text, Word::TranslationUnavailable, &[("reason", reason)])
}

/// [`unavailable`] for a [`Why`].
pub fn unavailable_reason(text: Lookup, why: Why) -> String {
    unavailable(text, &why_reason(text, why))
}

/// The warning that the processor calibration took `secs` against a limit of `limit` seconds.
pub fn calibration_slow(text: Lookup, secs: f64, limit: f64, model_bytes: u64) -> String {
    fill(
        text,
        Word::TranslationCalibrationSlow,
        &[
            ("secs", &format_one_decimal(text, secs)),
            ("limit", &(limit.round() as u64).to_string()),
            ("size", &catalog::megabytes(model_bytes).to_string()),
        ],
    )
}

/// The name a download list gives a component of the local translation: the engine, or the accurate or
/// the light model.
fn component_word(component: &Component) -> Word {
    match component.kind {
        ComponentKind::TranslationEngine | ComponentKind::Engine => {
            Word::TranslationComponentEngine
        }
        _ if component.id == catalog::HY_MT3_ACCURATE.id => Word::TranslationComponentModelAccurate,
        _ => Word::TranslationComponentModelLight,
    }
}

/// The name a download list gives a component of the recognition: the engine, or the accurate or the fast
/// model.
fn recognition_word(component: &Component) -> Word {
    match component.kind {
        ComponentKind::Engine => Word::SpeechComponentEngine,
        _ if component.id == catalog::WHISPER_TURBO.id => Word::SpeechComponentModelAccurate,
        _ => Word::SpeechComponentModelFast,
    }
}

/// `question` about a download: the parts with their sizes, the total and the folder.
fn confirm(
    text: Lookup,
    question: Word,
    name: impl Fn(&Component) -> Word,
    components: &[&Component],
    folder: &Path,
) -> String {
    let items: Vec<String> = components
        .iter()
        .map(|component| {
            fill(
                text,
                Word::SpeechDownloadItem,
                &[
                    ("name", text(name(component))),
                    ("size", &catalog::megabytes(component.size).to_string()),
                ],
            )
        })
        .collect();
    let total = catalog::megabytes(catalog::total_bytes(components)).to_string();
    fill(
        text,
        question,
        &[
            ("items", &items.join("\n")),
            ("total", &total),
            ("folder", &folder.to_string_lossy()),
        ],
    )
}

/// What the confirmation of the recognition download says: `question` with the parts, the total and
/// the folder.
pub fn confirm_recognition(
    text: Lookup,
    question: Word,
    components: &[&Component],
    folder: &Path,
) -> String {
    confirm(text, question, recognition_word, components, folder)
}

/// [`confirm_download`] for who leaves an old model where it is.
pub fn confirm_download_keeping_old(
    text: Lookup,
    question: Word,
    components: &[&Component],
    folder: &Path,
) -> String {
    confirm(text, question, component_word, components, folder)
}

/// What the confirmation of the local translation download says: `question` with the parts, the total
/// and the folder, and a note about deleting the old model when one is on disk.
pub fn confirm_download(
    text: Lookup,
    question: Word,
    components: &[&Component],
    folder: &Path,
) -> String {
    let mut message = confirm_download_keeping_old(text, question, components, folder);
    if !catalog::legacy_translation_files(folder).is_empty() {
        let size = catalog::megabytes(catalog::legacy_translation_bytes(folder)).to_string();
        message.push('\n');
        message.push_str(&fill(
            text,
            Word::TranslationConfirmDeleteOld,
            &[("size", &size)],
        ));
    }
    message
}

#[cfg(test)]
mod tests;
