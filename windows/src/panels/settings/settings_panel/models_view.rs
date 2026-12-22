//! View models for the update status and the speech and translation models, with their formatters.

use crate::speech::gpu::Hardware;
use crate::speech::logic::Gpu;
use crate::speech::models::{self, CpuFacts, CpuState, Placement, Why};
use crate::strings::{self, Key};
use lanterna_core::common::messages;
use lanterna_core::speech::texts;
use lanterna_core::speech::{CpuCheck, TranslationModel};
use std::sync::Arc;

/// Where the manual "check for updates now" stands. In memory only.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum UpdateCheckStatus {
    #[default]
    Idle,
    Running,
    /// The running version is the latest.
    Latest,
    /// A newer version (the text) is downloaded and installs when the player closes.
    Ready(String),
    Failed,
}

impl UpdateCheckStatus {
    pub(crate) fn text(&self) -> String {
        let running = env!("CARGO_PKG_VERSION");
        match self {
            Self::Idle => strings::text_with(Key::UpdateCheckIdle, &[("version", running)]),
            Self::Running => strings::text(Key::UpdateCheckRunning).to_string(),
            Self::Latest => strings::text_with(Key::UpdateCheckLatest, &[("version", running)]),
            Self::Ready(version) => {
                strings::text_with(Key::UpdateCheckReady, &[("version", version)])
            }
            Self::Failed => strings::text(Key::UpdateCheckFailed).to_string(),
        }
    }
}

/// Hardware and processor-calibration snapshot shown by the Subtitles section.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelsView {
    pub hardware: Option<Arc<Hardware>>,
    pub cpu: CpuState,
    pub cpu_secs: Option<f64>,
    /// True when the CPU translation path applies (no discrete GPU >= 2 GiB, and processor
    /// requirements pass), even after a failed calibration so the user can re-run it.
    pub cpu_eligible: bool,
    /// True while a processor calibration is running.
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
        let cpu_eligible = !has_translation_gpu && req.is_ok();
        ModelsView {
            hardware: Some(hw),
            cpu,
            cpu_secs,
            cpu_eligible,
            calibrating: false,
        }
    }
}

pub(crate) fn format_secs_localized(secs: f64) -> String {
    messages::format_secs(&strings::word, secs)
}

fn why_reason_text(why: Why) -> String {
    texts::why_reason(&strings::word, why)
}

pub(crate) fn translation_model_detail(
    gpu: Gpu,
    vram: u64,
    light: std::result::Result<Placement, Why>,
    accurate: std::result::Result<Placement, Why>,
) -> String {
    if light.is_ok() && accurate.is_ok() {
        return if gpu == Gpu::Discrete && vram < models::AUTO_ACCURATE_VRAM {
            strings::text(Key::TranslationModelHint8gb).to_string()
        } else {
            strings::text(Key::TranslationModelHintGpu).to_string()
        };
    }
    let mut lines = Vec::new();
    match light {
        Ok(Placement::Gpu) => {
            lines.push(strings::text(Key::TranslationModelHintLightGpu).to_string())
        }
        Ok(Placement::Cpu) => lines.push(strings::text(Key::TranslationModelHintCpu).to_string()),
        Err(why) => lines.push(strings::text_with(
            Key::TranslationModelHintDisabled,
            &[
                ("model", strings::text(Key::TranslationModelLight)),
                ("reason", &why_reason_text(why)),
            ],
        )),
    }
    if let Err(why) = accurate {
        lines.push(strings::text_with(
            Key::TranslationModelHintDisabled,
            &[
                ("model", strings::text(Key::TranslationModelAccurate)),
                ("reason", &why_reason_text(why)),
            ],
        ));
    }
    lines.join("\n")
}
