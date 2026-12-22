//! What the rows of the Subtitles group say about the computer: the graphics card, the processor check and what the
//! speech and translation models can do.

use std::sync::Arc;

use super::super::text::{fill, say};
use crate::common::messages;
use crate::input::Texts;
use crate::speech::model_policy::{
    AUTO_ACCURATE_VRAM, Capacity, CpuFacts, CpuState, GIB, Gpu, Hardware, LIGHT_MIN_VRAM,
    Placement, TranslationPolicy, Why, availability, cpu_requirements, cpu_state,
    speech_accurate_fits,
};
use crate::speech::{CpuCheck, TranslationModel, texts};

/// The facts the model rows are made of. Before the hardware has been read nothing is refused.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelFacts {
    /// The value of the graphics card row.
    pub graphics_card: String,
    /// The accurate speech model fits the graphics card.
    pub accurate_speech: bool,
    pub light: bool,
    pub accurate: bool,
    /// What each translation model does here, or why it cannot run.
    pub translation_detail: Option<String>,
    /// The row of the processor check, where the translation can run on the processor.
    pub processor_check: Option<ProcessorCheck>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProcessorCheck {
    pub value: String,
    /// It measures now: its button is off.
    pub running: bool,
}

/// The graphics card and the processor, for the apps whose translation can also run on the processor.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelsView {
    /// `None` until the hardware has been read.
    pub hardware: Option<Arc<Hardware>>,
    pub cpu: CpuState,
    pub cpu_secs: Option<f64>,
    /// The processor path applies (no card that can translate, processor requirements met), even after a failed check,
    /// so that the user can run it again.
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
        let requirements = cpu_requirements(&CpuFacts {
            logical: hw.cpu.logical,
            avx2: hw.cpu.avx2,
            ram_total: hw.cpu.ram_total,
            ram_available,
        });
        let model = TranslationModel::Light.id();
        let cpu = cpu_state(requirements, saved, &hw.cpu.name, model);
        let measured = matches!(cpu, CpuState::Passed | CpuState::TooSlow);
        let cpu_secs = saved
            .filter(|c| measured && c.cpu == hw.cpu.name && c.model == model)
            .map(|c| c.secs);
        let card_translates = hw.gpu.kind == Gpu::Discrete && hw.gpu.vram >= LIGHT_MIN_VRAM;
        ModelsView {
            cpu,
            cpu_secs,
            cpu_eligible: !card_translates && requirements.is_ok(),
            calibrating: false,
            hardware: Some(hw),
        }
    }

    pub fn facts(&self, text: Texts) -> ModelFacts {
        let processor_check = self.cpu_eligible.then(|| self.processor_check(text));
        let Some(hw) = &self.hardware else {
            return ModelFacts {
                graphics_card: text("graphics_card_reading").to_owned(),
                accurate_speech: true,
                light: true,
                accurate: true,
                translation_detail: None,
                processor_check,
            };
        };
        let (gpu, vram) = (hw.gpu.kind, hw.gpu.vram);
        let capacity = Capacity {
            gpu,
            vram,
            cpu: self.cpu,
        };
        let can = |model| availability(model, &capacity, TranslationPolicy::CpuFallback);
        let (light, accurate) = (
            can(TranslationModel::Light),
            can(TranslationModel::Accurate),
        );
        let card = if gpu == Gpu::Discrete {
            &*hw.gpu.name
        } else {
            ""
        };
        let graphics_card = match vram {
            0 => graphics_card("", 0, text),
            _ => graphics_card(
                card,
                ((vram as f64 / GIB as f64).round() as u64).max(1),
                text,
            ),
        };
        ModelFacts {
            graphics_card,
            accurate_speech: speech_accurate_fits(gpu, vram),
            light: light.is_ok(),
            accurate: accurate.is_ok(),
            translation_detail: Some(translation_detail(
                light.map_err(|why| reason(why, text)),
                accurate.map_err(|why| reason(why, text)),
                gpu == Gpu::Discrete && vram < AUTO_ACCURATE_VRAM,
                text,
            )),
            processor_check,
        }
    }

    /// While it measures the row says so; afterwards it shows the result.
    fn processor_check(&self, text: Texts) -> ProcessorCheck {
        let result = match self.cpu {
            CpuState::Passed => Some("processor_check_ok"),
            CpuState::TooSlow => Some("processor_check_slow"),
            _ => None,
        };
        let value = match (result, self.cpu_secs) {
            _ if self.calibrating => text("processor_check_running").to_owned(),
            (Some(result), Some(secs)) => {
                let secs = say(text, |t| messages::format_secs(t, secs));
                let values = [("secs", secs.as_str()), ("result", text(result))];
                fill(text, "processor_check_value", &values)
            }
            _ => text("processor_check_never").to_owned(),
        };
        ProcessorCheck {
            value,
            running: self.calibrating,
        }
    }
}

/// The value of the graphics card row: `name` with its memory in GB, or that there is none (no name or no memory).
pub fn graphics_card(name: &str, gb: u64, text: Texts) -> String {
    if name.is_empty() || gb == 0 {
        return text("graphics_card_none").to_owned();
    }
    let values = [("name", name), ("size", &gb.to_string())];
    fill(text, "graphics_card_value", &values)
}

fn reason(why: Why, text: Texts) -> String {
    say(text, |t| texts::why_reason(t, why))
}

/// The lines under the translation model row: the sizes of the two models when both can run, else what each does here,
/// or the reason it cannot. `tight` when the accurate one shares the memory of the card with the speech model.
pub fn translation_detail(
    light: Result<Placement, String>,
    accurate: Result<Placement, String>,
    tight: bool,
    text: Texts,
) -> String {
    let refused = |model, reason: &str| {
        let values = [("model", text(model)), ("reason", reason)];
        fill(text, "translation_model_hint_disabled", &values)
    };
    let Err(why) = &accurate else {
        if let Err(why) = &light {
            return refused("translation_model_light", why);
        }
        return text(if tight {
            "translation_model_hint_8gb"
        } else {
            "translation_model_hint_gpu"
        })
        .to_owned();
    };
    let light = match &light {
        Ok(Placement::Gpu) => text("translation_model_hint_light_gpu").to_owned(),
        Ok(Placement::Cpu) => text("translation_model_hint_cpu").to_owned(),
        Err(why) => refused("translation_model_light", why),
    };
    [light, refused("translation_model_accurate", why)].join("\n")
}
