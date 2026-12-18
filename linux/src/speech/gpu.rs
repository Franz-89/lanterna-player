//! Hardware reading for speech recognition and local translation: the Vulkan graphics card (kind,
//! name, device-local memory, Vulkan enumeration index) and the processor facts (name, logical
//! processors, vector instructions, system memory).
//!
//! Asking the loader needs no model and no engine: `libvulkan.so.1` lists the physical devices
//! (the same loader the whisper and llama engines use, in the Flatpak too, where the GL runtime
//! provides it). The processor and memory facts come from `/proc`, which the sandbox leaves
//! readable, so a missing Vulkan loader still leaves the processor path possible.

use std::ffi::{CStr, c_void};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use super::logic::Gpu;

/// One gibibyte in bytes.
pub const GIB: u64 = 1 << 30;

const VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO: u32 = 1;
const VK_SUCCESS: i32 = 0;
const VK_INCOMPLETE: i32 = 5;
const VK_DEVICE_TYPE_INTEGRATED_GPU: u32 = 1;
const VK_DEVICE_TYPE_DISCRETE_GPU: u32 = 2;
const VK_MEMORY_HEAP_DEVICE_LOCAL_BIT: u32 = 1;
const MAX_PHYSICAL_DEVICES: usize = 64;
const MAX_ENUM_ATTEMPTS: usize = 8;
/// `VkPhysicalDeviceProperties` is 824 bytes: the device type is a `u32` at offset 16 and the
/// 256-byte device name starts at offset 20.
const PROPERTIES_BYTES: usize = 1024;
const DEVICE_TYPE_OFFSET: usize = 16;
const DEVICE_NAME_OFFSET: usize = 20;
const DEVICE_NAME_BYTES: usize = 256;
/// `VkPhysicalDeviceMemoryProperties` is 520 bytes: a type count, 32 types of 8 bytes, a heap count
/// at offset 260, then 16 heaps of 16 bytes (a `u64` size and a `u32` flags) from offset 264.
const MEMORY_BYTES: usize = 1024;
const HEAP_COUNT_OFFSET: usize = 260;
const HEAPS_OFFSET: usize = 264;
const HEAP_BYTES: usize = 16;
const MAX_MEMORY_HEAPS: usize = 16;

/// The chosen graphics card, or [`Gpu::None`] when there is no usable Vulkan device.
#[derive(Debug, Clone, PartialEq)]
pub struct GpuInfo {
    pub kind: Gpu,
    pub name: String,
    /// The largest device-local heap, in bytes.
    pub vram: u64,
    /// Position in `vkEnumeratePhysicalDevices`: what `GGML_VK_VISIBLE_DEVICES` counts.
    pub index: u32,
}

impl GpuInfo {
    fn none() -> Self {
        Self {
            kind: Gpu::None,
            name: String::new(),
            vram: 0,
            index: 0,
        }
    }
}

/// Static facts about the processor and the installed system memory.
#[derive(Debug, Clone, PartialEq)]
pub struct CpuInfo {
    pub name: String,
    pub logical: u32,
    /// The vector instructions the translation engine needs: AVX2 on x86-64, and on ARM the NEON
    /// every 64-bit ARM processor has.
    pub avx2: bool,
    pub ram_total: u64,
}

/// Hardware facts read once per session.
#[derive(Debug, Clone, PartialEq)]
pub struct Hardware {
    pub gpu: GpuInfo,
    pub cpu: CpuInfo,
}

#[repr(C)]
struct InstanceCreateInfo {
    s_type: u32,
    next: *const c_void,
    flags: u32,
    application_info: *const c_void,
    layer_count: u32,
    layers: *const *const u8,
    extension_count: u32,
    extensions: *const *const u8,
}

type CreateInstance =
    unsafe extern "C" fn(*const InstanceCreateInfo, *const c_void, *mut *mut c_void) -> i32;
type DestroyInstance = unsafe extern "C" fn(*mut c_void, *const c_void);
type EnumerateDevices = unsafe extern "C" fn(*mut c_void, *mut u32, *mut *mut c_void) -> i32;
type GetProperties = unsafe extern "C" fn(*mut c_void, *mut u8);
type GetMemoryProperties = unsafe extern "C" fn(*mut c_void, *mut u8);

static HARDWARE: OnceLock<Arc<Hardware>> = OnceLock::new();

/// The hardware if it has been read already; never loads a driver, so the window thread may ask.
pub fn known() -> Option<Arc<Hardware>> {
    HARDWARE.get().map(Arc::clone)
}

