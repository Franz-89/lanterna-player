//! Which local translation model this Mac runs: Hy-MT3 1.8B (Light) or Hy-MT3 7B (Accurate), from what
//! the GPU can hold, and the gate of the generated subtitles' Accurate model. Pure decisions only: no
//! probing, no disk.
//!
//! The Windows app has the same choice plus a path on the processor (a calibration run decides whether it
//! is fast enough). The Mac has none: the translation engine is a Metal build for Apple Silicon, so a Mac
//! either has it (every Apple Silicon Mac, 8 GB or more) or cannot translate locally (an Intel Mac has no
//! engine to download).

use lanterna_core::speech::model_policy::{self, CpuState, TranslationPolicy};
use lanterna_core::speech::{TranslationChoice, TranslationModel};

use super::gpu;
use super::logic::Gpu;

pub use lanterna_core::speech::model_policy::{
    AUTO_ACCURATE_VRAM, effective_speech_choice, speech_accurate_fits,
};

/// The Mac only ever uses its graphics card; the processor of the shared capacity is not read.
const POLICY: TranslationPolicy = TranslationPolicy::GpuOnly;

/// What the GPU of this Mac offers the translation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capacity {
    pub gpu: Gpu,
    pub vram: u64,
}

impl Capacity {
    fn shared(self) -> model_policy::Capacity {
        model_policy::Capacity {
            gpu: self.gpu,
            vram: self.vram,
            cpu: CpuState::Untested,
        }
    }
}

/// What the GPU of this Mac offers (read once for the session).
pub fn capacity() -> Capacity {
    let hardware = gpu::hardware();
    Capacity {
        gpu: hardware.gpu,
        vram: hardware.vram,
    }
}

/// Why a translation model cannot run on this Mac.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Why {
    /// No Apple chip: there is no engine for this Mac.
    NoAppleChip,
    /// The Mac has too little memory for the model; `ram_gib` is the RAM that would do.
    NeedsMemory { ram_gib: u32 },
}

/// Whether `model` can run on `cap`.
pub fn availability(model: TranslationModel, cap: &Capacity) -> Result<(), Why> {
    if cap.gpu != Gpu::Discrete {
        return Err(Why::NoAppleChip);
    }
    model_policy::availability(model, &cap.shared(), POLICY)
        .map(|_| ())
        .map_err(|_| match model {
            TranslationModel::Light => Why::NeedsMemory { ram_gib: 8 },
            // The GPU gets two thirds of the RAM: 7.5 GiB of it asks for 12 GiB, the next size sold is 16.
            TranslationModel::Accurate => Why::NeedsMemory { ram_gib: 16 },
        })
}

/// The model to translate with for `choice`, or `None` when this Mac cannot translate locally.
pub fn choose(choice: TranslationChoice, cap: &Capacity) -> Option<TranslationModel> {
    model_policy::choose_translation(choice, &cap.shared(), POLICY).map(|plan| plan.model)
}

#[cfg(test)]
mod tests;
