//! Hardware reading for speech recognition and local translation: Vulkan graphics card (kind, name,
//! device-local memory, Vulkan enumeration index) and processor facts (name, logical processors,
//! AVX2 support, system RAM).
//!
//! Asking the Vulkan loader needs no model and no engine: `vulkan-1.dll` is loaded dynamically and
//! lists the physical devices. Processor facts are read separately so a missing `vulkan-1.dll` still
//! leaves CPU translation possible.

use std::ffi::c_void;
use std::marker::PhantomData;
use std::sync::{Mutex, OnceLock};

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
const MAX_PHYSICAL_DEVICES: usize = 64;
const MAX_ENUM_ATTEMPTS: usize = 8;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EnumerateError {
    /// Non-retryable failure (driver error, bogus/oversized count, null handle, allocation failure).
    Failed,
    /// Enumeration kept returning `VK_INCOMPLETE` up to the retry limit; caller may retry later.
    Retryable,
}

#[derive(Debug, Clone, PartialEq)]
enum VulkanProbe {
    /// Definitive result: either the chosen card or `GpuInfo::none()`.
    Ready(GpuInfo),
    /// Retryable enumeration failure: fall back to CPU for now without caching `Gpu::None`.
    Retryable,
}

struct InstanceGuard<'lib> {
    instance: *mut c_void,
    destroy: DestroyInstance,
    _lib: PhantomData<&'lib ()>,
}

impl<'lib> InstanceGuard<'lib> {
    fn new<T: ?Sized>(_owner: &'lib T, instance: *mut c_void, destroy: DestroyInstance) -> Self {
        Self { instance, destroy, _lib: PhantomData }
    }

    fn raw(&self) -> *mut c_void {
        self.instance
    }
}

impl Drop for InstanceGuard<'_> {
    fn drop(&mut self) {
        if !self.instance.is_null() {
            // SAFETY: `self.instance` was created by `vkCreateInstance` and `'lib` guarantees the
            // Vulkan library outlives this guard, so `vkDestroyInstance` runs before unload even on unwind.
            unsafe { (self.destroy)(self.instance, std::ptr::null()) };
        }
    }
}

struct HardwareCache {
    gpu: Mutex<Option<GpuInfo>>,
    cpu: OnceLock<CpuInfo>,
}

impl HardwareCache {
    const fn new() -> Self {
        Self { gpu: Mutex::new(None), cpu: OnceLock::new() }
    }

    #[cfg(test)]
    fn get_or_probe<G, C>(&self, probe_gpu: G, probe_cpu: C) -> Hardware
    where
        G: FnOnce() -> VulkanProbe,
        C: FnOnce() -> CpuInfo,
    {
        self.get_or_probe_status(probe_gpu, probe_cpu).0
    }

    /// The hardware and whether it is definitive: `false` when the card enumeration only failed in a
    /// retryable way, so the card (or its absence) is not known yet.
    fn get_or_probe_status<G, C>(&self, probe_gpu: G, probe_cpu: C) -> (Hardware, bool)
    where
        G: FnOnce() -> VulkanProbe,
        C: FnOnce() -> CpuInfo,
    {
        let cpu = self.cpu.get_or_init(probe_cpu).clone();
        let mut slot = self.gpu.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(gpu) = slot.as_ref() {
            return (Hardware { gpu: gpu.clone(), cpu }, true);
        }
        match probe_gpu() {
            VulkanProbe::Ready(gpu) => {
                let hw = Hardware { gpu: gpu.clone(), cpu };
                *slot = Some(gpu);
                (hw, true)
            }
            VulkanProbe::Retryable => {
                log::warn!("speech: vulkan device enumeration hit retry limit; using CPU fallback for now");
                (Hardware { gpu: GpuInfo::none(), cpu }, false)
            }
        }
    }
}

/// Hardware facts of this PC, cached once a definitive Vulkan probe finishes. Loads the Vulkan
/// driver, so call it from a worker thread; a retryable enumeration failure falls back to the CPU
/// without caching `Gpu::None` for the rest of the session.
pub fn hardware() -> Hardware {
    hardware_status().0
}

