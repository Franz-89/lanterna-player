//! The graphics cards the Vulkan loader lists. `unsafe` is confined to this file: the loader is a C
//! library found at run time.

#![allow(unsafe_code)]

use std::ffi::c_void;

use super::super::model_policy::{Gpu, GpuInfo};

/// The loader every Vulkan program of the system uses (in the Flatpak too, where the GL runtime
/// provides it).
pub(super) const LOADER: &str = if cfg!(windows) {
    "vulkan-1.dll"
} else {
    "libvulkan.so.1"
};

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

#[derive(Debug, Clone, PartialEq)]
pub(super) enum VulkanProbe {
    /// The loader answered: the chosen card, or [`GpuInfo::none`].
    Listed(GpuInfo),
    /// There is no Vulkan on this computer.
    NoLoader,
    /// The enumeration kept changing under us; it may work later.
    Retryable,
}

impl VulkanProbe {
    /// Asking again right away would not help.
    pub(super) fn is_final(&self) -> bool {
        match self {
            VulkanProbe::Listed(gpu) => gpu.kind != Gpu::None,
            VulkanProbe::NoLoader => true,
            VulkanProbe::Retryable => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EnumerateError {
    /// A driver error, an absurd count, a null handle.
    Failed,
    /// `VK_INCOMPLETE` up to the retry limit.
    Retryable,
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
            memory_types: [MemoryType {
                property_flags: 0,
                heap_index: 0,
            }; VK_MAX_MEMORY_TYPES],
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
    // `VkPhysicalDeviceLimits` (504 bytes, 8-byte aligned) and `VkPhysicalDeviceSparseProperties`
    // (20 bytes, padded to 24).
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

// The driver writes these structures: a wrong size or offset would corrupt the stack.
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

type CreateInstance =
    unsafe extern "system" fn(*const InstanceCreateInfo, *const c_void, *mut *mut c_void) -> i32;
type DestroyInstance = unsafe extern "system" fn(*mut c_void, *const c_void);
type EnumerateDevices = unsafe extern "system" fn(*mut c_void, *mut u32, *mut *mut c_void) -> i32;
type GetProperties = unsafe extern "system" fn(*mut c_void, *mut PhysicalDeviceProperties);
type GetMemoryProperties = unsafe extern "system" fn(*mut c_void, *mut MemoryProperties);

/// The entry points of the loader the probe needs.
struct Vulkan {
    create: CreateInstance,
    destroy: DestroyInstance,
    enumerate: EnumerateDevices,
    properties: GetProperties,
    memory: GetMemoryProperties,
}

impl Vulkan {
    fn load(loader: &str) -> Option<Vulkan> {
        // SAFETY: the system's Vulkan loader has no initialiser that expects anything of its caller,
        // and the entry points have the documented Vulkan 1.0 signatures.
        unsafe {
            let library = libloading::Library::new(loader).ok()?;
            let vulkan = Vulkan {
                create: *library.get(b"vkCreateInstance\0").ok()?,
                destroy: *library.get(b"vkDestroyInstance\0").ok()?,
                enumerate: *library.get(b"vkEnumeratePhysicalDevices\0").ok()?,
                properties: *library.get(b"vkGetPhysicalDeviceProperties\0").ok()?,
                memory: *library.get(b"vkGetPhysicalDeviceMemoryProperties\0").ok()?,
            };
            // The loader (and the vendor driver it pulled in) is never unloaded: this process already
            // draws through that driver, and unloading some of them is known to crash. It also keeps
            // the entry points valid.
            std::mem::forget(library);
            Some(vulkan)
        }
    }
}

/// Destroys the instance on every way out of the probe, a panic included.
struct Instance {
    handle: *mut c_void,
    destroy: DestroyInstance,
}

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: the handle was created by `vkCreateInstance` of the same loader, which is never
        // unloaded, and nothing uses it after this.
        unsafe { (self.destroy)(self.handle, std::ptr::null()) };
    }
}

pub(super) fn probe_vulkan(loader: &str) -> VulkanProbe {
    let Some(vulkan) = Vulkan::load(loader) else {
        return VulkanProbe::NoLoader;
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
    let mut handle: *mut c_void = std::ptr::null_mut();
    // SAFETY: a minimal, valid create info and a valid out pointer.
    let created = unsafe { (vulkan.create)(&info, std::ptr::null(), &mut handle) };
    if created != VK_SUCCESS || handle.is_null() {
        return VulkanProbe::Listed(GpuInfo::none());
    }
    let instance = Instance {
        handle,
        destroy: vulkan.destroy,
    };
    // SAFETY: the instance is alive until the end of the function.
    let listed = unsafe {
        enumerate_devices(
            vulkan.enumerate,
            instance.handle,
            MAX_PHYSICAL_DEVICES,
            MAX_ENUM_ATTEMPTS,
        )
    };
    match listed {
        Ok(devices) => {
            // SAFETY: as above, and the handles come from the instance.
            let cards = unsafe { query_devices(&devices, vulkan.properties, vulkan.memory) };
            VulkanProbe::Listed(pick_card(&cards).cloned().unwrap_or_else(GpuInfo::none))
        }
        Err(EnumerateError::Retryable) => VulkanProbe::Retryable,
        Err(EnumerateError::Failed) => VulkanProbe::Listed(GpuInfo::none()),
    }
}

/// The physical devices of `instance`, growing the buffer on `VK_INCOMPLETE` until the full list is
/// returned, so that each device keeps its position in the complete enumeration.
///
/// # Safety
/// `instance` is a live instance and `enumerate` its `vkEnumeratePhysicalDevices`.
unsafe fn enumerate_devices(
    enumerate: EnumerateDevices,
    instance: *mut c_void,
    max_devices: usize,
    max_attempts: usize,
) -> Result<Vec<*mut c_void>, EnumerateError> {
    let count = || {
        let mut count = 0u32;
        // SAFETY: a null buffer asks only for the count.
        let status = unsafe { enumerate(instance, &mut count, std::ptr::null_mut()) };
        (status == VK_SUCCESS).then_some(count as usize)
    };
    let mut capacity = count().ok_or(EnumerateError::Failed)?;
    if capacity == 0 {
        return Ok(Vec::new());
    }
    for _ in 0..max_attempts {
        if capacity > max_devices {
            return Err(EnumerateError::Failed);
        }
        let mut handles = vec![std::ptr::null_mut::<c_void>(); capacity];
        let mut returned = capacity as u32;
        // SAFETY: the buffer holds `returned` handles.
        let status = unsafe { enumerate(instance, &mut returned, handles.as_mut_ptr()) };
        if status == VK_SUCCESS {
            let returned = returned as usize;
            if returned > capacity {
                return Err(EnumerateError::Failed);
            }
            handles.truncate(returned);
            if handles.iter().any(|h| h.is_null()) {
                return Err(EnumerateError::Failed);
            }
            return Ok(handles);
        }
        if status != VK_INCOMPLETE {
            return Err(EnumerateError::Failed);
        }
        if capacity == max_devices {
            return Err(EnumerateError::Retryable);
        }
        // More devices than a moment ago: room for twice as many, or for what the driver says now.
        let now = count().unwrap_or(0);
        if now > max_devices {
            return Err(EnumerateError::Failed);
        }
        capacity = (capacity * 2).max(now).min(max_devices);
    }
    Err(EnumerateError::Retryable)
}

/// The facts of every device, in the order of the enumeration.
///
/// # Safety
/// `devices` are devices of a live instance and the two functions are its loader's.
unsafe fn query_devices(
    devices: &[*mut c_void],
    properties: GetProperties,
    memory: GetMemoryProperties,
) -> Vec<GpuInfo> {
    (0u32..)
        .zip(devices)
        .map(|(index, &device)| {
            let mut props = PhysicalDeviceProperties::zeroed();
            // SAFETY: a live device and a structure of the documented layout.
            unsafe { properties(device, &mut props) };
            let mut heaps = MemoryProperties::zeroed();
            // SAFETY: as above.
            unsafe { memory(device, &mut heaps) };
            GpuInfo {
                kind: classify(props.device_type),
                name: parse_name(&props.device_name),
                vram: largest_local_heap(&heaps),
                index,
            }
        })
        .collect()
}

/// The largest device-local heap in bytes; 0 when there is none or the count is out of range.
fn largest_local_heap(memory: &MemoryProperties) -> u64 {
    memory
        .memory_heaps
        .get(..memory.memory_heap_count as usize)
        .unwrap_or_default()
        .iter()
        .filter(|heap| heap.flags & VK_MEMORY_HEAP_DEVICE_LOCAL_BIT != 0)
        .map(|heap| heap.size)
        .max()
        .unwrap_or(0)
}

/// Decodes a NUL-terminated UTF-8 device name.
fn parse_name(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).trim().to_string()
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

/// The discrete card with the most device-local memory (lowest index on a tie), else the integrated
/// card with the most memory (lowest index on a tie), else `None`.
fn pick_card(cards: &[GpuInfo]) -> Option<&GpuInfo> {
    let rank = |card: &GpuInfo| (card.kind == Gpu::Discrete, card.vram);
    cards
        .iter()
        .filter(|card| card.kind != Gpu::None)
        .max_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| b.index.cmp(&a.index)))
}

#[cfg(test)]
mod tests;
