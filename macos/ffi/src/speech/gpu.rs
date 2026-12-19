//! What this Mac offers the engines. They run on Metal. Every Apple Silicon Mac has one GPU that
//! shares the memory of the whole machine (no separate card with its own memory), so "graphics
//! memory" here is the part of the RAM the GPU may use. An Intel Mac has no engine to download
//! and answers "none".
//!
//! The probe is two `sysctl` reads, instant and the same for the whole session. The Windows app also
//! reads the processor (logical cores, AVX2, free RAM) to allow translation on the processor with a
//! calibration run; the Mac has no engine that runs without Metal, so none of that is read here.

use std::ffi::CString;
use std::sync::OnceLock;

use super::logic::Gpu;

pub const GIB: u64 = 1 << 30;

/// The graphics side of this Mac.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hardware {
    pub gpu: Gpu,
    /// The chip's marketing name (`Apple M2 Pro`); empty when unknown.
    pub name: String,
    /// What the GPU may use, in bytes: 0 without a GPU.
    pub vram: u64,
    /// All the RAM of the Mac, in bytes.
    pub ram_total: u64,
}

/// The part of the RAM Metal lets the GPU keep resident. Metal reports `recommendedMaxWorkingSetSize`:
/// two thirds of the RAM on the smaller Macs and up to three quarters on the biggest ones. Two thirds
/// is the lower of the two, so a choice made from it never asks for more than the GPU has.
pub fn gpu_budget(ram_total: u64) -> u64 {
    ram_total / 3 * 2
}

/// The facts of an Apple Silicon (`apple`) or Intel Mac with `ram_total` bytes of RAM.
pub fn hardware_from(apple_silicon: bool, name: String, ram_total: u64) -> Hardware {
    if apple_silicon {
        Hardware { gpu: Gpu::Discrete, name, vram: gpu_budget(ram_total), ram_total }
    } else {
        Hardware { gpu: Gpu::None, name: String::new(), vram: 0, ram_total }
    }
}

fn sysctl_u64(name: &str) -> Option<u64> {
    let name = CString::new(name).ok()?;
    let mut value: u64 = 0;
    let mut size = std::mem::size_of::<u64>();
    // SAFETY: `name` is NUL-terminated, `value` and `size` describe a writable 8-byte buffer.
    let status = unsafe { libc::sysctlbyname(name.as_ptr(), (&raw mut value).cast(), &mut size, std::ptr::null_mut(), 0) };
    (status == 0 && size == std::mem::size_of::<u64>()).then_some(value)
}

fn sysctl_string(name: &str) -> Option<String> {
    let name = CString::new(name).ok()?;
    let mut size = 0usize;
    // SAFETY: the first call only asks for the size of the value.
    let status = unsafe { libc::sysctlbyname(name.as_ptr(), std::ptr::null_mut(), &mut size, std::ptr::null_mut(), 0) };
    if status != 0 || size == 0 {
        return None;
    }
    let mut buf = vec![0u8; size];
    // SAFETY: `buf` has the `size` bytes the first call asked for.
    let status = unsafe { libc::sysctlbyname(name.as_ptr(), buf.as_mut_ptr().cast(), &mut size, std::ptr::null_mut(), 0) };
    if status != 0 {
        return None;
    }
    buf.truncate(size);
    while buf.last() == Some(&0) {
        buf.pop();
    }
    String::from_utf8(buf).ok()
}

/// Reads this Mac. Not cached: see [`hardware`].
fn probe() -> Hardware {
    let ram_total = sysctl_u64("hw.memsize").unwrap_or(0);
    let name = sysctl_string("machdep.cpu.brand_string").unwrap_or_default();
    hardware_from(cfg!(target_arch = "aarch64"), name, ram_total)
}

/// Debug-only overrides, to look at the settings of a smaller Mac or an Intel one without having it:
/// `LANTERNA_DEBUG_NO_GPU=1` and `LANTERNA_DEBUG_VRAM_GIB=<n>`. Never read in a release build.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DebugOverrides {
    pub no_gpu: bool,
    pub vram_gib: Option<f64>,
}

