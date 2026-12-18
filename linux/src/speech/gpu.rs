//! Is there a Vulkan graphics card? The recognition runs on Vulkan (whisper.cpp's backend), so the
//! answer decides the default model before anything is downloaded. Asking the loader needs no
//! model and no engine: `libvulkan.so.1` lists the physical devices.

use std::ffi::{CStr, c_void};
use std::sync::OnceLock;
use std::time::Duration;

use super::logic::Gpu;

const VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO: u32 = 1;
const VK_SUCCESS: i32 = 0;
const VK_DEVICE_TYPE_INTEGRATED_GPU: u32 = 1;
const VK_DEVICE_TYPE_DISCRETE_GPU: u32 = 2;
/// `VkPhysicalDeviceProperties` is 824 bytes; the device type is a `u32` at offset 16.
const PROPERTIES_BYTES: usize = 1024;
const DEVICE_TYPE_OFFSET: usize = 16;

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

/// The best graphics card Vulkan lists, or [`Gpu::None`] when there is no Vulkan or only a software
/// device. Loads the driver, so call it from a worker thread; the answer is kept.
pub fn detect() -> Gpu {
    static GPU: OnceLock<Gpu> = OnceLock::new();
    *GPU.get_or_init(|| {
        let gpu = first_usable(probe, PROBE_ATTEMPTS, PROBE_PAUSE);
        log::info!("speech: graphics card for the recognition: {gpu:?}");
        gpu
    })
}

/// How often the loader is asked while it reports no usable card, and the pause between asks. A
/// driver that is still starting (a virtual GPU, a card waking up) can fail one enumeration and
/// answer the next; a machine without a card just pays a few quick extra asks, once.
const PROBE_ATTEMPTS: u32 = 3;
const PROBE_PAUSE: Duration = Duration::from_millis(150);

/// The first answer of `probe` that names a usable card; [`Gpu::None`] if none of the `attempts` does.
/// Every ask looks at all the devices (the best type counts, whatever their order), so a usable
/// answer never depends on which device the loader lists first.
fn first_usable(mut probe: impl FnMut() -> Option<Gpu>, attempts: u32, pause: Duration) -> Gpu {
    for attempt in 0..attempts {
        if attempt > 0 {
            std::thread::sleep(pause);
        }
        if let Some(gpu) = probe().filter(|g| *g != Gpu::None) {
            return gpu;
        }
    }
    Gpu::None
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

fn probe() -> Option<Gpu> {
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

/// # Safety
/// `lib` is a live handle of the Vulkan loader.
unsafe fn probe_loaded(lib: *mut c_void) -> Option<Gpu> {
    // SAFETY: see `symbol` and `probe`.
    unsafe {
        let create: CreateInstance = symbol(lib, c"vkCreateInstance")?;
        let destroy: DestroyInstance = symbol(lib, c"vkDestroyInstance")?;
        let enumerate: EnumerateDevices = symbol(lib, c"vkEnumeratePhysicalDevices")?;
        let properties: GetProperties = symbol(lib, c"vkGetPhysicalDeviceProperties")?;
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
        let mut count = 0u32;
        let mut best = Gpu::None;
        if enumerate(instance, &mut count, std::ptr::null_mut()) == VK_SUCCESS && count > 0 {
            let mut devices = vec![std::ptr::null_mut::<c_void>(); count as usize];
            if enumerate(instance, &mut count, devices.as_mut_ptr()) >= VK_SUCCESS {
                for device in devices.into_iter().take(count as usize) {
                    let mut buffer = [0u8; PROPERTIES_BYTES];
                    properties(device, buffer.as_mut_ptr());
                    let kind = u32::from_ne_bytes(
                        buffer[DEVICE_TYPE_OFFSET..DEVICE_TYPE_OFFSET + 4]
                            .try_into()
                            .ok()?,
                    );
                    best = best.max_with(classify(kind));
                }
            }
        }
        destroy(instance, std::ptr::null());
        Some(best)
    }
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

impl Gpu {
    fn max_with(self, other: Gpu) -> Gpu {
        let rank = |g: Gpu| match g {
            Gpu::None => 0,
            Gpu::Integrated => 1,
            Gpu::Discrete => 2,
        };
        if rank(other) > rank(self) {
            other
        } else {
            self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(Gpu::Integrated.max_with(Gpu::Discrete), Gpu::Discrete);
        assert_eq!(Gpu::Discrete.max_with(Gpu::Integrated), Gpu::Discrete);
        assert_eq!(Gpu::None.max_with(Gpu::None), Gpu::None);
    }

    #[test]
    fn a_failed_first_ask_does_not_decide_the_answer() {
        let mut calls = 0;
        let found = first_usable(
            || {
                calls += 1;
                (calls == 2).then_some(Gpu::Discrete)
            },
            3,
            Duration::ZERO,
        );
        assert_eq!((found, calls), (Gpu::Discrete, 2));
        let mut calls = 0;
        let found = first_usable(
            || {
                calls += 1;
                Some(Gpu::None)
            },
            3,
            Duration::ZERO,
        );
        assert_eq!((found, calls), (Gpu::None, 3));
    }

    #[test]
    fn detecting_never_panics_and_is_stable() {
        assert_eq!(detect(), detect());
    }
}
