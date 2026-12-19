//! Hardware-aware choice of local translation models (Hy-MT3 1.8B and 7B), processor requirements,
//! calibration verdict helpers and the VRAM gate for generated subtitles' "Accurate" model. Pure
//! decisions only: no hardware probing, no I/O.

use std::time::Duration;

use lanterna_core::speech::{CpuCheck, ModelChoice, TranslationChoice, TranslationModel};

use super::gpu::{GIB, GpuInfo, Hardware};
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

/// Minimum logical processor count for CPU translation.
#[allow(dead_code)]
pub const CPU_MIN_LOGICAL: u32 = 4;

/// Minimum total system RAM for CPU translation.
#[allow(dead_code)]
pub const CPU_MIN_RAM_TOTAL: u64 = 4 * GIB;

/// Minimum currently available system RAM for CPU translation.
#[allow(dead_code)]
pub const CPU_MIN_RAM_AVAILABLE: u64 = 2 * GIB;

/// Maximum duration in seconds for the ten-line CPU calibration batch to pass.
#[allow(dead_code)]
pub const CALIBRATION_MAX_SECS: f64 = 20.0;

/// Fixed ten-line English subtitle batch used to calibrate local translation speed on the CPU.
#[allow(dead_code)]
pub const CALIBRATION_LINES: [&str; 10] = [
    "We need to leave before the storm reaches the coast.",
    "Did you check whether the north bridge is still open?",
    "I called the station twice, and nobody answered the phone.",
    "Take the map from the glove compartment and turn left.",
    "If we miss the ferry tonight, we wait until morning.",
    "Keep your voice down; the children are finally asleep.",
    "She left the keys on the table beside the lantern.",
    "There is still enough fuel to reach the next town.",
    "Wait here for five minutes while I talk to the guard.",
    "Everything will make more sense once we see the ledger.",
];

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

impl CpuReason {
    /// True when the failing check depends on transient system state rather than fixed hardware.
    #[allow(dead_code)]
    pub fn is_temporary(self) -> bool {
        matches!(self, CpuReason::LowFreeRam)
    }
}

/// Processor and system memory facts checked before downloading a model for the CPU path.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuFacts {
    pub logical: u32,
    pub avx2: bool,
    pub ram_total: u64,
    pub ram_available: u64,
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

impl Why {
    /// True when the reason may be gone in a moment (little free memory right now) and so is no
    /// ground for undoing anything the user chose.
    pub fn is_temporary(self) -> bool {
        matches!(self, Why::Cpu(reason) if reason.is_temporary())
    }
}

/// The verdict of the processor check to use now: with the calibration-time override active a saved
/// verdict (from real timing) is not consulted, and the one of this session only is. The hardware
/// overrides only change the path taken, so a verdict measured under them is real and saved.
pub fn effective_cpu_check<'a>(
    overrides: &DebugOverrides,
    saved: Option<&'a CpuCheck>,
    session: Option<&'a CpuCheck>,
) -> Option<&'a CpuCheck> {
    if overrides.fakes_verdict() {
        session
    } else {
        saved
    }
}

/// Whether `model` can run on `cap` and where, or the real reason it cannot.
///
/// Integrated GPUs are treated as "no graphics card" for translation: their memory is shared and
/// llama.cpp on them is often slower than the processor.
#[allow(dead_code)]
pub fn availability(model: TranslationModel, cap: &Capacity) -> Result<Placement, Why> {
    let discrete_vram = if cap.gpu == Gpu::Discrete {
        cap.vram
    } else {
        0
    };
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
                Some(Plan {
                    model: TranslationModel::Accurate,
                    placement: Placement::Gpu,
                })
            } else {
                availability(TranslationModel::Light, cap)
                    .ok()
                    .map(|placement| Plan {
                        model: TranslationModel::Light,
                        placement,
                    })
            }
        }
        TranslationChoice::Light => {
            availability(TranslationModel::Light, cap)
                .ok()
                .map(|placement| Plan {
                    model: TranslationModel::Light,
                    placement,
                })
        }
        TranslationChoice::Accurate => {
            availability(TranslationModel::Accurate, cap)
                .ok()
                .map(|placement| Plan {
                    model: TranslationModel::Accurate,
                    placement,
                })
        }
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

