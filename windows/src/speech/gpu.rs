//! Hardware reading for speech recognition and local translation: Vulkan graphics card (kind, name,
//! device-local memory, Vulkan enumeration index) and processor facts (name, logical processors,
//! AVX2 support, system RAM).
//!
//! Asking the Vulkan loader needs no model and no engine: `vulkan-1.dll` is loaded dynamically and
//! lists the physical devices. Processor facts are read separately so a missing `vulkan-1.dll` still
//! leaves CPU translation possible.

use std::ffi::c_void;
use std::sync::OnceLock;

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{IsProcessorFeaturePresent, PF_AVX2_INSTRUCTIONS_AVAILABLE};
use windows::core::w;

use super::logic::Gpu;

/// One gibibyte in bytes.
#[allow(dead_code)]
pub const GIB: u64 = 1 << 30;

const VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO: u32 = 1;
const VK_SUCCESS: i32 = 0;
const VK_INCOMPLETE: i32 = 5;
const VK_DEVICE_TYPE_INTEGRATED_GPU: u32 = 1;
const VK_DEVICE_TYPE_DISCRETE_GPU: u32 = 2;
const VK_MEMORY_HEAP_DEVICE_LOCAL_BIT: u32 = 1;
const VK_MAX_PHYSICAL_DEVICE_NAME_SIZE: usize = 256;
const VK_MAX_MEMORY_TYPES: usize = 32;
const VK_MAX_MEMORY_HEAPS: usize = 16;

/// The chosen graphics card, or [`Gpu::None`] when there is no usable Vulkan device.
#[derive(Debug, Clone, PartialEq)]
pub struct GpuInfo {
    pub kind: Gpu,
    pub name: String,
    pub vram: u64,
    /// Position in `vkEnumeratePhysicalDevices`.
    pub index: u32,
}

impl GpuInfo {
    fn none() -> Self {
        Self { kind: Gpu::None, name: String::new(), vram: 0, index: 0 }
    }
}

/// Static facts about the processor and installed system memory.
#[derive(Debug, Clone, PartialEq)]
pub struct CpuInfo {
    pub name: String,
    pub logical: u32,
    pub avx2: bool,
    pub ram_total: u64,
}

/// Hardware facts read once per session.
#[derive(Debug, Clone, PartialEq)]
pub struct Hardware {
    pub gpu: GpuInfo,
    pub cpu: CpuInfo,
}

