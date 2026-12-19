//! What the Subtitles group shows about the computer: the graphics card, the processor check and what the translation models can do.

use super::*;

/// What the Subtitles group shows about the computer: the graphics card, the processor check and
/// what the translation models can do on them.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelsView {
    /// `None` until the hardware has been read.
    pub hardware: Option<Arc<Hardware>>,
    pub cpu: CpuState,
    pub cpu_secs: Option<f64>,
    /// The processor path applies (no card that can translate, processor requirements met), even
    /// after a failed check, so that the user can run it again.
    pub cpu_eligible: bool,
    /// A processor check is running.
    pub calibrating: bool,
}

impl ModelsView {
    pub fn unknown() -> ModelsView {
        ModelsView {
            hardware: None,
            cpu: CpuState::Untested,
            cpu_secs: None,
            cpu_eligible: false,
            calibrating: false,
        }
    }

    pub fn with_calibrating(self, calibrating: bool) -> ModelsView {
        ModelsView {
            calibrating,
            ..self
        }
    }

    pub fn from_hardware(
        hardware: Option<Arc<Hardware>>,
        ram_available: u64,
        saved: Option<&CpuCheck>,
    ) -> ModelsView {
        let Some(hw) = hardware else {
            return Self::unknown();
        };
        let facts = CpuFacts {
            logical: hw.cpu.logical,
            avx2: hw.cpu.avx2,
            ram_total: hw.cpu.ram_total,
            ram_available,
        };
        let req = models::cpu_requirements(&facts);
        let model_id = TranslationModel::Light.id();
        let cpu = models::cpu_state(req, saved, &hw.cpu.name, model_id);
        let cpu_secs = matches!(cpu, CpuState::Passed | CpuState::TooSlow)
            .then(|| {
                saved
                    .filter(|c| c.cpu == hw.cpu.name && c.model == model_id)
                    .map(|c| c.secs)
            })
            .flatten();
        let has_translation_gpu =
            hw.gpu.kind == Gpu::Discrete && hw.gpu.vram >= models::LIGHT_MIN_VRAM;
        ModelsView {
            hardware: Some(hw),
            cpu,
            cpu_secs,
            cpu_eligible: !has_translation_gpu && req.is_ok(),
            calibrating: false,
        }
    }
}

pub(super) fn format_gib_localized(gib: f32) -> String {
    let raw = if (gib - gib.round()).abs() < 0.05 {
        format!("{}", gib.round() as u32)
    } else {
        format!("{gib:.1}")
    };
    raw.replace('.', i18n::text(i18n::Key::DecimalSeparator))
}

pub(super) fn format_secs_localized(secs: f64) -> String {
    let rounded = (secs * 10.0).round() / 10.0;
    let raw = if (rounded - rounded.round()).abs() < 0.05 {
        format!("{}", rounded.round() as u64)
    } else {
        format!("{rounded:.1}")
    };
    raw.replace('.', i18n::text(i18n::Key::DecimalSeparator))
}

pub(super) fn why_reason_text(why: Why) -> String {
    use i18n::Key;
    match why {
        Why::NeedsGpu { gib_needed } => i18n::text_with(
            Key::TranslationNeedsGpu,
            &[("size", &format_gib_localized(gib_needed))],
        ),
        Why::Cpu(CpuReason::NoAvx2) => i18n::text(Key::TranslationCpuNoAvx2).to_string(),
        Why::Cpu(CpuReason::FewProcessors) => {
            i18n::text(Key::TranslationCpuFewProcessors).to_string()
        }
        Why::Cpu(CpuReason::LittleRam) => i18n::text(Key::TranslationCpuLittleRam).to_string(),
        Why::Cpu(CpuReason::LowFreeRam) => i18n::text(Key::TranslationCpuLowFreeRam).to_string(),
        Why::TooSlow => i18n::text(Key::TranslationTooSlowReason).to_string(),
    }
}

/// The lines under the translation model row: what each model does here, or why it cannot.
pub(super) fn translation_model_detail(
    gpu: Gpu,
    vram: u64,
    light: Result<Placement, Why>,
    accurate: Result<Placement, Why>,
) -> String {
    use i18n::Key;
    if light.is_ok() && accurate.is_ok() {
        return if gpu == Gpu::Discrete && vram < models::AUTO_ACCURATE_VRAM {
            i18n::text(Key::TranslationModelHint8gb).to_string()
        } else {
            i18n::text(Key::TranslationModelHintGpu).to_string()
        };
    }
    let mut lines = Vec::new();
    match light {
        Ok(Placement::Gpu) => lines.push(i18n::text(Key::TranslationModelHintLightGpu).to_string()),
        Ok(Placement::Cpu) => lines.push(i18n::text(Key::TranslationModelHintCpu).to_string()),
        Err(why) => lines.push(i18n::text_with(
            Key::TranslationModelHintDisabled,
            &[
                ("model", i18n::text(Key::TranslationModelLight)),
                ("reason", &why_reason_text(why)),
            ],
        )),
    }
    if let Err(why) = accurate {
        lines.push(i18n::text_with(
            Key::TranslationModelHintDisabled,
            &[
                ("model", i18n::text(Key::TranslationModelAccurate)),
                ("reason", &why_reason_text(why)),
            ],
        ));
    }
    lines.join("\n")
}

/// The processor check: while it measures the row says so and its button is off; afterwards it
/// shows the result and the button runs the check again.
pub(super) fn processor_check_row(
    cpu: CpuState,
    cpu_secs: Option<f64>,
    calibrating: bool,
) -> (Control, Vec<bool>) {
    use i18n::Key;
    let value = if calibrating {
        i18n::text(Key::ProcessorCheckRunning).to_string()
    } else {
        match (cpu, cpu_secs) {
            (CpuState::Passed, Some(secs)) => i18n::text_with(
                Key::ProcessorCheckValue,
                &[
                    ("secs", &format_secs_localized(secs)),
                    ("result", i18n::text(Key::ProcessorCheckOk)),
                ],
            ),
            (CpuState::TooSlow, Some(secs)) => i18n::text_with(
                Key::ProcessorCheckValue,
                &[
                    ("secs", &format_secs_localized(secs)),
                    ("result", i18n::text(Key::ProcessorCheckSlow)),
                ],
            ),
            _ => i18n::text(Key::ProcessorCheckNever).to_string(),
        }
    };
    (
        Control::Action {
            value,
            button: i18n::text(Key::ProcessorCheckRun),
        },
        vec![calibrating],
    )
}