/// Like [`hardware`], also saying whether the answer is definitive: `false` when the card enumeration
/// only failed in a retryable way, so the card is not known and the CPU fallback is provisional.
pub fn hardware_status() -> (Hardware, bool) {
    static HARDWARE: HardwareCache = HardwareCache::new();
    let mut probed = false;
    let (hw, definitive) = HARDWARE.get_or_probe_status(
        || {
            probed = true;
            probe_vulkan("vulkan-1.dll")
        },
        probe_cpu,
    );
    if probed {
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
    }
    (hw, definitive)
}

/// Calls `probe` until its answer is definitive, at most `attempts` times with `pause` between them,
/// and returns the last answer. A retryable enumeration failure is thus settled in the background
/// before anyone decides that this PC has no graphics card.
pub fn probe_until_definitive(attempts: usize, pause: std::time::Duration, mut probe: impl FnMut() -> (Hardware, bool)) -> (Hardware, bool) {
    let mut answer = probe();
    for _ in 1..attempts {
        if answer.1 {
            break;
        }
        std::thread::sleep(pause);
        answer = probe();
    }
    answer
}

/// The best graphics card Vulkan lists, or [`Gpu::None`] when there is no Vulkan or only a software
/// device. Loads the driver, so call it from a worker thread; the answer is kept.
#[allow(dead_code)]
pub fn detect() -> Gpu {
    hardware().gpu.kind
}

/// Currently available physical RAM in bytes, re-read on every call.
#[allow(dead_code)]
pub fn available_ram() -> u64 {
    memory_status().map_or(0, |m| m.ullAvailPhys)
}

#[cfg(test)]
fn probe_hardware_with(vulkan_library: &str) -> Hardware {
    let gpu = match probe_vulkan(vulkan_library) {
        VulkanProbe::Ready(gpu) => gpu,
        VulkanProbe::Retryable => GpuInfo::none(),
    };
    let cpu = probe_cpu();
    Hardware { gpu, cpu }
}

fn probe_vulkan(library: &str) -> VulkanProbe {
    // SAFETY: the entry points have the documented Vulkan 1.0 signatures; every handle is used only
    // while `guard` is alive, and `guard` borrows `lib` so `vkDestroyInstance` always runs before
    // `lib` unloads, including on unwind.
    unsafe {
        let Ok(lib) = libloading::Library::new(library) else {
            return VulkanProbe::Ready(GpuInfo::none());
        };
        let Ok(create): Result<libloading::Symbol<CreateInstance>, _> = lib.get(b"vkCreateInstance\0") else {
            return VulkanProbe::Ready(GpuInfo::none());
        };
        let Ok(destroy): Result<libloading::Symbol<DestroyInstance>, _> = lib.get(b"vkDestroyInstance\0") else {
            return VulkanProbe::Ready(GpuInfo::none());
        };
        let Ok(enumerate): Result<libloading::Symbol<EnumerateDevices>, _> =
            lib.get(b"vkEnumeratePhysicalDevices\0")
        else {
            return VulkanProbe::Ready(GpuInfo::none());
        };
        let Ok(properties): Result<libloading::Symbol<GetProperties>, _> =
            lib.get(b"vkGetPhysicalDeviceProperties\0")
        else {
            return VulkanProbe::Ready(GpuInfo::none());
        };
        let Ok(mem_properties): Result<libloading::Symbol<GetMemoryProperties>, _> =
            lib.get(b"vkGetPhysicalDeviceMemoryProperties\0")
        else {
            return VulkanProbe::Ready(GpuInfo::none());
        };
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
            return VulkanProbe::Ready(GpuInfo::none());
        }
        let guard = InstanceGuard::new(&lib, instance, *destroy);
        let handles = match enumerate_devices(*enumerate, guard.raw()) {
            Ok(handles) => handles,
            Err(EnumerateError::Retryable) => return VulkanProbe::Retryable,
            Err(EnumerateError::Failed) => return VulkanProbe::Ready(GpuInfo::none()),
        };
        let devices = query_devices(&handles, *properties, *mem_properties);
        VulkanProbe::Ready(pick_device(&devices).map(GpuInfo::from).unwrap_or_else(GpuInfo::none))
    }
}

/// Clears `handles` and reserves space for `count` null slots without aborting on allocation failure.
fn prepare_handle_buffer(handles: &mut Vec<*mut c_void>, count: usize) -> bool {
    handles.clear();
    if handles.try_reserve_exact(count).is_err() {
        return false;
    }
    handles.resize(count, std::ptr::null_mut());
    true
}