/// The hardware of this computer, read once (the answer is kept). Loads the driver, so call it
/// from a worker thread.
pub fn hardware() -> Arc<Hardware> {
    Arc::clone(HARDWARE.get_or_init(|| {
        let gpu = first_usable(probe_gpu, PROBE_ATTEMPTS, PROBE_PAUSE);
        let hw = Hardware {
            gpu,
            cpu: probe_cpu(),
        };
        log::info!("speech: hardware: {hw:?}");
        Arc::new(hw)
    }))
}

/// A fixed machine for tests: a card of `kind` with `vram_gib` GiB, a processor that meets every
/// requirement and 16 GiB of memory.
#[cfg(test)]
pub fn test_hardware(kind: Gpu, vram_gib: u64) -> Arc<Hardware> {
    Arc::new(Hardware {
        gpu: GpuInfo {
            kind,
            name: "Test card".into(),
            vram: vram_gib * GIB,
            index: 0,
        },
        cpu: CpuInfo {
            name: "Test CPU".into(),
            logical: 8,
            avx2: true,
            ram_total: 16 * GIB,
        },
    })
}

/// The best graphics card Vulkan lists, or [`Gpu::None`].
pub fn detect() -> Gpu {
    hardware().gpu.kind
}

/// The memory the system can give a program now, in bytes (`MemAvailable`).
pub fn available_ram() -> u64 {
    std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|text| parse_meminfo(&text, "MemAvailable"))
        .unwrap_or(0)
}

/// How often the loader is asked while it reports no usable card, and the pause between asks. A
/// driver that is still starting (a virtual GPU, a card waking up) can fail one enumeration and
/// answer the next; a machine without a card just pays a few quick extra asks, once.
const PROBE_ATTEMPTS: u32 = 3;
const PROBE_PAUSE: Duration = Duration::from_millis(150);

/// The first answer of `probe` that names a usable card; no card if none of the `attempts` does.
fn first_usable(
    mut probe: impl FnMut() -> Option<GpuInfo>,
    attempts: u32,
    pause: Duration,
) -> GpuInfo {
    for attempt in 0..attempts {
        if attempt > 0 {
            std::thread::sleep(pause);
        }
        if let Some(gpu) = probe().filter(|g| g.kind != Gpu::None) {
            return gpu;
        }
    }
    GpuInfo::none()
}

/// Looks one symbol up in the loaded library; `None` when it is missing.
///
/// # Safety
/// `T` must be the function pointer type of the symbol.
unsafe fn symbol<T: Copy>(lib: *mut c_void, name: &CStr) -> Option<T> {
    // SAFETY: `lib` is a live handle from `dlopen`; the caller vouches for `T`.
    let ptr = unsafe { libc::dlsym(lib, name.as_ptr()) };
    // SAFETY: a non-null symbol address is read as the function pointer type the caller names.
    (!ptr.is_null()).then(|| unsafe { std::mem::transmute_copy::<*mut c_void, T>(&ptr) })
}

fn probe_gpu() -> Option<GpuInfo> {
    // SAFETY: the entry points have the documented Vulkan 1.0 signatures; every handle is used only
    // between creating and destroying the instance, and the library stays loaded until the end.
    unsafe {
        let lib = libc::dlopen(
            c"libvulkan.so.1".as_ptr(),
            libc::RTLD_NOW | libc::RTLD_LOCAL,
        );
        if lib.is_null() {
            return None;
        }
        let best = probe_loaded(lib);
        libc::dlclose(lib);
        best
    }
}

#[derive(Debug, Clone, PartialEq)]
struct DeviceInfo {
    kind: Gpu,
    name: String,
    vram: u64,
    index: u32,
}

/// # Safety
/// `lib` is a live handle of the Vulkan loader.
unsafe fn probe_loaded(lib: *mut c_void) -> Option<GpuInfo> {
    // SAFETY: see `symbol` and `probe_gpu`.
    unsafe {
        let create: CreateInstance = symbol(lib, c"vkCreateInstance")?;
        let destroy: DestroyInstance = symbol(lib, c"vkDestroyInstance")?;
        let enumerate: EnumerateDevices = symbol(lib, c"vkEnumeratePhysicalDevices")?;
        let properties: GetProperties = symbol(lib, c"vkGetPhysicalDeviceProperties")?;
        let memory: GetMemoryProperties = symbol(lib, c"vkGetPhysicalDeviceMemoryProperties")?;
        let info = InstanceCreateInfo {
            s_type: VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO,
            next: std::ptr::null(),
            flags: 0,
            application_info: std::ptr::null(),
            layer_count: 0,
            layers: std::ptr::null(),
            extension_count: 0,
            extensions: std::ptr::null(),
        };
        let mut instance: *mut c_void = std::ptr::null_mut();
        if create(&info, std::ptr::null(), &mut instance) != VK_SUCCESS || instance.is_null() {
            return None;
        }
        let handles = list_devices(instance, enumerate);
        let mut devices = Vec::new();
        for (index, device) in handles.into_iter().enumerate() {
            let mut props = [0u8; PROPERTIES_BYTES];
            properties(device, props.as_mut_ptr());
            let mut mem = [0u8; MEMORY_BYTES];
            memory(device, mem.as_mut_ptr());
            devices.push(device_from(&props, &mem, index as u32));
        }
        destroy(instance, std::ptr::null());
        Some(
            pick_device(&devices)
                .map(|d| GpuInfo {
                    kind: d.kind,
                    name: d.name.clone(),
                    vram: d.vram,
                    index: d.index,
                })
                .unwrap_or_else(GpuInfo::none),
        )
    }
}

