//! Which local translation model this Mac runs: Hy-MT3 1.8B (Light) or Hy-MT3 7B (Accurate), from what
//! the GPU can hold, and the gate of the generated subtitles' Accurate model. Pure decisions only: no
//! probing, no disk.
//!
//! The Windows app has the same choice plus a path on the processor (a calibration run decides whether it
//! is fast enough). The Mac has none: the translation engine is a Metal build for Apple Silicon, so a Mac
//! either has it (every Apple Silicon Mac, 8 GB or more) or cannot translate locally (an Intel Mac has no
//! engine to download).

use lanterna_core::speech::{ModelChoice, TranslationChoice, TranslationModel};

use super::gpu::{self, GIB};
use super::logic::Gpu;

/// Graphics memory needed for Hy-MT3 7B (Accurate).
pub const ACCURATE_MIN_VRAM: u64 = 7 * GIB + GIB / 2;

/// Graphics memory needed for Hy-MT3 1.8B (Light).
pub const LIGHT_MIN_VRAM: u64 = 2 * GIB;

/// Graphics memory from which `Auto` picks Hy-MT3 7B: room for the model, the speech recognition that
/// may run at the same time, and playback.
pub const AUTO_ACCURATE_VRAM: u64 = 10 * GIB;

/// Graphics memory the speech recognition's Accurate model needs.
pub const SPEECH_ACCURATE_MIN_VRAM: u64 = 2 * GIB;

/// What the GPU of this Mac offers the translation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capacity {
    pub gpu: Gpu,
    pub vram: u64,
}

/// What the GPU of this Mac offers (read once for the session).
pub fn capacity() -> Capacity {
    let hardware = gpu::hardware();
    Capacity { gpu: hardware.gpu, vram: hardware.vram }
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
    match model {
        TranslationModel::Light if cap.vram >= LIGHT_MIN_VRAM => Ok(()),
        TranslationModel::Accurate if cap.vram >= ACCURATE_MIN_VRAM => Ok(()),
        TranslationModel::Light => Err(Why::NeedsMemory { ram_gib: 8 }),
        // The GPU gets two thirds of the RAM: 7.5 GiB of it asks for 12 GiB, the next size sold is 16.
        TranslationModel::Accurate => Err(Why::NeedsMemory { ram_gib: 16 }),
    }
}

/// What a saved choice acts as on `cap`: an explicit choice that does not fit falls back to `Auto`
/// without touching the saved setting.
pub fn effective_choice(saved: TranslationChoice, cap: &Capacity) -> TranslationChoice {
    let fits = |model| availability(model, cap).is_ok();
    match saved {
        TranslationChoice::Light if fits(TranslationModel::Light) => TranslationChoice::Light,
        TranslationChoice::Accurate if fits(TranslationModel::Accurate) => TranslationChoice::Accurate,
        _ => TranslationChoice::Auto,
    }
}

/// The model to translate with for `choice`, or `None` when this Mac cannot translate locally.
pub fn choose(choice: TranslationChoice, cap: &Capacity) -> Option<TranslationModel> {
    let model = match effective_choice(choice, cap) {
        TranslationChoice::Light => TranslationModel::Light,
        TranslationChoice::Accurate => TranslationModel::Accurate,
        TranslationChoice::Auto if cap.gpu == Gpu::Discrete && cap.vram >= AUTO_ACCURATE_VRAM => TranslationModel::Accurate,
        TranslationChoice::Auto => TranslationModel::Light,
    };
    availability(model, cap).ok().map(|()| model)
}

/// Whether the speech recognition's Accurate model fits: any GPU with 2 GiB.
pub fn speech_accurate_fits(gpu: Gpu, vram: u64) -> bool {
    gpu != Gpu::None && vram >= SPEECH_ACCURATE_MIN_VRAM
}