impl DebugOverrides {
    pub fn parse(enabled: bool, mut get: impl FnMut(&str) -> Option<String>) -> Self {
        if !enabled {
            return Self::default();
        }
        let no_gpu = get("LANTERNA_DEBUG_NO_GPU")
            .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"));
        let vram_gib = get("LANTERNA_DEBUG_VRAM_GIB")
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v >= 0.0);
        Self { no_gpu, vram_gib }
    }

    pub fn apply(&self, hw: &Hardware) -> Hardware {
        let mut out = hw.clone();
        if self.no_gpu {
            out.gpu = Gpu::None;
            out.name = String::new();
            out.vram = 0;
        } else if let Some(gib) = self.vram_gib {
            out.vram = (gib * GIB as f64).round() as u64;
        }
        out
    }
}

/// This Mac, read once for the session.
pub fn hardware() -> &'static Hardware {
    static HARDWARE: OnceLock<Hardware> = OnceLock::new();
    HARDWARE.get_or_init(|| {
        let overrides = DebugOverrides::parse(cfg!(debug_assertions), |key| std::env::var(key).ok());
        overrides.apply(&probe())
    })
}

/// The GPU class of this Mac, for choosing the model and for offering the local translation.
pub fn detect() -> Gpu {
    hardware().gpu
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apple_silicon_counts_as_a_full_gpu() {
        assert_eq!(probe().gpu == Gpu::Discrete, cfg!(target_arch = "aarch64"));
    }

    #[test]
    fn the_gpu_may_use_two_thirds_of_the_ram() {
        assert_eq!(gpu_budget(8 * GIB), 8 * GIB / 3 * 2);
        assert!(gpu_budget(16 * GIB) > 10 * GIB && gpu_budget(16 * GIB) < 11 * GIB);
        assert_eq!(gpu_budget(0), 0);
    }

    #[test]
    fn an_intel_mac_has_no_gpu_for_the_engines() {
        let intel = hardware_from(false, "Intel(R) Core(TM) i7".into(), 16 * GIB);
        assert_eq!((intel.gpu, intel.vram, intel.name.as_str(), intel.ram_total), (Gpu::None, 0, "", 16 * GIB));
        let apple = hardware_from(true, "Apple M2".into(), 16 * GIB);
        assert_eq!((apple.gpu, apple.vram), (Gpu::Discrete, gpu_budget(16 * GIB)));
        assert_eq!(apple.name, "Apple M2");
    }

    #[test]
    fn this_mac_is_read() {
        let hw = probe();
        assert!(hw.ram_total >= 2 * GIB);
        if cfg!(target_arch = "aarch64") {
            assert!(hw.name.starts_with("Apple"), "{}", hw.name);
        }
    }

    #[test]
    fn overrides_only_apply_in_debug_builds_and_change_what_they_name() {
        let env = |key: &str| match key {
            "LANTERNA_DEBUG_NO_GPU" => Some("1".to_string()),
            "LANTERNA_DEBUG_VRAM_GIB" => Some("4.5".to_string()),
            _ => None,
        };
        assert_eq!(DebugOverrides::parse(false, env), DebugOverrides::default());
        let on = DebugOverrides::parse(true, env);
        assert!(on.no_gpu);
        assert_eq!(on.vram_gib, Some(4.5));
        let base = hardware_from(true, "Apple M2".into(), 16 * GIB);
        assert_eq!(on.apply(&base).gpu, Gpu::None);
        let only_memory = DebugOverrides { no_gpu: false, vram_gib: Some(4.0) };
        let small = only_memory.apply(&base);
        assert_eq!((small.gpu, small.vram), (Gpu::Discrete, 4 * GIB));
        assert_eq!(DebugOverrides::parse(true, |_| Some("-3".into())).vram_gib, None);
    }
}
