//! The hardware for the speech recognition and the local translation. The graphics card is read
//! through Vulkan by `lanterna_core::speech::hardware`; the processor facts (name, logical
//! processors, AVX2 support, system memory) come from Windows.

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{
    IsProcessorFeaturePresent, PF_AVX2_INSTRUCTIONS_AVAILABLE,
};
use windows::core::w;

use lanterna_core::speech::hardware::{self, Reading};
#[cfg(test)]
pub use lanterna_core::speech::model_policy::GpuInfo;
pub use lanterna_core::speech::model_policy::{CpuInfo, GIB, Hardware};

/// The hardware of this PC and whether the answer is definitive, read once. Loads the graphics
/// driver, so call it from a worker thread; a card that cannot be listed for now is not kept as "no
/// card", and the processor path is provisional.
pub fn read() -> Reading {
    hardware::read(probe_cpu)
}

/// Currently available physical memory in bytes, read again on every call.
pub fn available_ram() -> u64 {
    memory_status().map_or(0, |m| m.ullAvailPhys)
}

fn probe_cpu() -> CpuInfo {
    let logical = std::thread::available_parallelism()
        .map(|n| u32::try_from(n.get()).unwrap_or(u32::MAX))
        .unwrap_or(1);
    // SAFETY: pure query of a documented processor feature flag.
    let avx2 = unsafe { IsProcessorFeaturePresent(PF_AVX2_INSTRUCTIONS_AVAILABLE).as_bool() };
    let ram_total = memory_status().map_or(0, |m| m.ullTotalPhys);
    CpuInfo {
        name: read_cpu_name(),
        logical,
        avx2,
        ram_total,
    }
}

fn memory_status() -> Option<MEMORYSTATUSEX> {
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `dwLength` matches the size of `MEMORYSTATUSEX`.
    unsafe { GlobalMemoryStatusEx(&mut status) }
        .ok()
        .map(|()| status)
}

fn read_cpu_name() -> String {
    let mut buf = [0u16; 256];
    let mut size = std::mem::size_of_val(&buf) as u32;
    // SAFETY: reading a string value from HKLM into a stack buffer whose byte size is passed along.
    let err = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0"),
            w!("ProcessorNameString"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if err != ERROR_SUCCESS {
        return String::new();
    }
    let units = (size as usize / 2).min(buf.len());
    let text = String::from_utf16_lossy(&buf[..units]);
    text.trim_end_matches('\0').trim().to_string()
}

#[cfg(test)]
mod tests;
