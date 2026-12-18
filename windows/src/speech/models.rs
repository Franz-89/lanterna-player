//! Hardware-aware choice of local translation models (Hy-MT3 1.8B and 7B) and the VRAM gate for
//! generated subtitles' "Accurate" model. Pure decisions only: no hardware probing, no I/O.

use lanterna_core::speech::{ModelChoice, TranslationChoice, TranslationModel};

use super::gpu::GIB;
use super::logic::Gpu;

/// Minimum device-local memory on a discrete GPU for Hy-MT3 7B (Accurate).
/// An "8 GB" card reports slightly under 8 GiB.
#[allow(dead_code)]
pub const ACCURATE_MIN_VRAM: u64 = 7 * GIB + GIB / 2;

/// Minimum device-local memory on a discrete GPU for Hy-MT3 1.8B (Light).
#[allow(dead_code)]
pub const LIGHT_MIN_VRAM: u64 = 2 * GIB;

/// Device-local memory on a discrete GPU from which `Auto` picks Hy-MT3 7B directly, leaving room
/// for simultaneous speech recognition and playback.
#[allow(dead_code)]
pub const AUTO_ACCURATE_VRAM: u64 = 10 * GIB;

/// Minimum device-local memory on any usable GPU for speech recognition's "Accurate" model.
#[allow(dead_code)]
pub const SPEECH_ACCURATE_MIN_VRAM: u64 = 2 * GIB;

/// Where the local translation server runs.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    Gpu,
    Cpu,
}

/// Resolved translation model and where it runs.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    pub model: TranslationModel,
    pub placement: Placement,
}

/// Which pre-download requirement the processor or system RAM failed.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuReason {
    NoAvx2,
    FewProcessors,
    LittleRam,
    LowFreeRam,
}

/// Whether the processor can run local translation.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuState {
    Unfit(CpuReason),
    Untested,
    Passed,
    TooSlow,
}

impl CpuState {
    /// True when the processor can be tried or has already passed calibration.
    #[allow(dead_code)]
    pub fn usable(self) -> bool {
        matches!(self, CpuState::Untested | CpuState::Passed)
    }
}

/// Hardware capacity fed into the pure translation-model decisions.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capacity {
    pub gpu: Gpu,
    pub vram: u64,
    pub cpu: CpuState,
}

/// Why a specific translation model cannot run on this PC.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Why {
    NeedsGpu { gib_needed: f32 },
    Cpu(CpuReason),
    TooSlow,
}

/// Whether `model` can run on `cap` and where, or the real reason it cannot.
///
/// Integrated GPUs are treated as "no graphics card" for translation: their memory is shared and
/// llama.cpp on them is often slower than the processor.
#[allow(dead_code)]
pub fn availability(model: TranslationModel, cap: &Capacity) -> Result<Placement, Why> {
    let discrete_vram = if cap.gpu == Gpu::Discrete { cap.vram } else { 0 };
    match model {
        TranslationModel::Accurate => {
            if discrete_vram >= ACCURATE_MIN_VRAM {
                Ok(Placement::Gpu)
            } else {
                Err(Why::NeedsGpu { gib_needed: 7.5 })
            }
        }
        TranslationModel::Light => {
            if discrete_vram >= LIGHT_MIN_VRAM {
                Ok(Placement::Gpu)
            } else {
                match cap.cpu {
                    CpuState::Untested | CpuState::Passed => Ok(Placement::Cpu),
                    CpuState::Unfit(reason) => Err(Why::Cpu(reason)),
                    CpuState::TooSlow => Err(Why::TooSlow),
                }
            }
        }
    }
}

/// What a saved choice acts as on `cap`: an explicit choice that no longer fits falls back to
/// `Auto` without modifying the saved setting.
#[allow(dead_code)]
pub fn effective_choice(saved: TranslationChoice, cap: &Capacity) -> TranslationChoice {
    match saved {
        TranslationChoice::Auto => TranslationChoice::Auto,
        TranslationChoice::Light => {
            if availability(TranslationModel::Light, cap).is_ok() {
                TranslationChoice::Light
            } else {
                TranslationChoice::Auto
            }
        }
        TranslationChoice::Accurate => {
            if availability(TranslationModel::Accurate, cap).is_ok() {
                TranslationChoice::Accurate
            } else {
                TranslationChoice::Auto
            }
        }
    }
}

