//! The model policy of the generated subtitles on Linux: the shared decisions of
//! `lanterna_core::speech::model_policy` with the processor fallback allowed, and the hardware as the
//! rest of the program sees it. Pure decisions only: no hardware probing, no I/O.

use lanterna_core::speech::model_policy::{self, TranslationPolicy};
use lanterna_core::speech::{TranslationChoice, TranslationModel};

#[cfg(test)]
pub use lanterna_core::speech::model_policy::CpuReason;
pub use lanterna_core::speech::model_policy::{
    AUTO_ACCURATE_VRAM, CalibrationOutcome, Capacity, CpuFacts, CpuState, DebugOverrides,
    LIGHT_MIN_VRAM, Placement, Plan, Why, apply, calibration_limit, capacity, cpu_requirements,
    cpu_state, effective_cpu_check, effective_speech_choice, speech_accurate_fits, to_save,
};

use super::gpu::Hardware;

/// Linux runs the translation on the processor when the graphics card cannot hold the light model.
const POLICY: TranslationPolicy = TranslationPolicy::CpuFallback;

/// Whether `model` can run on `cap` and where, or the real reason it cannot.
pub fn availability(model: TranslationModel, cap: &Capacity) -> Result<Placement, Why> {
    model_policy::availability(model, cap, POLICY)
}

/// What a saved choice acts as on `cap`: an explicit choice that no longer fits falls back to
/// `Auto` without modifying the saved setting.
pub fn effective_choice(saved: TranslationChoice, cap: &Capacity) -> TranslationChoice {
    model_policy::effective_choice(saved, cap, POLICY)
}

/// Picks the translation model and placement for `choice` on `cap`, or `None` when local translation
/// cannot run on this PC.
pub fn choose(choice: TranslationChoice, cap: &Capacity) -> Option<Plan> {
    model_policy::choose_translation(choice, cap, POLICY)
}

/// The hardware as the rest of the program sees it: what was read, with any debug override applied.
/// `None` until the hardware has been read.
pub fn effective_hardware() -> Option<std::sync::Arc<Hardware>> {
    super::gpu::known().map(|raw| std::sync::Arc::new(apply(&DebugOverrides::from_env(), &raw)))
}

#[cfg(test)]
mod tests;