#[derive(Debug, Clone, PartialEq)]
struct DeviceInfo {
    kind: Gpu,
    name: String,
    vram: u64,
    index: u32,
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

#[repr(C)]
#[derive(Clone, Copy)]
struct MemoryType {
    property_flags: u32,
    heap_index: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MemoryHeap {
    size: u64,
    flags: u32,
}

#[repr(C)]
struct MemoryProperties {
    memory_type_count: u32,
    memory_types: [MemoryType; VK_MAX_MEMORY_TYPES],
    memory_heap_count: u32,
    memory_heaps: [MemoryHeap; VK_MAX_MEMORY_HEAPS],
}

impl MemoryProperties {
    const fn zeroed() -> Self {
        Self {
            memory_type_count: 0,
            memory_types: [MemoryType { property_flags: 0, heap_index: 0 }; VK_MAX_MEMORY_TYPES],
            memory_heap_count: 0,
            memory_heaps: [MemoryHeap { size: 0, flags: 0 }; VK_MAX_MEMORY_HEAPS],
        }
    }
}

#[repr(C)]
struct PhysicalDeviceProperties {
    api_version: u32,
    driver_version: u32,
    vendor_id: u32,
    device_id: u32,
    device_type: u32,
    device_name: [u8; VK_MAX_PHYSICAL_DEVICE_NAME_SIZE],
    pipeline_cache_uuid: [u8; 16],
    // `VkPhysicalDeviceLimits` (504 bytes, 8-byte aligned) + `VkPhysicalDeviceSparseProperties` (20 bytes, padded to 24).
    _tail: [u64; 66],
}

impl PhysicalDeviceProperties {
    const fn zeroed() -> Self {
        Self {
            api_version: 0,
            driver_version: 0,
            vendor_id: 0,
            device_id: 0,
            device_type: 0,
            device_name: [0; VK_MAX_PHYSICAL_DEVICE_NAME_SIZE],
            pipeline_cache_uuid: [0; 16],
            _tail: [0; 66],
        }
    }
}

const _: () = {
    assert!(std::mem::size_of::<MemoryProperties>() == 520);
    assert!(std::mem::align_of::<MemoryProperties>() == 8);
    assert!(std::mem::offset_of!(MemoryProperties, memory_heap_count) == 260);
    assert!(std::mem::offset_of!(MemoryProperties, memory_heaps) == 264);
    assert!(std::mem::size_of::<MemoryHeap>() == 16);
    assert!(std::mem::align_of::<MemoryHeap>() == 8);
    assert!(std::mem::offset_of!(PhysicalDeviceProperties, device_type) == 16);
    assert!(std::mem::offset_of!(PhysicalDeviceProperties, device_name) == 20);
    assert!(std::mem::align_of::<PhysicalDeviceProperties>() == 8);
    assert!(std::mem::size_of::<PhysicalDeviceProperties>() == 824);
};

type CreateInstance = unsafe extern "system" fn(*const InstanceCreateInfo, *const c_void, *mut *mut c_void) -> i32;
type DestroyInstance = unsafe extern "system" fn(*mut c_void, *const c_void);
type EnumerateDevices = unsafe extern "system" fn(*mut c_void, *mut u32, *mut *mut c_void) -> i32;
type GetProperties = unsafe extern "system" fn(*mut c_void, *mut PhysicalDeviceProperties);
type GetMemoryProperties = unsafe extern "system" fn(*mut c_void, *mut MemoryProperties);

impl From<&DeviceInfo> for GpuInfo {
    fn from(d: &DeviceInfo) -> Self {
        Self { kind: d.kind, name: d.name.clone(), vram: d.vram, index: d.index }
    }
}

/// Hardware facts of this PC, read once per session. Loads the Vulkan driver, so call it from a
/// worker thread; the answer is kept.
pub fn hardware() -> &'static Hardware {
    static HARDWARE: OnceLock<Hardware> = OnceLock::new();
    HARDWARE.get_or_init(|| {
        let hw = probe_hardware_with("vulkan-1.dll");
        log::info!(
            "speech: hardware: gpu={:?} {:?} ({} MiB, index {}), cpu={:?} ({} logical, avx2={}, ram={} MiB)",
            hw.gpu.kind,
            hw.gpu.name,
            hw.gpu.vram / (1 << 20),
            hw.gpu.index,
            hw.cpu.name,
            hw.cpu.logical,
            hw.cpu.avx2,
            hw.cpu.ram_total / (1 << 20),
        );
        hw
    })
}

/// The best graphics card Vulkan lists, or [`Gpu::None`] when there is no Vulkan or only a software
/// device. Loads the driver, so call it from a worker thread; the answer is kept.
pub fn detect() -> Gpu {
    hardware().gpu.kind
}

/// Currently available physical RAM in bytes, re-read on every call.
#[allow(dead_code)]
pub fn available_ram() -> u64 {
    memory_status().map_or(0, |m| m.ullAvailPhys)
}

fn probe_hardware_with(vulkan_library: &str) -> Hardware {
    let gpu = probe_vulkan(vulkan_library).unwrap_or_else(GpuInfo::none);
    let cpu = probe_cpu();
    Hardware { gpu, cpu }
}

fn probe_vulkan(library: &str) -> Option<GpuInfo> {
    // SAFETY: the entry points have the documented Vulkan 1.0 signatures; every handle is used only
    // between creating and destroying the instance, and the library outlives them.
    unsafe {
        let lib = libloading::Library::new(library).ok()?;
        let create: libloading::Symbol<CreateInstance> = lib.get(b"vkCreateInstance\0").ok()?;
        let destroy: libloading::Symbol<DestroyInstance> = lib.get(b"vkDestroyInstance\0").ok()?;
        let enumerate: libloading::Symbol<EnumerateDevices> = lib.get(b"vkEnumeratePhysicalDevices\0").ok()?;
        let properties: libloading::Symbol<GetProperties> = lib.get(b"vkGetPhysicalDeviceProperties\0").ok()?;
        let mem_properties: libloading::Symbol<GetMemoryProperties> =
            lib.get(b"vkGetPhysicalDeviceMemoryProperties\0").ok()?;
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
        let handles = enumerate_devices(*enumerate, instance);
        let mut devices = Vec::with_capacity(handles.len());
        for (idx, device) in handles.into_iter().enumerate() {
            let mut props = PhysicalDeviceProperties::zeroed();
            properties(device, &mut props);
            let mut mem = MemoryProperties::zeroed();
            mem_properties(device, &mut mem);
            let Ok(index) = u32::try_from(idx) else {
                break;
            };
            devices.push(DeviceInfo {
                kind: classify(props.device_type),
                name: parse_name(&props.device_name),
                vram: parse_heaps(&mem),
                index,
            });
        }
        destroy(instance, std::ptr::null());
        pick_device(&devices).map(GpuInfo::from)
    }
}

/// Enumerates Vulkan physical devices, retrying on `VK_INCOMPLETE` until the full list is returned
/// so each device keeps its position in the complete enumeration.
unsafe fn enumerate_devices(enumerate: EnumerateDevices, instance: *mut c_void) -> Vec<*mut c_void> {
    const MAX_ATTEMPTS: usize = 8;
    let mut devices = Vec::new();
    for _ in 0..MAX_ATTEMPTS {
        let mut count = 0u32;
        // SAFETY: `instance` is a valid VkInstance; a null buffer queries the device count.
        if unsafe { enumerate(instance, &mut count, std::ptr::null_mut()) } != VK_SUCCESS || count == 0 {
            return Vec::new();
        }
        devices.resize(count as usize, std::ptr::null_mut());
        // SAFETY: `devices` has room for `count` handles.
        let res = unsafe { enumerate(instance, &mut count, devices.as_mut_ptr()) };
        if res == VK_SUCCESS {
            devices.truncate(count as usize);
            return devices;
        }
        if res != VK_INCOMPLETE {
            return Vec::new();
        }
    }
    Vec::new()
}

fn probe_cpu() -> CpuInfo {
    let logical = std::thread::available_parallelism()
        .map(|n| u32::try_from(n.get()).unwrap_or(u32::MAX))
        .unwrap_or(1);
    // SAFETY: pure query of a documented processor feature flag.
    let avx2 = unsafe { IsProcessorFeaturePresent(PF_AVX2_INSTRUCTIONS_AVAILABLE).as_bool() };
    let ram_total = memory_status().map_or(0, |m| m.ullTotalPhys);
    CpuInfo { name: read_cpu_name(), logical, avx2, ram_total }
}

fn memory_status() -> Option<MEMORYSTATUSEX> {
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `dwLength` matches the size of `MEMORYSTATUSEX`.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok().map(|()| status)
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

/// Largest `DEVICE_LOCAL` heap in bytes, or 0 if there is none or the count is out of range.
fn parse_heaps(props: &MemoryProperties) -> u64 {
    let count = props.memory_heap_count as usize;
    if count > props.memory_heaps.len() {
        return 0;
    }
    props.memory_heaps[..count]
        .iter()
        .filter(|h| h.flags & VK_MEMORY_HEAP_DEVICE_LOCAL_BIT != 0)
        .map(|h| h.size)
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
    devices.iter().filter(|d| d.kind != Gpu::None).max_by(|a, b| {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn device(kind: Gpu, name: &str, vram: u64, index: u32) -> DeviceInfo {
        DeviceInfo { kind, name: name.into(), vram, index }
    }

    #[test]
    fn device_types_map_to_classes() {
        assert_eq!(classify(2), Gpu::Discrete);
        assert_eq!(classify(1), Gpu::Integrated);
        for other in [0, 3, 4, 99] {
            assert_eq!(classify(other), Gpu::None, "type {other} is not a usable card");
        }
    }

    #[test]
    fn heap_is_the_largest_device_local_one() {
        let mut props = MemoryProperties::zeroed();
        props.memory_heap_count = 3;
        props.memory_heaps[0] = MemoryHeap { size: 16 * GIB, flags: 0 };
        props.memory_heaps[1] = MemoryHeap { size: 12 * GIB, flags: VK_MEMORY_HEAP_DEVICE_LOCAL_BIT };
        props.memory_heaps[2] = MemoryHeap { size: 256 * (1 << 20), flags: VK_MEMORY_HEAP_DEVICE_LOCAL_BIT };
        assert_eq!(parse_heaps(&props), 12 * GIB);
    }

    #[test]
    fn heap_ignores_host_only_heaps() {
        let mut props = MemoryProperties::zeroed();
        props.memory_heap_count = 2;
        props.memory_heaps[0] = MemoryHeap { size: 32 * GIB, flags: 0 };
        props.memory_heaps[1] = MemoryHeap { size: 16 * GIB, flags: 2 };
        assert_eq!(parse_heaps(&props), 0);
    }

    #[test]
    fn garbled_heap_count_gives_zero() {
        let mut props = MemoryProperties::zeroed();
        props.memory_heap_count = 17;
        props.memory_heaps[0] = MemoryHeap { size: 12 * GIB, flags: VK_MEMORY_HEAP_DEVICE_LOCAL_BIT };
        assert_eq!(parse_heaps(&props), 0);
        props.memory_heap_count = u32::MAX;
        assert_eq!(parse_heaps(&props), 0);
    }

    #[test]
    fn device_name_stops_at_the_nul() {
        let mut buf = [b'X'; VK_MAX_PHYSICAL_DEVICE_NAME_SIZE];
        let text = b"AMD Radeon RX 6700 XT\0trailing garbage";
        buf[..text.len()].copy_from_slice(text);
        assert_eq!(parse_name(&buf), "AMD Radeon RX 6700 XT");
    }

    #[test]
    fn pick_prefers_discrete_then_memory_then_lowest_index() {
        let list = [
            device(Gpu::Integrated, "iGPU", 16 * GIB, 0),
            device(Gpu::Discrete, "Small", 8 * GIB, 1),
            device(Gpu::Discrete, "Big-Second", 12 * GIB, 3),
            device(Gpu::Discrete, "Big-First", 12 * GIB, 2),
        ];
        let picked = pick_device(&list).expect("a discrete card is present");
        assert_eq!(picked.name, "Big-First");
        assert_eq!(picked.index, 2);
    }

    #[test]
    fn integrated_is_picked_only_without_a_discrete_card() {
        let only_integrated = [
            device(Gpu::Integrated, "iGPU-Small", 2 * GIB, 0),
            device(Gpu::Integrated, "iGPU-Big", 4 * GIB, 1),
        ];
        let picked = pick_device(&only_integrated).expect("integrated card is picked when no discrete exists");
        assert_eq!(picked.name, "iGPU-Big");
        assert_eq!(picked.index, 1);

        let with_discrete = [
            device(Gpu::Integrated, "iGPU-Big", 16 * GIB, 0),
            device(Gpu::Discrete, "dGPU-Small", 2 * GIB, 1),
        ];
        let picked = pick_device(&with_discrete).expect("discrete card wins");
        assert_eq!(picked.name, "dGPU-Small");
    }

    #[test]
    fn software_devices_are_never_picked() {
        let list = [
            device(Gpu::None, "llvmpipe", 32 * GIB, 0),
            device(Gpu::None, "SwiftShader", 16 * GIB, 1),
        ];
        assert_eq!(pick_device(&list), None);
        assert_eq!(pick_device(&[]), None);
    }

    #[test]
    fn hybrid_laptop_keeps_the_discrete_cards_own_index() {
        let list = [
            device(Gpu::Integrated, "Intel Iris Xe", 8 * GIB, 0),
            device(Gpu::Discrete, "NVIDIA RTX 4060", 8 * GIB, 1),
        ];
        let picked = pick_device(&list).expect("discrete card on hybrid laptop");
        assert_eq!(picked.kind, Gpu::Discrete);
        assert_eq!(picked.index, 1);
    }

    #[test]
    fn struct_layout_matches_the_vulkan_abi() {
        assert_eq!(std::mem::size_of::<MemoryProperties>(), 520);
        assert_eq!(std::mem::align_of::<MemoryProperties>(), 8);
        assert_eq!(std::mem::offset_of!(MemoryProperties, memory_heap_count), 260);
        assert_eq!(std::mem::offset_of!(MemoryProperties, memory_heaps), 264);
        assert_eq!(std::mem::size_of::<MemoryHeap>(), 16);
        assert_eq!(std::mem::align_of::<MemoryHeap>(), 8);
        assert_eq!(std::mem::offset_of!(PhysicalDeviceProperties, device_type), 16);
        assert_eq!(std::mem::offset_of!(PhysicalDeviceProperties, device_name), 20);
        assert_eq!(std::mem::align_of::<PhysicalDeviceProperties>(), 8);
        assert_eq!(std::mem::size_of::<PhysicalDeviceProperties>(), 824);
    }

    #[test]
    fn missing_vulkan_still_gives_cpu_facts() {
        let hw = probe_hardware_with("lanterna-nonexistent-vulkan-1.dll");
        assert_eq!(hw.gpu, GpuInfo::none());
        assert!(hw.cpu.logical >= 1);
        assert!(hw.cpu.ram_total > 0);
        assert!(!hw.cpu.name.is_empty());
    }

    #[test]
    fn detecting_never_panics_and_is_stable() {
        let first = hardware();
        let second = hardware();
        assert_eq!(first, second);
        assert_eq!(detect(), first.gpu.kind);
        assert_eq!(detect(), detect());
        let _ = available_ram();
    }
}