/// Enumerates Vulkan physical devices, growing the buffer on `VK_INCOMPLETE` until the full list is
/// returned so each device keeps its position in the complete enumeration.
unsafe fn enumerate_devices(
    enumerate: EnumerateDevices,
    instance: *mut c_void,
) -> Result<Vec<*mut c_void>, EnumerateError> {
    unsafe { enumerate_devices_with_limit(enumerate, instance, MAX_PHYSICAL_DEVICES, MAX_ENUM_ATTEMPTS) }
}

unsafe fn enumerate_devices_with_limit(
    enumerate: EnumerateDevices,
    instance: *mut c_void,
    max_devices: usize,
    max_attempts: usize,
) -> Result<Vec<*mut c_void>, EnumerateError> {
    let mut initial = 0u32;
    // SAFETY: `instance` is a valid VkInstance; a null buffer queries the device count.
    if unsafe { enumerate(instance, &mut initial, std::ptr::null_mut()) } != VK_SUCCESS {
        return Err(EnumerateError::Failed);
    }
    if initial == 0 {
        return Ok(Vec::new());
    }
    let mut capacity = initial as usize;
    if capacity > max_devices {
        return Err(EnumerateError::Failed);
    }

    let mut handles = Vec::new();
    for _ in 0..max_attempts {
        if capacity > max_devices || !prepare_handle_buffer(&mut handles, capacity) {
            return Err(EnumerateError::Failed);
        }
        let Ok(mut count) = u32::try_from(capacity) else {
            return Err(EnumerateError::Failed);
        };
        // SAFETY: `handles` has `capacity` freshly cleared null slots.
        let res = unsafe { enumerate(instance, &mut count, handles.as_mut_ptr()) };
        if res == VK_SUCCESS {
            let returned = count as usize;
            if returned > capacity {
                return Err(EnumerateError::Failed);
            }
            handles.truncate(returned);
            if handles.iter().any(|h| h.is_null()) {
                return Err(EnumerateError::Failed);
            }
            return Ok(handles);
        }
        if res != VK_INCOMPLETE {
            return Err(EnumerateError::Failed);
        }
        if capacity >= max_devices {
            return Err(EnumerateError::Retryable);
        }
        let mut next = capacity.saturating_mul(2).max(capacity + 1);
        let mut queried = 0u32;
        // SAFETY: `instance` is a valid VkInstance; a null buffer queries the current device count.
        if unsafe { enumerate(instance, &mut queried, std::ptr::null_mut()) } == VK_SUCCESS {
            let queried = queried as usize;
            if queried > max_devices {
                return Err(EnumerateError::Failed);
            }
            next = next.max(queried);
        }
        capacity = next.min(max_devices);
    }
    Err(EnumerateError::Retryable)
}