/// The physical devices of `instance`, in the loader's order. A buffer that was too small
/// (`VK_INCOMPLETE`) is asked again, a few times; an absurd count is refused.
///
/// # Safety
/// `instance` is a live instance and `enumerate` its `vkEnumeratePhysicalDevices`.
unsafe fn list_devices(instance: *mut c_void, enumerate: EnumerateDevices) -> Vec<*mut c_void> {
    let mut count = 0u32;
    // SAFETY: a null buffer asks only for the count.
    if unsafe { enumerate(instance, &mut count, std::ptr::null_mut()) } != VK_SUCCESS || count == 0
    {
        return Vec::new();
    }
    for _ in 0..MAX_ENUM_ATTEMPTS {
        let want = count as usize;
        if want == 0 || want > MAX_PHYSICAL_DEVICES {
            return Vec::new();
        }
        let mut devices = vec![std::ptr::null_mut::<c_void>(); want];
        // SAFETY: the buffer holds `count` handles.
        let status = unsafe { enumerate(instance, &mut count, devices.as_mut_ptr()) };
        if status == VK_INCOMPLETE {
            continue;
        }
        if status < VK_SUCCESS {
            return Vec::new();
        }
        devices.truncate((count as usize).min(want));
        return devices;
    }
    Vec::new()
}

fn device_from(props: &[u8], mem: &[u8], index: u32) -> DeviceInfo {
    let kind = props
        .get(DEVICE_TYPE_OFFSET..DEVICE_TYPE_OFFSET + 4)
        .and_then(|b| b.try_into().ok())
        .map_or(Gpu::None, |b| classify(u32::from_ne_bytes(b)));
    DeviceInfo {
        kind,
        name: parse_name(&props[DEVICE_NAME_OFFSET..DEVICE_NAME_OFFSET + DEVICE_NAME_BYTES]),
        vram: parse_heaps(mem),
        index,
    }
}

/// The largest device-local heap of a `VkPhysicalDeviceMemoryProperties` buffer; 0 for a garbled
/// heap count.
fn parse_heaps(mem: &[u8]) -> u64 {
    let Some(count) = mem
        .get(HEAP_COUNT_OFFSET..HEAP_COUNT_OFFSET + 4)
        .and_then(|b| b.try_into().ok())
        .map(u32::from_ne_bytes)
    else {
        return 0;
    };
    let count = count as usize;
    if count > MAX_MEMORY_HEAPS {
        return 0;
    }
    (0..count)
        .filter_map(|i| {
            let at = HEAPS_OFFSET + i * HEAP_BYTES;
            let size = u64::from_ne_bytes(mem.get(at..at + 8)?.try_into().ok()?);
            let flags = u32::from_ne_bytes(mem.get(at + 8..at + 12)?.try_into().ok()?);
            (flags & VK_MEMORY_HEAP_DEVICE_LOCAL_BIT != 0).then_some(size)
        })
        .max()
        .unwrap_or(0)
}

/// Decodes a NUL-terminated UTF-8 Vulkan device name buffer.
fn parse_name(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).trim().to_string()
}

fn gpu_rank(kind: Gpu) -> u8 {
    match kind {
        Gpu::None => 0,
        Gpu::Integrated => 1,
        Gpu::Discrete => 2,
    }
}

/// Picks the discrete card with the most device-local memory (lowest index on a tie), else the
/// integrated card with the most memory (lowest index on a tie), else `None`.
fn pick_device(devices: &[DeviceInfo]) -> Option<&DeviceInfo> {
    devices
        .iter()
        .filter(|d| d.kind != Gpu::None)
        .max_by(|a, b| {
            gpu_rank(a.kind)
                .cmp(&gpu_rank(b.kind))
                .then_with(|| a.vram.cmp(&b.vram))
                .then_with(|| b.index.cmp(&a.index))
        })
}