/// Checks the pre-download processor and RAM requirements in order: AVX2, at least 4 logical
/// processors, at least 4 GiB total RAM, at least 2 GiB available RAM.
#[allow(dead_code)]
pub fn cpu_requirements(facts: &CpuFacts) -> Result<(), CpuReason> {
    if !facts.avx2 {
        return Err(CpuReason::NoAvx2);
    }
    if facts.logical < CPU_MIN_LOGICAL {
        return Err(CpuReason::FewProcessors);
    }
    if facts.ram_total < CPU_MIN_RAM_TOTAL {
        return Err(CpuReason::LittleRam);
    }
    if facts.ram_available < CPU_MIN_RAM_AVAILABLE {
        return Err(CpuReason::LowFreeRam);
    }
    Ok(())
}

/// True when a calibration duration is finite, non-negative and within `limit` seconds.
#[allow(dead_code)]
pub fn calibration_passes(secs: f64, limit: f64) -> bool {
    secs.is_finite() && limit.is_finite() && secs >= 0.0 && limit > 0.0 && secs <= limit
}

/// Resolves the processor's current translation state from the live requirement check and any
/// previously saved calibration verdict (judged against its own saved limit).
#[allow(dead_code)]
pub fn cpu_state(
    req: Result<(), CpuReason>,
    saved: Option<&CpuCheck>,
    cpu: &str,
    model_id: &str,
) -> CpuState {
    if let Err(reason) = req {
        return CpuState::Unfit(reason);
    }
    let Some(check) = saved else {
        return CpuState::Untested;
    };
    if check.cpu != cpu || check.model != model_id {
        return CpuState::Untested;
    }
    if !check.secs.is_finite() || check.secs < 0.0 || !check.limit.is_finite() || check.limit <= 0.0
    {
        return CpuState::Untested;
    }
    if calibration_passes(check.secs, check.limit) {
        CpuState::Passed
    } else {
        CpuState::TooSlow
    }
}

/// Result of a processor calibration run.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CalibrationOutcome {
    Passed(f64),
    TooSlow(f64),
    Aborted,
}

/// Classifies a completed calibration duration against `limit` seconds.
#[allow(dead_code)]
pub fn classify(elapsed: Duration, limit: f64) -> CalibrationOutcome {
    let secs = elapsed.as_secs_f64();
    if calibration_passes(secs, limit) {
        CalibrationOutcome::Passed(secs)
    } else {
        CalibrationOutcome::TooSlow(secs)
    }
}

/// Builds the [`CpuCheck`] to save in settings, or `None` when the run was aborted or the
/// calibration-time debug override fakes the verdict.
#[allow(dead_code)]
pub fn to_save(
    outcome: CalibrationOutcome,
    cpu: &str,
    model: &str,
    limit: f64,
    overridden: bool,
) -> Option<CpuCheck> {
    if overridden {
        return None;
    }
    let secs = match outcome {
        CalibrationOutcome::Passed(s) | CalibrationOutcome::TooSlow(s) => s,
        CalibrationOutcome::Aborted => return None,
    };
    if !secs.is_finite() || secs < 0.0 || !limit.is_finite() || limit <= 0.0 {
        return None;
    }
    Some(CpuCheck {
        cpu: cpu.to_string(),
        model: model.to_string(),
        secs,
        limit,
    })
}

/// Debug-only environment overrides used to exercise hardware thresholds and calibration failure
/// without changing the PC. Always empty in release builds.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DebugOverrides {
    pub no_gpu: bool,
    pub vram_gib: Option<f64>,
    pub calibration_max_secs: Option<f64>,
}

impl DebugOverrides {
    /// Reads overrides from the environment (no-op in release builds).
    #[allow(dead_code)]
    pub fn from_env() -> Self {
        Self::parse_for(cfg!(debug_assertions), |key| std::env::var(key).ok())
    }

    /// Parses overrides from a lookup closure (no-op in release builds).
    #[allow(dead_code)]
    pub fn parse<F>(get: F) -> Self
    where
        F: FnMut(&str) -> Option<String>,
    {
        Self::parse_for(cfg!(debug_assertions), get)
    }

    fn parse_for<F>(enabled: bool, mut get: F) -> Self
    where
        F: FnMut(&str) -> Option<String>,
    {
        if !enabled {
            return Self::default();
        }
        let no_gpu = get("LANTERNA_DEBUG_NO_GPU")
            .as_deref()
            .is_some_and(parse_flag);
        let vram_gib = get("LANTERNA_DEBUG_VRAM_GIB")
            .as_deref()
            .and_then(parse_non_negative_f64);
        let calibration_max_secs = get("LANTERNA_DEBUG_CALIBRATION_SECS")
            .as_deref()
            .and_then(parse_positive_f64);
        Self {
            no_gpu,
            vram_gib,
            calibration_max_secs,
        }
    }

