//! The texts of a translation run: the reasons it cannot start, the question before a download and the messages of the calibration.

use super::*;

pub(super) fn format_gib(gib: f32) -> String {
    if (gib - gib.round()).abs() < 0.05 {
        format!("{}", gib.round() as u32)
    } else {
        format!("{gib:.1}")
    }
}

/// The words that say why local translation cannot run on this computer.
pub fn unavailable_reason_text(why: Why) -> String {
    let reason = match why {
        Why::Cpu(models::CpuReason::NoAvx2) => i18n::text(Key::TranslationCpuNoAvx2).to_string(),
        Why::Cpu(models::CpuReason::FewProcessors) => {
            i18n::text(Key::TranslationCpuFewProcessors).to_string()
        }
        Why::Cpu(models::CpuReason::LittleRam) => {
            i18n::text(Key::TranslationCpuLittleRam).to_string()
        }
        Why::Cpu(models::CpuReason::LowFreeRam) => {
            i18n::text(Key::TranslationCpuLowFreeRam).to_string()
        }
        Why::TooSlow => i18n::text(Key::TranslationTooSlowReason).to_string(),
        Why::NeedsGpu { gib_needed } => i18n::text_with(
            Key::TranslationNeedsGpu,
            &[("size", &format_gib(gib_needed))],
        ),
    };
    i18n::text_with(Key::TranslationUnavailable, &[("reason", &reason)])
}

/// How a run ends when no plan fits: a lasting reason is a refusal that undoes an opt-in, a passing
/// one (little free memory right now) is only not-ready.
pub(super) fn unavailable_outcome(why: Why) -> TOutcome {
    if why.is_temporary() {
        TOutcome::NotReady
    } else {
        TOutcome::Declined
    }
}

pub(super) fn calibration_slow_text(secs: f64, limit: f64, model_bytes: u64) -> String {
    i18n::text_with(
        Key::TranslationCalibrationSlow,
        &[
            ("secs", &format!("{secs:.1}")),
            ("limit", &format!("{}", limit.round() as u64)),
            ("size", &logic::megabytes(model_bytes).to_string()),
        ],
    )
}

/// What the confirmation of the local model says: the parts, the total, the folder, and a note
/// about deleting the old model when one is on disk.
pub fn confirm_text(components: &[&Component], folder: &Path) -> String {
    let items: Vec<String> = components
        .iter()
        .map(|c| {
            let name = match c.id {
                id if id == catalog::LLAMA_SERVER.id => Key::TranslationComponentEngine,
                id if id == catalog::HY_MT3_ACCURATE.id => Key::TranslationComponentModelAccurate,
                _ if c.kind == catalog::ComponentKind::TranslationEngine => {
                    Key::TranslationComponentEngine
                }
                _ => Key::TranslationComponentModelLight,
            };
            i18n::text_with(
                Key::SpeechDownloadItem,
                &[
                    ("name", i18n::text(name)),
                    ("size", &logic::megabytes(c.size).to_string()),
                ],
            )
        })
        .collect();
    let total = logic::megabytes(logic::total_bytes(components)).to_string();
    let mut text = i18n::text_with(
        Key::TranslationConfirmDownload,
        &[
            ("items", &items.join("\n")),
            ("total", &total),
            ("folder", &folder.to_string_lossy()),
        ],
    );
    if !logic::legacy_translation_files(folder).is_empty() {
        let note = i18n::text_with(
            Key::TranslationConfirmDeleteOld,
            &[(
                "size",
                &logic::megabytes(logic::legacy_translation_bytes(folder)).to_string(),
            )],
        );
        text.push('\n');
        text.push_str(&note);
    }
    text
}