/// What a saved speech model choice acts as: Accurate that no longer fits behaves as Automatic.
pub fn effective_speech_choice(choice: ModelChoice, gpu: Gpu, vram: u64) -> ModelChoice {
    if choice == ModelChoice::Accurate && !speech_accurate_fits(gpu, vram) { ModelChoice::Auto } else { choice }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apple(ram_gib: u64) -> Capacity {
        Capacity { gpu: Gpu::Discrete, vram: super::super::gpu::gpu_budget(ram_gib * GIB) }
    }

    const INTEL: Capacity = Capacity { gpu: Gpu::None, vram: 0 };

    #[test]
    fn an_8_gb_mac_runs_light_only_and_auto_picks_it() {
        let mac = apple(8);
        assert_eq!(availability(TranslationModel::Light, &mac), Ok(()));
        assert_eq!(availability(TranslationModel::Accurate, &mac), Err(Why::NeedsMemory { ram_gib: 16 }));
        assert_eq!(choose(TranslationChoice::Auto, &mac), Some(TranslationModel::Light));
        assert_eq!(choose(TranslationChoice::Accurate, &mac), Some(TranslationModel::Light));
    }

    #[test]
    fn a_16_gb_mac_runs_both_and_auto_picks_accurate() {
        let mac = apple(16);
        assert_eq!(availability(TranslationModel::Accurate, &mac), Ok(()));
        assert_eq!(choose(TranslationChoice::Auto, &mac), Some(TranslationModel::Accurate));
        assert_eq!(choose(TranslationChoice::Light, &mac), Some(TranslationModel::Light));
        assert_eq!(choose(TranslationChoice::Accurate, &mac), Some(TranslationModel::Accurate));
    }

    #[test]
    fn between_the_two_limits_auto_stays_light_but_accurate_can_be_chosen() {
        let mac = Capacity { gpu: Gpu::Discrete, vram: 8 * GIB };
        assert_eq!(choose(TranslationChoice::Auto, &mac), Some(TranslationModel::Light));
        assert_eq!(choose(TranslationChoice::Accurate, &mac), Some(TranslationModel::Accurate));
        let just_under = Capacity { gpu: Gpu::Discrete, vram: ACCURATE_MIN_VRAM - 1 };
        assert!(availability(TranslationModel::Accurate, &just_under).is_err());
        let just_over = Capacity { gpu: Gpu::Discrete, vram: AUTO_ACCURATE_VRAM };
        assert_eq!(choose(TranslationChoice::Auto, &just_over), Some(TranslationModel::Accurate));
    }

    #[test]
    fn an_intel_mac_cannot_translate_locally() {
        for choice in [TranslationChoice::Auto, TranslationChoice::Light, TranslationChoice::Accurate] {
            assert_eq!(choose(choice, &INTEL), None);
        }
        assert_eq!(availability(TranslationModel::Light, &INTEL), Err(Why::NoAppleChip));
        assert_eq!(effective_choice(TranslationChoice::Accurate, &INTEL), TranslationChoice::Auto);
    }

    #[test]
    fn a_saved_choice_that_does_not_fit_acts_as_auto() {
        assert_eq!(effective_choice(TranslationChoice::Accurate, &apple(8)), TranslationChoice::Auto);
        assert_eq!(effective_choice(TranslationChoice::Accurate, &apple(16)), TranslationChoice::Accurate);
        assert_eq!(effective_choice(TranslationChoice::Light, &apple(8)), TranslationChoice::Light);
        let tiny = Capacity { gpu: Gpu::Discrete, vram: GIB };
        assert_eq!(effective_choice(TranslationChoice::Light, &tiny), TranslationChoice::Auto);
        assert_eq!(choose(TranslationChoice::Auto, &tiny), None);
    }

    #[test]
    fn the_speech_accurate_model_needs_a_gpu_with_2_gib() {
        assert!(speech_accurate_fits(Gpu::Discrete, 5 * GIB));
        assert!(!speech_accurate_fits(Gpu::Discrete, GIB));
        assert!(!speech_accurate_fits(Gpu::None, 16 * GIB));
        assert_eq!(effective_speech_choice(ModelChoice::Accurate, Gpu::None, 0), ModelChoice::Auto);
        assert_eq!(effective_speech_choice(ModelChoice::Accurate, Gpu::Discrete, 5 * GIB), ModelChoice::Accurate);
        assert_eq!(effective_speech_choice(ModelChoice::Fast, Gpu::None, 0), ModelChoice::Fast);
    }
}
