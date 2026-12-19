//! Texts the translation reports: why it is unavailable and what it asks to confirm.

use super::TOutcome;
use crate::speech::logic::{self};
use crate::speech::models::{self, Why};
use crate::strings::{self, Key};
use lanterna_core::speech::catalog::{self, Component};
use std::path::Path;

fn format_gib(gib: f32) -> String {
    if (gib - gib.round()).abs() < 0.05 {
        format!("{}", gib.round() as u32)
    } else {
        format!("{gib:.1}")
    }
}

/// Human-readable message explaining why local translation cannot run on this PC.
pub fn unavailable_reason_text(why: Why) -> String {
    let reason = match why {
        Why::Cpu(models::CpuReason::NoAvx2) => strings::text(Key::TranslationCpuNoAvx2).to_string(),
        Why::Cpu(models::CpuReason::FewProcessors) => {
            strings::text(Key::TranslationCpuFewProcessors).to_string()
        }
        Why::Cpu(models::CpuReason::LittleRam) => {
            strings::text(Key::TranslationCpuLittleRam).to_string()
        }
        Why::Cpu(models::CpuReason::LowFreeRam) => {
            strings::text(Key::TranslationCpuLowFreeRam).to_string()
        }
        Why::TooSlow => strings::text(Key::TranslationTooSlowReason).to_string(),
        Why::NeedsGpu { gib_needed } => strings::text_with(
            Key::TranslationNeedsGpu,
            &[("size", &format_gib(gib_needed))],
        ),
    };
    strings::text_with(Key::TranslationUnavailable, &[("reason", &reason)])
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
    let secs_str = format!("{secs:.1}");
    let limit_str = format!("{}", limit.round() as u64);
    let size_str = logic::megabytes(model_bytes).to_string();
    strings::text_with(
        Key::TranslationCalibrationSlow,
        &[
            ("secs", &secs_str),
            ("limit", &limit_str),
            ("size", &size_str),
        ],
    )
}

/// What the confirmation of the local model says: the parts, the total, the folder, and a note
/// about deleting a legacy model when one is on disk.
pub fn confirm_text(components: &[&Component], folder: &Path) -> String {
    let items: Vec<String> = components
        .iter()
        .map(|c| {
            let name = match c.id {
                id if id == catalog::LLAMA_SERVER.id => Key::TranslationComponentEngine,
                id if id == catalog::HY_MT3_ACCURATE.id => Key::TranslationComponentModelAccurate,
                _ => Key::TranslationComponentModelLight,
            };
            strings::text_with(
                Key::SpeechDownloadItem,
                &[
                    ("name", strings::text(name)),
                    ("size", &logic::megabytes(c.size).to_string()),
                ],
            )
        })
        .collect();
    let total = logic::megabytes(logic::total_bytes(components)).to_string();
    let mut text = strings::text_with(
        Key::TranslationConfirmDownload,
        &[
            ("items", &items.join("\n")),
            ("total", &total),
            ("folder", &folder.to_string_lossy()),
        ],
    );
    if !logic::legacy_translation_files(folder).is_empty() {
        let legacy_bytes = logic::legacy_translation_bytes(folder);
        let note = strings::text_with(
            Key::TranslationConfirmDeleteOld,
            &[("size", &logic::megabytes(legacy_bytes).to_string())],
        );
        text.push('\n');
        text.push_str(&note);
    }
    text
}
