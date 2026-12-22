//! Reading the hardware for the recognition and the local translation: the graphics card from the
//! Vulkan loader (Windows and Linux; a Mac has its own reading), the processor from the application,
//! both read once and kept for the session, with the debug overrides applied.
//!
//! Asking the loader needs no model and no engine: it lists the physical devices the engines will
//! see. The processor facts are read apart, so a missing loader still leaves the processor path.

use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use super::model_policy::{CpuInfo, DebugOverrides, GpuInfo, Hardware, apply};
use vulkan::{LOADER, VulkanProbe, probe_vulkan};

mod vulkan;

/// How often the loader is asked while it names no usable card, and the pause between asks. A driver
/// that is still starting (a virtual GPU, a card waking up) can fail one enumeration and answer the
/// next; a machine without a card just pays a few quick extra asks, once.
const PROBE_ATTEMPTS: u32 = 3;
const PROBE_PAUSE: Duration = Duration::from_millis(150);

/// What was read, and whether it is settled: `definitive` is false while the card enumeration only
/// failed in a way that may pass, so the card (or its absence) is not known yet.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub hardware: Arc<Hardware>,
    pub definitive: bool,
}

#[derive(Default)]
struct Cache {
    /// Held while the loader is asked, so that two threads never do it at once. Never needed to read
    /// what is known.
    probing: Mutex<()>,
    gpu: OnceLock<GpuInfo>,
    cpu: OnceLock<CpuInfo>,
}

static CACHE: Cache = Cache {
    probing: Mutex::new(()),
    gpu: OnceLock::new(),
    cpu: OnceLock::new(),
};

/// The hardware if it has been read already. Never waits and never loads a driver, so the window's
/// thread may ask.
pub fn known() -> Option<Arc<Hardware>> {
    CACHE.known()
}

/// The hardware of this computer, read once; `cpu` reads the processor. Loads the graphics driver, so
/// call it from a worker thread. A reading that is not definitive is made again by the next call.
pub fn read(cpu: impl FnOnce() -> CpuInfo) -> Reading {
    CACHE.read(cpu, || probe_vulkan(LOADER), PROBE_PAUSE, false)
}

/// [`read`], where a card that could not be listed after the usual tries counts as none for the rest
/// of the session: for an application that has no way to show "not known yet".
pub fn read_settled(cpu: impl FnOnce() -> CpuInfo) -> Arc<Hardware> {
    CACHE
        .read(cpu, || probe_vulkan(LOADER), PROBE_PAUSE, true)
        .hardware
}

impl Cache {
    fn known(&self) -> Option<Arc<Hardware>> {
        let hardware = Hardware {
            gpu: self.gpu.get()?.clone(),
            cpu: self.cpu.get()?.clone(),
        };
        Some(effective(&hardware))
    }

    /// With `settle` the last answer is kept whatever it is. It is kept before the next reader gets its
    /// turn, so every reader of a session sees the same card.
    fn read(
        &self,
        cpu: impl FnOnce() -> CpuInfo,
        mut probe: impl FnMut() -> VulkanProbe,
        pause: Duration,
        settle: bool,
    ) -> Reading {
        let _probing = self.probing.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hardware) = self.known() {
            return Reading {
                hardware,
                definitive: true,
            };
        }
        let cpu = self.cpu.get_or_init(cpu).clone();
        let mut answer = probe();
        for _ in 1..PROBE_ATTEMPTS {
            if answer.is_final() {
                break;
            }
            std::thread::sleep(pause);
            answer = probe();
        }
        let definitive = settle || answer != VulkanProbe::Retryable;
        if answer == VulkanProbe::Retryable {
            log::warn!("speech: the graphics cards cannot be listed now, using the processor");
        }
        let gpu = match answer {
            VulkanProbe::Listed(gpu) => gpu,
            VulkanProbe::NoLoader | VulkanProbe::Retryable => GpuInfo::none(),
        };
        if definitive {
            let _ = self.gpu.set(gpu.clone());
        }
        let hardware = Hardware { gpu, cpu };
        log::info!("speech: hardware: {hardware:?}");
        Reading {
            hardware: effective(&hardware),
            definitive,
        }
    }
}

/// The hardware as the program sees it: what was read, with any debug override applied.
fn effective(read: &Hardware) -> Arc<Hardware> {
    Arc::new(apply(&DebugOverrides::from_env(), read))
}

/// Calls `read` until its answer is definitive, at most `attempts` times with `pause` between them,
/// and returns the last answer: a failure that may pass is settled in the background before anyone
/// decides that this computer has no graphics card.
pub fn read_until_definitive(
    attempts: usize,
    pause: Duration,
    mut read: impl FnMut() -> Reading,
) -> Reading {
    let mut answer = read();
    for _ in 1..attempts {
        if answer.definitive {
            break;
        }
        std::thread::sleep(pause);
        answer = read();
    }
    answer
}

#[cfg(test)]
mod tests;
