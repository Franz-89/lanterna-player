//! What this Mac offers the engines. They run on Metal. Every Apple Silicon Mac has one GPU that
//! shares the memory of the whole machine (no separate card with its own memory), so "graphics
//! memory" here is the part of the RAM the GPU may use. An Intel Mac has no engine to download
//! and answers "none".
//!
//! The probe is two `sysctl` reads, instant and the same for the whole session. The Windows app also
//! reads the processor (logical cores, AVX2, free RAM) to allow translation on the processor with a
//! calibration run; the Mac has no engine that runs without Metal, so none of that is read here.

use std::ffi::CString;
use std::sync::{Arc, OnceLock};

use lanterna_core::speech::model_policy::{CpuInfo, DebugOverrides, GpuInfo, apply};
pub use lanterna_core::speech::model_policy::{GIB, Hardware};

use super::logic::Gpu;

/// The part of the RAM Metal lets the GPU keep resident. Metal reports `recommendedMaxWorkingSetSize`:
/// two thirds of the RAM on the smaller Macs and up to three quarters on the biggest ones. Two thirds
/// is the lower of the two, so a choice made from it never asks for more than the GPU has.
pub fn gpu_budget(ram_total: u64) -> u64 {
    ram_total / 3 * 2
}

/// The facts of an Apple Silicon (`apple`) or Intel Mac with `ram_total` bytes of RAM. The processor
/// is only named: the translation engine of the Mac has no path on it.
pub fn hardware_from(apple_silicon: bool, name: String, ram_total: u64) -> Hardware {
    let gpu = if apple_silicon {
        GpuInfo {
            kind: Gpu::Discrete,
            name: name.clone(),
            vram: gpu_budget(ram_total),
            index: 0,
        }
    } else {
        GpuInfo::none()
    };
    Hardware {
        gpu,
        cpu: CpuInfo {
            name,
            logical: 0,
            avx2: false,
            ram_total,
        },
    }
}

fn sysctl_u64(name: &str) -> Option<u64> {
    let name = CString::new(name).ok()?;
    let mut value: u64 = 0;
    let mut size = std::mem::size_of::<u64>();
    // SAFETY: `name` is NUL-terminated, `value` and `size` describe a writable 8-byte buffer.
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            (&raw mut value).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (status == 0 && size == std::mem::size_of::<u64>()).then_some(value)
}

fn sysctl_string(name: &str) -> Option<String> {
    let name = CString::new(name).ok()?;
    let mut size = 0usize;
    // SAFETY: the first call only asks for the size of the value.
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 || size == 0 {
        return None;
    }
    let mut buf = vec![0u8; size];
    // SAFETY: `buf` has the `size` bytes the first call asked for.
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            buf.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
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

/// This Mac, read once for the session. A debug build applies the overrides, to look at the settings
/// of a smaller Mac or an Intel one without having it: `LANTERNA_DEBUG_NO_GPU=1` and
/// `LANTERNA_DEBUG_VRAM_GIB=<n>`.
pub fn hardware() -> Arc<Hardware> {
    static HARDWARE: OnceLock<Arc<Hardware>> = OnceLock::new();
    Arc::clone(HARDWARE.get_or_init(|| Arc::new(apply(&DebugOverrides::from_env(), &probe()))))
}

#[cfg(test)]
mod tests;
