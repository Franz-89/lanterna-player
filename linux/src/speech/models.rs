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
mod tests;
