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
mod tests;