/// Picks the translation model and placement for `choice` on `cap`, or `None` when local translation
/// cannot run on this PC.
#[allow(dead_code)]
pub fn choose(choice: TranslationChoice, cap: &Capacity) -> Option<Plan> {
    match effective_choice(choice, cap) {
        TranslationChoice::Auto => {
            if cap.gpu == Gpu::Discrete && cap.vram >= AUTO_ACCURATE_VRAM {
                Some(Plan { model: TranslationModel::Accurate, placement: Placement::Gpu })
            } else {
                availability(TranslationModel::Light, cap)
                    .ok()
                    .map(|placement| Plan { model: TranslationModel::Light, placement })
            }
        }
        TranslationChoice::Light => availability(TranslationModel::Light, cap)
            .ok()
            .map(|placement| Plan { model: TranslationModel::Light, placement }),
        TranslationChoice::Accurate => availability(TranslationModel::Accurate, cap)
            .ok()
            .map(|placement| Plan { model: TranslationModel::Accurate, placement }),
    }
}

/// Speech recognition's "Accurate" (whisper large-v3-turbo) requires any usable GPU (discrete or
/// integrated) with at least 2 GiB of device-local memory.
#[allow(dead_code)]
pub fn speech_accurate_fits(gpu: Gpu, vram: u64) -> bool {
    gpu != Gpu::None && vram >= SPEECH_ACCURATE_MIN_VRAM
}