/// Queries device properties and memory heaps for each enumerated handle, preserving original indices.
unsafe fn query_devices(
    handles: &[*mut c_void],
    properties: GetProperties,
    mem_properties: GetMemoryProperties,
) -> Vec<DeviceInfo> {
    let mut devices = Vec::new();
    if devices.try_reserve_exact(handles.len()).is_err() {
        return Vec::new();
    }
    for (idx, &device) in handles.iter().enumerate() {
        if device.is_null() {
            continue;
        }
        let Ok(index) = u32::try_from(idx) else {
            break;
        };
        let mut props = PhysicalDeviceProperties::zeroed();
        // SAFETY: `device` is a non-null VkPhysicalDevice from the current VkInstance.
        unsafe { properties(device, &mut props) };
        let mut mem = MemoryProperties::zeroed();
        // SAFETY: `device` is a non-null VkPhysicalDevice from the current VkInstance.
        unsafe { mem_properties(device, &mut mem) };
        devices.push(DeviceInfo {
            kind: classify(props.device_type),
            name: parse_name(&props.device_name),
            vram: parse_heaps(&mem),
            index,
        });
    }
    devices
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

    #[test]
    fn bogus_device_count_is_rejected_without_allocating() {
        struct State {
            reported: u32,
            fill_calls: usize,
        }
        unsafe extern "system" fn mock_enum(
            instance: *mut c_void,
            count: *mut u32,
            devices: *mut *mut c_void,
        ) -> i32 {
            let state = unsafe { &mut *instance.cast::<State>() };
            if devices.is_null() {
                unsafe { *count = state.reported };
                return VK_SUCCESS;
            }
            state.fill_calls += 1;
            VK_SUCCESS
        }

        for bogus in [MAX_PHYSICAL_DEVICES as u32 + 1, u32::MAX] {
            let mut state = State { reported: bogus, fill_calls: 0 };
            let ptr = (&mut state as *mut State).cast::<c_void>();
            let res = unsafe { enumerate_devices(mock_enum, ptr) };
            assert_eq!(res, Err(EnumerateError::Failed));
            assert_eq!(state.fill_calls, 0, "bogus count {bogus} must not reach fill");
        }
    }

    #[test]
    fn prepare_handle_buffer_rejects_oom_without_aborting() {
        let mut buf = vec![0x1234usize as *mut c_void];
        assert!(!prepare_handle_buffer(&mut buf, usize::MAX));
        assert!(buf.is_empty());
    }

    #[test]
    fn instance_guard_destroys_instance_before_library_unloads_including_on_unwind() {
        use std::sync::{Arc, Mutex as StdMutex};

        struct FakeLib(Arc<StdMutex<Vec<&'static str>>>);
        impl Drop for FakeLib {
            fn drop(&mut self) {
                self.0.lock().unwrap().push("lib_unload");
            }
        }

        unsafe extern "system" fn mock_destroy(instance: *mut c_void, _alloc: *const c_void) {
            let log = unsafe { &*instance.cast::<StdMutex<Vec<&'static str>>>() };
            log.lock().unwrap().push("vkDestroyInstance");
        }

        // Normal scope exit.
        let events = Arc::new(StdMutex::new(Vec::new()));
        {
            let lib = FakeLib(Arc::clone(&events));
            let _guard = InstanceGuard::new(
                &lib,
                Arc::as_ptr(&events) as *mut c_void,
                mock_destroy,
            );
        }
        assert_eq!(*events.lock().unwrap(), vec!["vkDestroyInstance", "lib_unload"]);

        // Panic unwind between instance creation and library drop.
        let events = Arc::new(StdMutex::new(Vec::new()));
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let lib = FakeLib(Arc::clone(&events));
            let _guard = InstanceGuard::new(
                &lib,
                Arc::as_ptr(&events) as *mut c_void,
                mock_destroy,
            );
            panic!("simulated panic while Vulkan instance is live");
        }));
        assert!(res.is_err());
        assert_eq!(*events.lock().unwrap(), vec!["vkDestroyInstance", "lib_unload"]);
    }

    #[test]
    fn oversized_returned_count_is_rejected_before_querying_properties() {
        unsafe extern "system" fn mock_enum(
            _instance: *mut c_void,
            count: *mut u32,
            devices: *mut *mut c_void,
        ) -> i32 {
            if devices.is_null() {
                unsafe { *count = 2 };
                return VK_SUCCESS;
            }
            unsafe {
                *devices.add(0) = 0x100usize as *mut c_void;
                *devices.add(1) = 0x200usize as *mut c_void;
                *count = 5; // larger than supplied buffer of 2
            }
            VK_SUCCESS
        }

        let res = unsafe { enumerate_devices(mock_enum, std::ptr::null_mut()) };
        assert_eq!(res, Err(EnumerateError::Failed));
    }

    #[test]
    fn null_and_stale_handles_are_rejected_before_querying_properties() {
        // Case 1: driver returns VK_SUCCESS with a null handle in the slice.
        unsafe extern "system" fn mock_null_enum(
            _instance: *mut c_void,
            count: *mut u32,
            devices: *mut *mut c_void,
        ) -> i32 {
            if devices.is_null() {
                unsafe { *count = 2 };
                return VK_SUCCESS;
            }
            unsafe {
                *devices.add(0) = 0x100usize as *mut c_void;
                *devices.add(1) = std::ptr::null_mut();
                *count = 2;
            }
            VK_SUCCESS
        }
        let res = unsafe { enumerate_devices(mock_null_enum, std::ptr::null_mut()) };
        assert_eq!(res, Err(EnumerateError::Failed));

        // Case 2: attempt 1 writes [stale0, stale1] and returns VK_INCOMPLETE; attempt 2 returns
        // VK_SUCCESS with count=2 but only writes slot 0. Clearing the buffer before attempt 2
        // guarantees slot 1 is null instead of stale1, so it is rejected.
        struct StaleState {
            fill_calls: usize,
            slot1_was_cleared: bool,
        }
        unsafe extern "system" fn mock_stale_enum(
            instance: *mut c_void,
            count: *mut u32,
            devices: *mut *mut c_void,
        ) -> i32 {
            let state = unsafe { &mut *instance.cast::<StaleState>() };
            if devices.is_null() {
                unsafe { *count = 2 };
                return VK_SUCCESS;
            }
            state.fill_calls += 1;
            if state.fill_calls == 1 {
                unsafe {
                    *devices.add(0) = 0x111usize as *mut c_void;
                    *devices.add(1) = 0x222usize as *mut c_void;
                    *count = 2;
                }
                return VK_INCOMPLETE;
            }
            unsafe {
                state.slot1_was_cleared = (*devices.add(1)).is_null();
                *devices.add(0) = 0x333usize as *mut c_void;
                // Intentionally leave slot 1 unwritten; must be null, not stale 0x222.
                *count = 2;
            }
            VK_SUCCESS
        }
        let mut stale = StaleState { fill_calls: 0, slot1_was_cleared: false };
        let res = unsafe { enumerate_devices(mock_stale_enum, (&mut stale as *mut StaleState).cast()) };
        assert!(stale.slot1_was_cleared, "buffer must be cleared before each fill attempt");
        assert_eq!(res, Err(EnumerateError::Failed));
    }

    #[test]
    fn incomplete_enumeration_grows_buffer_and_preserves_original_indices() {
        struct FakeDev {
            device_type: u32,
            name: &'static [u8],
            vram: u64,
        }
        struct EnumState {
            handles: [*mut c_void; 3],
            supplied_sizes: Vec<u32>,
        }
        unsafe extern "system" fn mock_enum(
            instance: *mut c_void,
            count: *mut u32,
            devices: *mut *mut c_void,
        ) -> i32 {
            let state = unsafe { &mut *instance.cast::<EnumState>() };
            if devices.is_null() {
                // Under-report count even on re-query so the buffer MUST grow on its own.
                unsafe { *count = 1 };
                return VK_SUCCESS;
            }
            let cap = unsafe { *count };
            state.supplied_sizes.push(cap);
            let total = state.handles.len() as u32;
            if cap < total {
                for (i, &h) in state.handles.iter().enumerate().take(cap as usize) {
                    unsafe { *devices.add(i) = h };
                }
                return VK_INCOMPLETE;
            }
            for (i, &h) in state.handles.iter().enumerate() {
                unsafe { *devices.add(i) = h };
            }
            unsafe { *count = total };
            VK_SUCCESS
        }
        unsafe extern "system" fn mock_props(dev: *mut c_void, props: *mut PhysicalDeviceProperties) {
            let d = unsafe { &*dev.cast::<FakeDev>() };
            let out = unsafe { &mut *props };
            out.device_type = d.device_type;
            out.device_name[..d.name.len()].copy_from_slice(d.name);
        }
        unsafe extern "system" fn mock_mem(dev: *mut c_void, mem: *mut MemoryProperties) {
            let d = unsafe { &*dev.cast::<FakeDev>() };
            let out = unsafe { &mut *mem };
            out.memory_heap_count = 1;
            out.memory_heaps[0] = MemoryHeap { size: d.vram, flags: VK_MEMORY_HEAP_DEVICE_LOCAL_BIT };
        }

        let mut d0 = FakeDev { device_type: VK_DEVICE_TYPE_INTEGRATED_GPU, name: b"iGPU\0", vram: 4 * GIB };
        let mut d1 = FakeDev { device_type: 0, name: b"llvmpipe\0", vram: 16 * GIB };
        let mut d2 = FakeDev { device_type: VK_DEVICE_TYPE_DISCRETE_GPU, name: b"RX 6700 XT\0", vram: 12 * GIB };
        let mut state = EnumState {
            handles: [
                (&mut d0 as *mut FakeDev).cast(),
                (&mut d1 as *mut FakeDev).cast(),
                (&mut d2 as *mut FakeDev).cast(),
            ],
            supplied_sizes: Vec::new(),
        };

        let handles = unsafe { enumerate_devices(mock_enum, (&mut state as *mut EnumState).cast()) }
            .expect("buffer should grow on VK_INCOMPLETE until all 3 devices fit");
        assert_eq!(state.supplied_sizes, vec![1, 2, 4]);
        assert_eq!(handles.len(), 3);

        let devices = unsafe { query_devices(&handles, mock_props, mock_mem) };
        let picked = pick_device(&devices).expect("discrete card should be picked");
        assert_eq!(picked.name, "RX 6700 XT");
        assert_eq!(picked.index, 2, "original Vulkan enumeration index must be preserved");
    }

    #[test]
    fn retry_limit_on_incomplete_is_retryable_and_preserves_cpu_fallback() {
        unsafe extern "system" fn always_incomplete(
            _instance: *mut c_void,
            count: *mut u32,
            devices: *mut *mut c_void,
        ) -> i32 {
            if devices.is_null() {
                unsafe { *count = 1 };
                return VK_SUCCESS;
            }
            VK_INCOMPLETE
        }
        let res = unsafe { enumerate_devices(always_incomplete, std::ptr::null_mut()) };
        assert_eq!(res, Err(EnumerateError::Retryable));

        // Cache must not poison the session with Gpu::None on a retryable failure,
        // while still returning valid CPU facts for fallback.
        let cache = HardwareCache::new();
        let cpu = || CpuInfo { name: "Ryzen 5 3600".into(), logical: 12, avx2: true, ram_total: 16 * GIB };
        let mut probe_calls = 0usize;

        let first = cache.get_or_probe(
            || {
                probe_calls += 1;
                VulkanProbe::Retryable
            },
            cpu,
        );
        assert_eq!(first.gpu, GpuInfo::none());
        assert_eq!(first.cpu.name, "Ryzen 5 3600");
        assert_eq!(probe_calls, 1);

        // Next call retries Vulkan and caches the discovered card.
        let card = GpuInfo { kind: Gpu::Discrete, name: "RX 6700 XT".into(), vram: 12 * GIB, index: 0 };
        let second = cache.get_or_probe(
            || {
                probe_calls += 1;
                VulkanProbe::Ready(card.clone())
            },
            cpu,
        );
        assert_eq!(second.gpu, card);
        assert_eq!(probe_calls, 2);

        // Subsequent call reuses the cached GPU without probing again.
        let third = cache.get_or_probe(
            || {
                probe_calls += 1;
                VulkanProbe::Ready(GpuInfo::none())
            },
            cpu,
        );
        assert_eq!(third.gpu, card);
        assert_eq!(probe_calls, 2);
    }

    #[test]
    fn a_retryable_probe_is_not_definitive_until_the_card_is_found() {
        let cache = HardwareCache::new();
        let cpu = || CpuInfo { name: "Ryzen".into(), logical: 12, avx2: true, ram_total: 16 * GIB };
        let (hw, definitive) = cache.get_or_probe_status(|| VulkanProbe::Retryable, cpu);
        assert!(!definitive);
        assert_eq!(hw.gpu, GpuInfo::none());
        let card = GpuInfo { kind: Gpu::Discrete, name: "RX 6700 XT".into(), vram: 12 * GIB, index: 0 };
        let (hw, definitive) = cache.get_or_probe_status(|| VulkanProbe::Ready(card.clone()), cpu);
        assert!(definitive && hw.gpu == card);
        assert!(cache.get_or_probe_status(|| unreachable!("cached"), cpu).1);
        // Finding no card at all is also definitive.
        let empty = HardwareCache::new();
        assert!(empty.get_or_probe_status(|| VulkanProbe::Ready(GpuInfo::none()), cpu).1);
    }

    #[test]
    fn the_background_probe_retries_until_definitive_and_then_gives_the_last_answer() {
        let hw = |gpu: GpuInfo| Hardware { gpu, cpu: CpuInfo { name: "Ryzen".into(), logical: 12, avx2: true, ram_total: 16 * GIB } };
        let card = GpuInfo { kind: Gpu::Discrete, name: "RX 6700 XT".into(), vram: 12 * GIB, index: 0 };
        let mut calls = 0;
        let (found, definitive) = probe_until_definitive(5, std::time::Duration::ZERO, || {
            calls += 1;
            if calls < 3 { (hw(GpuInfo::none()), false) } else { (hw(card.clone()), true) }
        });
        assert!(definitive && found.gpu == card);
        assert_eq!(calls, 3, "stops at the first definitive answer");
        let mut calls = 0;
        let (last, definitive) = probe_until_definitive(4, std::time::Duration::ZERO, || {
            calls += 1;
            (hw(GpuInfo::none()), false)
        });
        assert!(!definitive && last.gpu == GpuInfo::none());
        assert_eq!(calls, 4, "gives up after the attempts and reports it as provisional");
    }
}
