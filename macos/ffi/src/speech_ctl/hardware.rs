//! What the settings panel shows about this Mac's hardware and the translation models: the chip and its
//! memory, and which of the two Hy-MT3 models can run. The decisions are in `speech::models`; this is
//! the plain data the window draws.

use lanterna_core::speech::TranslationModel;

use crate::speech::gpu::{self, GIB, Hardware};
use crate::speech::logic::Gpu;
use crate::speech::models::{self, Capacity, Why};

/// Whether a translation model can run on this Mac, and if not why.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ModelAvailability {
    Available,
    /// An Intel Mac: there is no engine for it.
    NoAppleChip,
    /// Not enough memory; `ram_gib` is the RAM that would do.
    NeedsMemory { ram_gib: u32 },
}

impl From<Result<(), Why>> for ModelAvailability {
    fn from(r: Result<(), Why>) -> Self {
        match r {
            Ok(()) => ModelAvailability::Available,
            Err(Why::NoAppleChip) => ModelAvailability::NoAppleChip,
            Err(Why::NeedsMemory { ram_gib }) => ModelAvailability::NeedsMemory { ram_gib },
        }
    }
}

/// The hardware facts of the settings rows.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct HardwareState {
    /// The chip's name (`Apple M2 Pro`); empty on an Intel Mac or when unknown.
    pub chip: String,
    /// The Mac's memory in GB, rounded; 0 when unknown.
    pub memory_gb: u32,
    /// The Mac has the GPU the engines need (every Apple Silicon Mac).
    pub has_gpu: bool,
    pub light: ModelAvailability,
    pub accurate: ModelAvailability,
    /// Both models fit, but the memory left next to the speech recognition is tight (under 10 GB of
    /// graphics memory): the accurate one may slow down while subtitles are being generated.
    pub accurate_may_slow_down: bool,
    /// The speech recognition's Accurate model fits (any GPU with 2 GB).
    pub speech_accurate_fits: bool,
}

fn state_for(hw: &Hardware) -> HardwareState {
    let cap = Capacity { gpu: hw.gpu, vram: hw.vram };
    let light = models::availability(TranslationModel::Light, &cap);
    let accurate = models::availability(TranslationModel::Accurate, &cap);
    HardwareState {
        chip: if hw.gpu == Gpu::Discrete { hw.name.clone() } else { String::new() },
        memory_gb: ((hw.ram_total as f64) / (GIB as f64)).round() as u32,
        has_gpu: hw.gpu == Gpu::Discrete,
        accurate_may_slow_down: light.is_ok() && accurate.is_ok() && hw.vram < models::AUTO_ACCURATE_VRAM,
        light: light.into(),
        accurate: accurate.into(),
        speech_accurate_fits: models::speech_accurate_fits(hw.gpu, hw.vram),
    }
}

/// This Mac, as the settings panel shows it. Read once per session.
#[uniffi::export]
pub fn hardware_state() -> HardwareState {
    state_for(gpu::hardware())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speech::gpu::hardware_from;

    #[test]
    fn a_16_gb_apple_mac_runs_both_models() {
        let state = state_for(&hardware_from(true, "Apple M2 Pro".into(), 16 * GIB));
        assert_eq!((state.chip.as_str(), state.memory_gb, state.has_gpu), ("Apple M2 Pro", 16, true));
        assert_eq!((state.light, state.accurate), (ModelAvailability::Available, ModelAvailability::Available));
        assert!(!state.accurate_may_slow_down && state.speech_accurate_fits);
    }

    #[test]
    fn an_8_gb_apple_mac_runs_only_the_light_model() {
        let state = state_for(&hardware_from(true, "Apple M1".into(), 8 * GIB));
        assert_eq!(state.light, ModelAvailability::Available);
        assert_eq!(state.accurate, ModelAvailability::NeedsMemory { ram_gib: 16 });
        assert!(!state.accurate_may_slow_down && state.speech_accurate_fits);
    }

    #[test]
    fn a_mac_in_between_warns_that_the_accurate_model_may_slow_the_generation() {
        let mut hw = hardware_from(true, "Apple M?".into(), 12 * GIB);
        hw.vram = 8 * GIB;
        let state = state_for(&hw);
        assert_eq!((state.light, state.accurate), (ModelAvailability::Available, ModelAvailability::Available));
        assert!(state.accurate_may_slow_down);
    }

    #[test]
    fn an_intel_mac_has_nothing_to_offer() {
        let state = state_for(&hardware_from(false, "Intel(R) Core(TM) i9".into(), 32 * GIB));
        assert_eq!(state.chip, "");
        assert_eq!(state.memory_gb, 32);
        assert!(!state.has_gpu && !state.speech_accurate_fits);
        assert_eq!((state.light, state.accurate), (ModelAvailability::NoAppleChip, ModelAvailability::NoAppleChip));
        assert!(!state.accurate_may_slow_down);
    }
}