/// The class of a `VkPhysicalDeviceType`: discrete and integrated cards count, the rest (virtual,
/// software, unknown) does not.
fn classify(device_type: u32) -> Gpu {
    match device_type {
        VK_DEVICE_TYPE_DISCRETE_GPU => Gpu::Discrete,
        VK_DEVICE_TYPE_INTEGRATED_GPU => Gpu::Integrated,
        _ => Gpu::None,
    }
}

fn probe_cpu() -> CpuInfo {
    let meminfo = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let cpuinfo = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    // SAFETY: a plain query of the number of online processors.
    let online = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) };
    CpuInfo {
        name: parse_cpu_name(&cpuinfo),
        logical: u32::try_from(online).ok().filter(|n| *n > 0).unwrap_or(1),
        avx2: has_vector_unit(),
        ram_total: parse_meminfo(&meminfo, "MemTotal").unwrap_or(0),
    }
}

#[cfg(target_arch = "x86_64")]
fn has_vector_unit() -> bool {
    std::arch::is_x86_feature_detected!("avx2")
}

/// Every 64-bit ARM processor has NEON, which the engine uses there.
#[cfg(target_arch = "aarch64")]
fn has_vector_unit() -> bool {
    true
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
fn has_vector_unit() -> bool {
    false
}

/// A value of `/proc/meminfo` (`MemTotal:  16384 kB`) in bytes.
fn parse_meminfo(text: &str, key: &str) -> Option<u64> {
    text.lines().find_map(|line| {
        let (name, rest) = line.split_once(':')?;
        if name.trim() != key {
            return None;
        }
        let mut parts = rest.split_whitespace();
        let value: u64 = parts.next()?.parse().ok()?;
        let unit = match parts.next() {
            Some("kB") | None => 1024,
            Some("mB") | Some("MB") => 1024 * 1024,
            Some(_) => return None,
        };
        value.checked_mul(unit)
    })
}

/// The processor's name from `/proc/cpuinfo`: the model name on x86, the model or hardware name
/// where ARM gives one, otherwise the ARM implementer and part numbers that identify the core.
fn parse_cpu_name(text: &str) -> String {
    let field = |key: &str| {
        text.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            (name.trim().eq_ignore_ascii_case(key))
                .then(|| value.trim().to_string())
                .filter(|v| !v.is_empty())
        })
    };
    for key in ["model name", "Model", "Hardware", "cpu model"] {
        if let Some(name) = field(key) {
            return name;
        }
    }
    match (field("CPU implementer"), field("CPU part")) {
        (Some(implementer), Some(part)) => format!("ARM {implementer} {part}"),
        _ => "Unknown processor".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(kind: Gpu, name: &str, vram: u64, index: u32) -> DeviceInfo {
        DeviceInfo {
            kind,
            name: name.into(),
            vram,
            index,
        }
    }

    fn card(kind: Gpu) -> GpuInfo {
        GpuInfo {
            kind,
            name: "card".into(),
            vram: GIB,
            index: 0,
        }
    }

    #[test]
    fn device_types_map_to_classes() {
        assert_eq!(classify(2), Gpu::Discrete);
        assert_eq!(classify(1), Gpu::Integrated);
        for other in [0, 3, 4, 99] {
            assert_eq!(
                classify(other),
                Gpu::None,
                "type {other} is not a usable card"
            );
        }
    }

    #[test]
    fn a_failed_first_ask_does_not_decide_the_answer() {
        let mut calls = 0;
        let found = first_usable(
            || {
                calls += 1;
                (calls == 2).then(|| card(Gpu::Discrete))
            },
            3,
            Duration::ZERO,
        );
        assert_eq!((found.kind, calls), (Gpu::Discrete, 2));
        let mut calls = 0;
        let found = first_usable(
            || {
                calls += 1;
                Some(card(Gpu::None))
            },
            3,
            Duration::ZERO,
        );
        assert_eq!((found, calls), (GpuInfo::none(), 3));
    }

    #[test]
    fn pick_prefers_discrete_then_memory_then_lowest_index() {
        let devices = [
            device(Gpu::Integrated, "iGPU", 8 * GIB, 0),
            device(Gpu::Discrete, "small", 4 * GIB, 1),
            device(Gpu::Discrete, "big", 12 * GIB, 2),
            device(Gpu::Discrete, "big twin", 12 * GIB, 3),
        ];
        assert_eq!(pick_device(&devices).unwrap().name, "big");
        assert_eq!(pick_device(&devices[..2]).unwrap().name, "small");
    }

    #[test]
    fn integrated_is_picked_only_without_a_discrete_card_and_software_never() {
        let integrated = [
            device(Gpu::None, "llvmpipe", 16 * GIB, 0),
            device(Gpu::Integrated, "iGPU", GIB, 1),
        ];
        let picked = pick_device(&integrated).unwrap();
        assert_eq!((picked.kind, picked.index), (Gpu::Integrated, 1));
        assert!(pick_device(&[device(Gpu::None, "llvmpipe", GIB, 0)]).is_none());
        assert!(pick_device(&[]).is_none());
    }

    #[test]
    fn a_hybrid_laptop_keeps_the_discrete_cards_own_index() {
        let devices = [
            device(Gpu::Integrated, "Intel", 2 * GIB, 0),
            device(Gpu::Discrete, "NVIDIA", 8 * GIB, 1),
        ];
        assert_eq!(pick_device(&devices).unwrap().index, 1);
    }

    fn memory(heaps: &[(u64, u32)], count: u32) -> Vec<u8> {
        let mut buf = vec![0u8; MEMORY_BYTES];
        buf[HEAP_COUNT_OFFSET..HEAP_COUNT_OFFSET + 4].copy_from_slice(&count.to_ne_bytes());
        for (i, (size, flags)) in heaps.iter().enumerate() {
            let at = HEAPS_OFFSET + i * HEAP_BYTES;
            buf[at..at + 8].copy_from_slice(&size.to_ne_bytes());
            buf[at + 8..at + 12].copy_from_slice(&flags.to_ne_bytes());
        }
        buf
    }

    #[test]
    fn the_memory_is_the_largest_device_local_heap() {
        let mem = memory(&[(32 * GIB, 0), (8 * GIB, 1), (2 * GIB, 1)], 3);
        assert_eq!(parse_heaps(&mem), 8 * GIB);
        assert_eq!(parse_heaps(&memory(&[(32 * GIB, 0)], 1)), 0);
        assert_eq!(parse_heaps(&memory(&[(GIB, 1)], 99)), 0, "a garbled count");
        assert_eq!(parse_heaps(&[]), 0);
    }

    #[test]
    fn the_device_name_stops_at_the_nul() {
        let mut props = vec![0u8; PROPERTIES_BYTES];
        props[DEVICE_TYPE_OFFSET..DEVICE_TYPE_OFFSET + 4].copy_from_slice(&2u32.to_ne_bytes());
        let name = b"  AMD Radeon RX 6700 XT \0garbage";
        props[DEVICE_NAME_OFFSET..DEVICE_NAME_OFFSET + name.len()].copy_from_slice(name);
        let d = device_from(&props, &memory(&[(12 * GIB, 1)], 1), 3);
        assert_eq!(
            d,
            device(Gpu::Discrete, "AMD Radeon RX 6700 XT", 12 * GIB, 3)
        );
    }

    #[test]
    fn meminfo_values_are_read_in_bytes() {
        let text = "MemTotal:       16384 kB\nMemFree:  1 kB\nMemAvailable:    8192 kB\n";
        assert_eq!(parse_meminfo(text, "MemTotal"), Some(16384 * 1024));
        assert_eq!(parse_meminfo(text, "MemAvailable"), Some(8192 * 1024));
        assert_eq!(parse_meminfo(text, "Swap"), None);
        assert_eq!(parse_meminfo("MemTotal: x kB", "MemTotal"), None);
    }

    #[test]
    fn the_processor_name_comes_from_the_best_field_there_is() {
        let x86 = "processor : 0\nmodel name\t: AMD Ryzen 7 5800X 8-Core Processor\nflags : avx2\n";
        assert_eq!(parse_cpu_name(x86), "AMD Ryzen 7 5800X 8-Core Processor");
        let pi = "processor : 0\nHardware : BCM2711\nModel : Raspberry Pi 4\n";
        assert_eq!(parse_cpu_name(pi), "Raspberry Pi 4");
        let arm = "processor : 0\nCPU implementer : 0x61\nCPU part : 0x023\n";
        assert_eq!(parse_cpu_name(arm), "ARM 0x61 0x023");
        assert_eq!(parse_cpu_name(""), "Unknown processor");
    }

    #[test]
    fn the_hardware_is_read_once_and_has_processor_facts() {
        let hw = hardware();
        assert_eq!(hw, hardware());
        assert!(hw.cpu.logical >= 1);
        assert!(hw.cpu.ram_total > 0);
        assert_eq!(detect(), hw.gpu.kind);
        assert!(available_ram() > 0);
    }
}