    /// True when the calibration time is faked: only then a verdict is not a real measurement.
    #[allow(dead_code)]
    pub fn fakes_verdict(&self) -> bool {
        self.calibration_max_secs.is_some()
    }

    /// True when any debug override is active.
    #[allow(dead_code)]
    pub fn is_active(&self) -> bool {
        self.no_gpu || self.vram_gib.is_some() || self.calibration_max_secs.is_some()
    }
}

fn parse_flag(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

fn parse_non_negative_f64(value: &str) -> Option<f64> {
    value
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v >= 0.0)
}

fn parse_positive_f64(value: &str) -> Option<f64> {
    value
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
}

/// Calibration time limit in seconds, taking any active debug override into account.
#[allow(dead_code)]
pub fn calibration_limit(overrides: &DebugOverrides) -> f64 {
    overrides
        .calibration_max_secs
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(CALIBRATION_MAX_SECS)
}

/// Builds the hardware [`Capacity`] from a probed [`Hardware`] snapshot, live available RAM, and
/// any saved calibration verdict for the light (CPU) model.
pub fn capacity(hw: &Hardware, ram_available: u64, saved: Option<&CpuCheck>) -> Capacity {
    let facts = CpuFacts {
        logical: hw.cpu.logical,
        avx2: hw.cpu.avx2,
        ram_total: hw.cpu.ram_total,
        ram_available,
    };
    let req = cpu_requirements(&facts);
    let cpu = cpu_state(req, saved, &hw.cpu.name, TranslationModel::Light.id());
    Capacity {
        gpu: hw.gpu.kind,
        vram: hw.gpu.vram,
        cpu,
    }
}

/// Applies debug hardware overrides to a probed [`Hardware`] snapshot without mutating it.
#[allow(dead_code)]
pub fn apply(overrides: &DebugOverrides, hw: &Hardware) -> Hardware {
    let mut out = hw.clone();
    if overrides.no_gpu {
        out.gpu = GpuInfo {
            kind: Gpu::None,
            name: String::new(),
            vram: 0,
            index: 0,
        };
    } else if let Some(gib) = overrides.vram_gib.filter(|v| v.is_finite() && *v >= 0.0) {
        let bytes = (gib * (GIB as f64)).round();
        out.gpu.vram = if bytes >= u64::MAX as f64 {
            u64::MAX
        } else {
            bytes as u64
        };
    }
    out
}