/// A saved `ModelChoice::Accurate` that no longer fits on the PC's graphics card behaves as `Auto`.
#[allow(dead_code)]
pub fn effective_speech_choice(choice: ModelChoice, gpu: Gpu, vram: u64) -> ModelChoice {
    if choice == ModelChoice::Accurate && !speech_accurate_fits(gpu, vram) {
        ModelChoice::Auto
    } else {
        choice
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cap(gpu: Gpu, vram: u64, cpu: CpuState) -> Capacity {
        Capacity { gpu, vram, cpu }
    }

    #[test]
    fn accurate_needs_a_discrete_card_with_7_5_gib() {
        let below = cap(Gpu::Discrete, ACCURATE_MIN_VRAM - 1, CpuState::Passed);
        assert_eq!(
            availability(TranslationModel::Accurate, &below),
            Err(Why::NeedsGpu { gib_needed: 7.5 })
        );

        let exact = cap(Gpu::Discrete, ACCURATE_MIN_VRAM, CpuState::Unfit(CpuReason::NoAvx2));
        assert_eq!(availability(TranslationModel::Accurate, &exact), Ok(Placement::Gpu));
        assert_eq!(
            choose(TranslationChoice::Accurate, &exact),
            Some(Plan { model: TranslationModel::Accurate, placement: Placement::Gpu })
        );

        let integrated = cap(Gpu::Integrated, 16 * GIB, CpuState::Passed);
        assert_eq!(
            availability(TranslationModel::Accurate, &integrated),
            Err(Why::NeedsGpu { gib_needed: 7.5 })
        );

        let cpu_only = cap(Gpu::None, 0, CpuState::Passed);
        assert_eq!(
            availability(TranslationModel::Accurate, &cpu_only),
            Err(Why::NeedsGpu { gib_needed: 7.5 })
        );
    }

    #[test]
    fn light_needs_2_gib_on_a_discrete_card() {
        let below_usable = cap(Gpu::Discrete, LIGHT_MIN_VRAM - 1, CpuState::Untested);
        assert_eq!(availability(TranslationModel::Light, &below_usable), Ok(Placement::Cpu));
        assert_eq!(
            choose(TranslationChoice::Light, &below_usable),
            Some(Plan { model: TranslationModel::Light, placement: Placement::Cpu })
        );

        let below_passed = cap(Gpu::Discrete, LIGHT_MIN_VRAM - 1, CpuState::Passed);
        assert_eq!(availability(TranslationModel::Light, &below_passed), Ok(Placement::Cpu));

        let below_unfit = cap(Gpu::Discrete, LIGHT_MIN_VRAM - 1, CpuState::Unfit(CpuReason::NoAvx2));
        assert_eq!(
            availability(TranslationModel::Light, &below_unfit),
            Err(Why::Cpu(CpuReason::NoAvx2))
        );
        assert_eq!(choose(TranslationChoice::Light, &below_unfit), None);

        let exact = cap(Gpu::Discrete, LIGHT_MIN_VRAM, CpuState::Unfit(CpuReason::NoAvx2));
        assert_eq!(availability(TranslationModel::Light, &exact), Ok(Placement::Gpu));
        assert_eq!(
            choose(TranslationChoice::Light, &exact),
            Some(Plan { model: TranslationModel::Light, placement: Placement::Gpu })
        );

        let integrated = cap(Gpu::Integrated, 16 * GIB, CpuState::Passed);
        assert_eq!(availability(TranslationModel::Light, &integrated), Ok(Placement::Cpu));
        assert_eq!(
            choose(TranslationChoice::Light, &integrated),
            Some(Plan { model: TranslationModel::Light, placement: Placement::Cpu })
        );
    }

    #[test]
    fn auto_takes_the_7b_only_from_10_gib() {
        let below_ten = cap(Gpu::Discrete, AUTO_ACCURATE_VRAM - 1, CpuState::Unfit(CpuReason::NoAvx2));
        assert_eq!(
            choose(TranslationChoice::Auto, &below_ten),
            Some(Plan { model: TranslationModel::Light, placement: Placement::Gpu })
        );

        let ten = cap(Gpu::Discrete, AUTO_ACCURATE_VRAM, CpuState::Unfit(CpuReason::NoAvx2));
        assert_eq!(
            choose(TranslationChoice::Auto, &ten),
            Some(Plan { model: TranslationModel::Accurate, placement: Placement::Gpu })
        );

        // An "8 GB" card reports slightly under 8 GiB: Auto stays on Light, Accurate is selectable manually.
        let card_8gb = cap(Gpu::Discrete, 7 * GIB + 9 * GIB / 10, CpuState::Passed);
        assert_eq!(
            choose(TranslationChoice::Auto, &card_8gb),
            Some(Plan { model: TranslationModel::Light, placement: Placement::Gpu })
        );
        assert_eq!(availability(TranslationModel::Accurate, &card_8gb), Ok(Placement::Gpu));
        assert_eq!(
            choose(TranslationChoice::Accurate, &card_8gb),
            Some(Plan { model: TranslationModel::Accurate, placement: Placement::Gpu })
        );
    }

    #[test]
    fn auto_falls_back_to_the_processor_then_to_nothing() {
        assert!(CpuState::Untested.usable());
        assert!(CpuState::Passed.usable());
        assert!(!CpuState::TooSlow.usable());
        assert!(!CpuState::Unfit(CpuReason::NoAvx2).usable());

        let gpu_light = cap(Gpu::Discrete, LIGHT_MIN_VRAM, CpuState::Unfit(CpuReason::NoAvx2));
        assert_eq!(
            choose(TranslationChoice::Auto, &gpu_light),
            Some(Plan { model: TranslationModel::Light, placement: Placement::Gpu })
        );

        let cpu_untested = cap(Gpu::None, 0, CpuState::Untested);
        assert_eq!(
            choose(TranslationChoice::Auto, &cpu_untested),
            Some(Plan { model: TranslationModel::Light, placement: Placement::Cpu })
        );

        let integrated_cpu = cap(Gpu::Integrated, 8 * GIB, CpuState::Passed);
        assert_eq!(
            choose(TranslationChoice::Auto, &integrated_cpu),
            Some(Plan { model: TranslationModel::Light, placement: Placement::Cpu })
        );

        let unfit = cap(Gpu::None, 0, CpuState::Unfit(CpuReason::LittleRam));
        assert_eq!(choose(TranslationChoice::Auto, &unfit), None);

        let slow = cap(Gpu::Discrete, LIGHT_MIN_VRAM - 1, CpuState::TooSlow);
        assert_eq!(choose(TranslationChoice::Auto, &slow), None);
    }

    #[test]
    fn unavailable_reasons_carry_the_real_cause() {
        for reason in [
            CpuReason::NoAvx2,
            CpuReason::FewProcessors,
            CpuReason::LittleRam,
            CpuReason::LowFreeRam,
        ] {
            let c = cap(Gpu::None, 0, CpuState::Unfit(reason));
            assert_eq!(availability(TranslationModel::Light, &c), Err(Why::Cpu(reason)));
            assert_eq!(
                availability(TranslationModel::Accurate, &c),
                Err(Why::NeedsGpu { gib_needed: 7.5 })
            );
        }

        let slow = cap(Gpu::Integrated, 16 * GIB, CpuState::TooSlow);
        assert_eq!(availability(TranslationModel::Light, &slow), Err(Why::TooSlow));
        assert_eq!(
            availability(TranslationModel::Accurate, &slow),
            Err(Why::NeedsGpu { gib_needed: 7.5 })
        );

        let small_gpu = cap(Gpu::Discrete, 6 * GIB, CpuState::Passed);
        assert_eq!(
            availability(TranslationModel::Accurate, &small_gpu),
            Err(Why::NeedsGpu { gib_needed: 7.5 })
        );
    }

    #[test]
    fn speech_accurate_is_blocked_without_a_card_or_under_2_gib() {
        assert!(!speech_accurate_fits(Gpu::None, 0));
        assert!(!speech_accurate_fits(Gpu::None, 8 * GIB));
        assert!(!speech_accurate_fits(Gpu::Discrete, SPEECH_ACCURATE_MIN_VRAM - 1));
        assert!(!speech_accurate_fits(Gpu::Integrated, SPEECH_ACCURATE_MIN_VRAM - 1));
        assert!(speech_accurate_fits(Gpu::Discrete, SPEECH_ACCURATE_MIN_VRAM));
        assert!(speech_accurate_fits(Gpu::Integrated, SPEECH_ACCURATE_MIN_VRAM));

        assert_eq!(effective_speech_choice(ModelChoice::Accurate, Gpu::None, 0), ModelChoice::Auto);
        assert_eq!(
            effective_speech_choice(ModelChoice::Accurate, Gpu::Discrete, SPEECH_ACCURATE_MIN_VRAM - 1),
            ModelChoice::Auto
        );
        assert_eq!(
            effective_speech_choice(ModelChoice::Accurate, Gpu::Integrated, SPEECH_ACCURATE_MIN_VRAM),
            ModelChoice::Accurate
        );
        assert_eq!(
            effective_speech_choice(ModelChoice::Accurate, Gpu::Discrete, SPEECH_ACCURATE_MIN_VRAM),
            ModelChoice::Accurate
        );
        assert_eq!(effective_speech_choice(ModelChoice::Auto, Gpu::None, 0), ModelChoice::Auto);
        assert_eq!(effective_speech_choice(ModelChoice::Fast, Gpu::None, 0), ModelChoice::Fast);
    }

    #[test]
    fn a_saved_choice_that_no_longer_fits_acts_as_auto() {
        let card_6gb = cap(Gpu::Discrete, 6 * GIB, CpuState::Passed);
        assert_eq!(effective_choice(TranslationChoice::Accurate, &card_6gb), TranslationChoice::Auto);
        assert_eq!(
            choose(TranslationChoice::Accurate, &card_6gb),
            choose(TranslationChoice::Auto, &card_6gb)
        );
        assert_eq!(
            choose(TranslationChoice::Accurate, &card_6gb),
            Some(Plan { model: TranslationModel::Light, placement: Placement::Gpu })
        );

        let cpu_only = cap(Gpu::None, 0, CpuState::Passed);
        assert_eq!(effective_choice(TranslationChoice::Accurate, &cpu_only), TranslationChoice::Auto);
        assert_eq!(
            choose(TranslationChoice::Accurate, &cpu_only),
            Some(Plan { model: TranslationModel::Light, placement: Placement::Cpu })
        );

        let nothing_fits = cap(Gpu::None, 0, CpuState::TooSlow);
        assert_eq!(effective_choice(TranslationChoice::Light, &nothing_fits), TranslationChoice::Auto);
        assert_eq!(choose(TranslationChoice::Light, &nothing_fits), None);
    }

    #[test]
    fn an_unavailable_saved_choice_is_not_overwritten() {
        let saved = TranslationChoice::Accurate;
        let card_6gb = cap(Gpu::Discrete, 6 * GIB, CpuState::Passed);
        let card_12gb = cap(Gpu::Discrete, 12 * GIB, CpuState::Passed);

        assert_eq!(effective_choice(saved, &card_6gb), TranslationChoice::Auto);
        assert_eq!(effective_choice(saved, &card_12gb), TranslationChoice::Accurate);
        assert_eq!(saved, TranslationChoice::Accurate);
    }
}