/// The hardware as the rest of the program sees it: what was read, with any debug override applied.
/// `None` until the hardware has been read.
pub fn effective_hardware() -> Option<std::sync::Arc<Hardware>> {
    super::gpu::known().map(|raw| std::sync::Arc::new(apply(&DebugOverrides::from_env(), &raw)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speech::gpu::CpuInfo;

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

        let exact = cap(
            Gpu::Discrete,
            ACCURATE_MIN_VRAM,
            CpuState::Unfit(CpuReason::NoAvx2),
        );
        assert_eq!(
            availability(TranslationModel::Accurate, &exact),
            Ok(Placement::Gpu)
        );
        assert_eq!(
            choose(TranslationChoice::Accurate, &exact),
            Some(Plan {
                model: TranslationModel::Accurate,
                placement: Placement::Gpu
            })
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
        assert_eq!(
            availability(TranslationModel::Light, &below_usable),
            Ok(Placement::Cpu)
        );
        assert_eq!(
            choose(TranslationChoice::Light, &below_usable),
            Some(Plan {
                model: TranslationModel::Light,
                placement: Placement::Cpu
            })
        );

        let below_passed = cap(Gpu::Discrete, LIGHT_MIN_VRAM - 1, CpuState::Passed);
        assert_eq!(
            availability(TranslationModel::Light, &below_passed),
            Ok(Placement::Cpu)
        );

        let below_unfit = cap(
            Gpu::Discrete,
            LIGHT_MIN_VRAM - 1,
            CpuState::Unfit(CpuReason::NoAvx2),
        );
        assert_eq!(
            availability(TranslationModel::Light, &below_unfit),
            Err(Why::Cpu(CpuReason::NoAvx2))
        );
        assert_eq!(choose(TranslationChoice::Light, &below_unfit), None);

        let exact = cap(
            Gpu::Discrete,
            LIGHT_MIN_VRAM,
            CpuState::Unfit(CpuReason::NoAvx2),
        );
        assert_eq!(
            availability(TranslationModel::Light, &exact),
            Ok(Placement::Gpu)
        );
        assert_eq!(
            choose(TranslationChoice::Light, &exact),
            Some(Plan {
                model: TranslationModel::Light,
                placement: Placement::Gpu
            })
        );

        let integrated = cap(Gpu::Integrated, 16 * GIB, CpuState::Passed);
        assert_eq!(
            availability(TranslationModel::Light, &integrated),
            Ok(Placement::Cpu)
        );
        assert_eq!(
            choose(TranslationChoice::Light, &integrated),
            Some(Plan {
                model: TranslationModel::Light,
                placement: Placement::Cpu
            })
        );
    }

    #[test]
    fn auto_takes_the_7b_only_from_10_gib() {
        let below_ten = cap(
            Gpu::Discrete,
            AUTO_ACCURATE_VRAM - 1,
            CpuState::Unfit(CpuReason::NoAvx2),
        );
        assert_eq!(
            choose(TranslationChoice::Auto, &below_ten),
            Some(Plan {
                model: TranslationModel::Light,
                placement: Placement::Gpu
            })
        );

        let ten = cap(
            Gpu::Discrete,
            AUTO_ACCURATE_VRAM,
            CpuState::Unfit(CpuReason::NoAvx2),
        );
        assert_eq!(
            choose(TranslationChoice::Auto, &ten),
            Some(Plan {
                model: TranslationModel::Accurate,
                placement: Placement::Gpu
            })
        );

        // An "8 GB" card reports slightly under 8 GiB: Auto stays on Light, Accurate is selectable manually.
        let card_8gb = cap(Gpu::Discrete, 7 * GIB + 9 * GIB / 10, CpuState::Passed);
        assert_eq!(
            choose(TranslationChoice::Auto, &card_8gb),
            Some(Plan {
                model: TranslationModel::Light,
                placement: Placement::Gpu
            })
        );
        assert_eq!(
            availability(TranslationModel::Accurate, &card_8gb),
            Ok(Placement::Gpu)
        );
        assert_eq!(
            choose(TranslationChoice::Accurate, &card_8gb),
            Some(Plan {
                model: TranslationModel::Accurate,
                placement: Placement::Gpu
            })
        );
    }

    #[test]
    fn auto_falls_back_to_the_processor_then_to_nothing() {
        assert!(CpuState::Untested.usable());
        assert!(CpuState::Passed.usable());
        assert!(!CpuState::TooSlow.usable());
        assert!(!CpuState::Unfit(CpuReason::NoAvx2).usable());

        let gpu_light = cap(
            Gpu::Discrete,
            LIGHT_MIN_VRAM,
            CpuState::Unfit(CpuReason::NoAvx2),
        );
        assert_eq!(
            choose(TranslationChoice::Auto, &gpu_light),
            Some(Plan {
                model: TranslationModel::Light,
                placement: Placement::Gpu
            })
        );

        let cpu_untested = cap(Gpu::None, 0, CpuState::Untested);
        assert_eq!(
            choose(TranslationChoice::Auto, &cpu_untested),
            Some(Plan {
                model: TranslationModel::Light,
                placement: Placement::Cpu
            })
        );

        let integrated_cpu = cap(Gpu::Integrated, 8 * GIB, CpuState::Passed);
        assert_eq!(
            choose(TranslationChoice::Auto, &integrated_cpu),
            Some(Plan {
                model: TranslationModel::Light,
                placement: Placement::Cpu
            })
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
            assert_eq!(
                availability(TranslationModel::Light, &c),
                Err(Why::Cpu(reason))
            );
            assert_eq!(
                availability(TranslationModel::Accurate, &c),
                Err(Why::NeedsGpu { gib_needed: 7.5 })
            );
        }

        let slow = cap(Gpu::Integrated, 16 * GIB, CpuState::TooSlow);
        assert_eq!(
            availability(TranslationModel::Light, &slow),
            Err(Why::TooSlow)
        );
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
        assert!(!speech_accurate_fits(
            Gpu::Discrete,
            SPEECH_ACCURATE_MIN_VRAM - 1
        ));
        assert!(!speech_accurate_fits(
            Gpu::Integrated,
            SPEECH_ACCURATE_MIN_VRAM - 1
        ));
        assert!(speech_accurate_fits(
            Gpu::Discrete,
            SPEECH_ACCURATE_MIN_VRAM
        ));
        assert!(speech_accurate_fits(
            Gpu::Integrated,
            SPEECH_ACCURATE_MIN_VRAM
        ));

        assert_eq!(
            effective_speech_choice(ModelChoice::Accurate, Gpu::None, 0),
            ModelChoice::Auto
        );
        assert_eq!(
            effective_speech_choice(
                ModelChoice::Accurate,
                Gpu::Discrete,
                SPEECH_ACCURATE_MIN_VRAM - 1
            ),
            ModelChoice::Auto
        );
        assert_eq!(
            effective_speech_choice(
                ModelChoice::Accurate,
                Gpu::Integrated,
                SPEECH_ACCURATE_MIN_VRAM
            ),
            ModelChoice::Accurate
        );
        assert_eq!(
            effective_speech_choice(
                ModelChoice::Accurate,
                Gpu::Discrete,
                SPEECH_ACCURATE_MIN_VRAM
            ),
            ModelChoice::Accurate
        );
        assert_eq!(
            effective_speech_choice(ModelChoice::Auto, Gpu::None, 0),
            ModelChoice::Auto
        );
        assert_eq!(
            effective_speech_choice(ModelChoice::Fast, Gpu::None, 0),
            ModelChoice::Fast
        );
    }

    #[test]
    fn a_saved_choice_that_no_longer_fits_acts_as_auto() {
        let card_6gb = cap(Gpu::Discrete, 6 * GIB, CpuState::Passed);
        assert_eq!(
            effective_choice(TranslationChoice::Accurate, &card_6gb),
            TranslationChoice::Auto
        );
        assert_eq!(
            choose(TranslationChoice::Accurate, &card_6gb),
            choose(TranslationChoice::Auto, &card_6gb)
        );
        assert_eq!(
            choose(TranslationChoice::Accurate, &card_6gb),
            Some(Plan {
                model: TranslationModel::Light,
                placement: Placement::Gpu
            })
        );

        let cpu_only = cap(Gpu::None, 0, CpuState::Passed);
        assert_eq!(
            effective_choice(TranslationChoice::Accurate, &cpu_only),
            TranslationChoice::Auto
        );
        assert_eq!(
            choose(TranslationChoice::Accurate, &cpu_only),
            Some(Plan {
                model: TranslationModel::Light,
                placement: Placement::Cpu
            })
        );

        let nothing_fits = cap(Gpu::None, 0, CpuState::TooSlow);
        assert_eq!(
            effective_choice(TranslationChoice::Light, &nothing_fits),
            TranslationChoice::Auto
        );
        assert_eq!(choose(TranslationChoice::Light, &nothing_fits), None);
    }

    #[test]
    fn an_unavailable_saved_choice_is_not_overwritten() {
        let saved = TranslationChoice::Accurate;
        let card_6gb = cap(Gpu::Discrete, 6 * GIB, CpuState::Passed);
        let card_12gb = cap(Gpu::Discrete, 12 * GIB, CpuState::Passed);

        assert_eq!(effective_choice(saved, &card_6gb), TranslationChoice::Auto);
        assert_eq!(
            effective_choice(saved, &card_12gb),
            TranslationChoice::Accurate
        );
        assert_eq!(saved, TranslationChoice::Accurate);
    }

    fn good_cpu_facts() -> CpuFacts {
        CpuFacts {
            logical: 4,
            avx2: true,
            ram_total: 4 * GIB,
            ram_available: 2 * GIB,
        }
    }

    #[test]
    fn cpu_requires_avx2() {
        let mut facts = good_cpu_facts();
        assert_eq!(cpu_requirements(&facts), Ok(()));
        facts.avx2 = false;
        assert_eq!(cpu_requirements(&facts), Err(CpuReason::NoAvx2));
    }

    #[test]
    fn cpu_requires_at_least_4_logical_processors() {
        let mut facts = good_cpu_facts();
        facts.logical = 3;
        assert_eq!(cpu_requirements(&facts), Err(CpuReason::FewProcessors));
        facts.logical = 4;
        assert_eq!(cpu_requirements(&facts), Ok(()));
    }

    #[test]
    fn cpu_requires_at_least_4_gib_total_ram() {
        let mut facts = good_cpu_facts();
        facts.ram_total = 4 * GIB - 1;
        assert_eq!(cpu_requirements(&facts), Err(CpuReason::LittleRam));
        facts.ram_total = 4 * GIB;
        assert_eq!(cpu_requirements(&facts), Ok(()));
    }

    #[test]
    fn cpu_requires_at_least_2_gib_available_ram() {
        let mut facts = good_cpu_facts();
        facts.ram_available = 2 * GIB - 1;
        assert_eq!(cpu_requirements(&facts), Err(CpuReason::LowFreeRam));
        facts.ram_available = 2 * GIB;
        assert_eq!(cpu_requirements(&facts), Ok(()));
    }

    #[test]
    fn the_first_missing_requirement_is_reported() {
        let all_missing = CpuFacts {
            logical: 2,
            avx2: false,
            ram_total: 2 * GIB,
            ram_available: GIB,
        };
        assert_eq!(cpu_requirements(&all_missing), Err(CpuReason::NoAvx2));

        let from_logical = CpuFacts {
            avx2: true,
            ..all_missing
        };
        assert_eq!(
            cpu_requirements(&from_logical),
            Err(CpuReason::FewProcessors)
        );

        let from_total = CpuFacts {
            logical: 4,
            ..from_logical
        };
        assert_eq!(cpu_requirements(&from_total), Err(CpuReason::LittleRam));

        let from_avail = CpuFacts {
            ram_total: 4 * GIB,
            ..from_total
        };
        assert_eq!(cpu_requirements(&from_avail), Err(CpuReason::LowFreeRam));
    }

    #[test]
    fn calibration_passes_at_20_s_and_fails_above() {
        assert!(calibration_passes(0.0, CALIBRATION_MAX_SECS));
        assert!(calibration_passes(11.3, CALIBRATION_MAX_SECS));
        assert!(calibration_passes(20.0, CALIBRATION_MAX_SECS));
        assert!(!calibration_passes(20.01, CALIBRATION_MAX_SECS));
        assert!(!calibration_passes(f64::NAN, CALIBRATION_MAX_SECS));
        assert!(!calibration_passes(f64::INFINITY, CALIBRATION_MAX_SECS));
        assert!(!calibration_passes(f64::NEG_INFINITY, CALIBRATION_MAX_SECS));
        assert!(!calibration_passes(-0.1, CALIBRATION_MAX_SECS));
        assert!(!calibration_passes(10.0, f64::NAN));
        assert!(!calibration_passes(10.0, 0.0));
        assert!(!calibration_passes(10.0, f64::INFINITY));

        assert_eq!(
            classify(Duration::from_secs(20), CALIBRATION_MAX_SECS),
            CalibrationOutcome::Passed(20.0)
        );
        assert_eq!(
            classify(Duration::from_millis(20_010), CALIBRATION_MAX_SECS),
            CalibrationOutcome::TooSlow(20.01)
        );
    }

    #[test]
    fn a_saved_result_counts_only_for_the_same_cpu_and_model() {
        let model = TranslationModel::Light.id();
        let saved = CpuCheck {
            cpu: "AMD Ryzen 5 3600".into(),
            model: model.into(),
            secs: 11.3,
            limit: CALIBRATION_MAX_SECS,
        };

        assert_eq!(
            cpu_state(Ok(()), Some(&saved), "AMD Ryzen 5 3600", model),
            CpuState::Passed
        );
        assert_eq!(
            cpu_state(Ok(()), Some(&saved), "Intel Core i5-12400", model),
            CpuState::Untested
        );
        assert_eq!(
            cpu_state(
                Ok(()),
                Some(&saved),
                "AMD Ryzen 5 3600",
                TranslationModel::Accurate.id()
            ),
            CpuState::Untested
        );
        assert_eq!(
            cpu_state(Ok(()), None, "AMD Ryzen 5 3600", model),
            CpuState::Untested
        );

        let slow = CpuCheck {
            secs: 25.0,
            ..saved
        };
        assert_eq!(
            cpu_state(Ok(()), Some(&slow), "AMD Ryzen 5 3600", model),
            CpuState::TooSlow
        );
        assert_eq!(
            cpu_state(Ok(()), Some(&slow), "Intel Core i5-12400", model),
            CpuState::Untested
        );
    }

    #[test]
    fn a_saved_verdict_is_read_with_its_own_limit() {
        let model = TranslationModel::Light.id();
        let passed_under_higher_limit = CpuCheck {
            cpu: "Ryzen".into(),
            model: model.into(),
            secs: 25.0,
            limit: 30.0,
        };
        assert_eq!(
            cpu_state(Ok(()), Some(&passed_under_higher_limit), "Ryzen", model),
            CpuState::Passed
        );

        let failed_under_stricter_limit = CpuCheck {
            cpu: "Ryzen".into(),
            model: model.into(),
            secs: 15.0,
            limit: 10.0,
        };
        assert_eq!(
            cpu_state(Ok(()), Some(&failed_under_stricter_limit), "Ryzen", model),
            CpuState::TooSlow
        );
    }

    #[test]
    fn debug_overrides_never_persist() {
        let model = TranslationModel::Light.id();
        let passed = CalibrationOutcome::Passed(11.3);
        let slow = CalibrationOutcome::TooSlow(24.0);

        assert!(to_save(passed, "Ryzen", model, CALIBRATION_MAX_SECS, true).is_none());
        assert!(to_save(slow, "Ryzen", model, 5.0, true).is_none());

        let saved_pass = to_save(passed, "Ryzen", model, CALIBRATION_MAX_SECS, false);
        assert_eq!(
            saved_pass,
            Some(CpuCheck {
                cpu: "Ryzen".into(),
                model: model.into(),
                secs: 11.3,
                limit: CALIBRATION_MAX_SECS,
            })
        );
        let saved_slow = to_save(slow, "Ryzen", model, CALIBRATION_MAX_SECS, false);
        assert_eq!(
            saved_slow,
            Some(CpuCheck {
                cpu: "Ryzen".into(),
                model: model.into(),
                secs: 24.0,
                limit: CALIBRATION_MAX_SECS,
            })
        );

        // Only the calibration-time override fakes the verdict; the hardware ones give real measurements.
        assert!(!DebugOverrides::default().fakes_verdict());
        assert!(
            !DebugOverrides {
                no_gpu: true,
                ..Default::default()
            }
            .fakes_verdict()
        );
        assert!(
            !DebugOverrides {
                vram_gib: Some(6.0),
                ..Default::default()
            }
            .fakes_verdict()
        );
        assert!(
            DebugOverrides {
                calibration_max_secs: Some(5.0),
                ..Default::default()
            }
            .fakes_verdict()
        );

        // Verify `is_active` detects any single override.
        assert!(!DebugOverrides::default().is_active());
        assert!(
            DebugOverrides {
                no_gpu: true,
                ..Default::default()
            }
            .is_active()
        );
        assert!(
            DebugOverrides {
                vram_gib: Some(6.0),
                ..Default::default()
            }
            .is_active()
        );
        assert!(
            DebugOverrides {
                calibration_max_secs: Some(5.0),
                ..Default::default()
            }
            .is_active()
        );
    }

    #[test]
    fn a_saved_verdict_does_not_stand_in_the_way_of_a_debug_timing_override() {
        let model = TranslationModel::Light.id();
        let saved = CpuCheck {
            cpu: "Ryzen".into(),
            model: model.into(),
            secs: 11.0,
            limit: CALIBRATION_MAX_SECS,
        };
        let session = CpuCheck {
            secs: 30.0,
            limit: 5.0,
            ..saved.clone()
        };
        let timing = DebugOverrides {
            calibration_max_secs: Some(5.0),
            ..Default::default()
        };
        // No override: the saved verdict counts and the session one is not looked at.
        assert_eq!(
            effective_cpu_check(&DebugOverrides::default(), Some(&saved), Some(&session)),
            Some(&saved)
        );
        // An override: the saved verdict is out of play, so the check runs (untested) and its result stays here.
        // The hardware overrides leave the saved verdict in force.
        let hardware = DebugOverrides {
            no_gpu: true,
            vram_gib: Some(4.0),
            ..Default::default()
        };
        assert_eq!(
            effective_cpu_check(&hardware, Some(&saved), Some(&session)),
            Some(&saved)
        );
        assert_eq!(effective_cpu_check(&timing, Some(&saved), None), None);
        assert_eq!(
            cpu_state(
                Ok(()),
                effective_cpu_check(&timing, Some(&saved), None),
                "Ryzen",
                model
            ),
            CpuState::Untested
        );
        assert_eq!(
            effective_cpu_check(&timing, Some(&saved), Some(&session)),
            Some(&session)
        );
        assert_eq!(
            cpu_state(
                Ok(()),
                effective_cpu_check(&timing, Some(&saved), Some(&session)),
                "Ryzen",
                model
            ),
            CpuState::TooSlow
        );
    }

    #[test]
    fn debug_overrides_are_ignored_in_release() {
        let env = |key: &str| match key {
            "LANTERNA_DEBUG_NO_GPU" => Some("1".into()),
            "LANTERNA_DEBUG_VRAM_GIB" => Some("6".into()),
            "LANTERNA_DEBUG_CALIBRATION_SECS" => Some("5".into()),
            _ => None,
        };

        // Release builds ignore every override.
        let release = DebugOverrides::parse_for(false, env);
        assert_eq!(release, DebugOverrides::default());
        assert!(!release.is_active());
        assert_eq!(calibration_limit(&release), CALIBRATION_MAX_SECS);

        let hw = Hardware {
            gpu: GpuInfo {
                kind: Gpu::Discrete,
                name: "RX 6700 XT".into(),
                vram: 12 * GIB,
                index: 0,
            },
            cpu: CpuInfo {
                name: "Ryzen 5 3600".into(),
                logical: 12,
                avx2: true,
                ram_total: 16 * GIB,
            },
        };
        assert_eq!(apply(&release, &hw), hw);

        // Debug builds parse and apply the overrides.
        let debug = DebugOverrides::parse_for(true, env);
        assert!(debug.no_gpu);
        assert_eq!(debug.vram_gib, Some(6.0));
        assert_eq!(debug.calibration_max_secs, Some(5.0));
        assert!(debug.is_active());
        assert_eq!(calibration_limit(&debug), 5.0);

        let no_gpu_hw = apply(&debug, &hw);
        assert_eq!(no_gpu_hw.gpu.kind, Gpu::None);
        assert_eq!(no_gpu_hw.gpu.vram, 0);
        assert_eq!(no_gpu_hw.cpu, hw.cpu);

        let vram_only = DebugOverrides::parse_for(true, |k| match k {
            "LANTERNA_DEBUG_VRAM_GIB" => Some("7.5".into()),
            _ => None,
        });
        let vram_hw = apply(&vram_only, &hw);
        assert_eq!(vram_hw.gpu.kind, Gpu::Discrete);
        assert_eq!(vram_hw.gpu.vram, ACCURATE_MIN_VRAM);
        assert_eq!(vram_hw.gpu.index, 0);

        // `parse` respects the current build profile.
        if cfg!(debug_assertions) {
            assert_eq!(DebugOverrides::parse(env), debug);
        } else {
            assert_eq!(DebugOverrides::parse(env), DebugOverrides::default());
        }
    }

    #[test]
    fn the_calibration_batch_has_ten_lines() {
        assert_eq!(CALIBRATION_LINES.len(), 10);
        for line in CALIBRATION_LINES {
            assert!(!line.trim().is_empty());
            assert_eq!(line, line.trim());
        }
    }

    #[test]
    fn low_free_ram_is_temporary_and_never_saved() {
        assert!(CpuReason::LowFreeRam.is_temporary());
        assert!(!CpuReason::NoAvx2.is_temporary());
        assert!(!CpuReason::FewProcessors.is_temporary());
        assert!(!CpuReason::LittleRam.is_temporary());

        let model = TranslationModel::Light.id();
        let saved = CpuCheck {
            cpu: "Ryzen".into(),
            model: model.into(),
            secs: 11.3,
            limit: CALIBRATION_MAX_SECS,
        };
        // Temporarily low free RAM blocks the CPU now without invalidating a saved calibration.
        assert_eq!(
            cpu_state(Err(CpuReason::LowFreeRam), Some(&saved), "Ryzen", model),
            CpuState::Unfit(CpuReason::LowFreeRam)
        );
        // Once RAM is available again, the saved verdict applies directly.
        assert_eq!(
            cpu_state(Ok(()), Some(&saved), "Ryzen", model),
            CpuState::Passed
        );
    }

    #[test]
    fn an_interrupted_calibration_saves_nothing() {
        let model = TranslationModel::Light.id();
        assert!(
            to_save(
                CalibrationOutcome::Aborted,
                "Ryzen",
                model,
                CALIBRATION_MAX_SECS,
                false
            )
            .is_none()
        );
        assert!(
            to_save(
                CalibrationOutcome::Aborted,
                "Ryzen",
                model,
                CALIBRATION_MAX_SECS,
                true
            )
            .is_none()
        );
    }
}
