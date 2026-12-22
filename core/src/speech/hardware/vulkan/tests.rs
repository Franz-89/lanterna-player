use std::cell::Cell;

use super::*;
use crate::speech::model_policy::GIB;

fn listed(
    enumerate: EnumerateDevices,
    instance: *mut c_void,
) -> Result<Vec<*mut c_void>, EnumerateError> {
    // SAFETY: the fake drivers take what the test passes as the instance.
    unsafe { enumerate_devices(enumerate, instance, MAX_PHYSICAL_DEVICES, MAX_ENUM_ATTEMPTS) }
}

fn device(kind: Gpu, name: &str, vram: u64, index: u32) -> GpuInfo {
    GpuInfo {
        kind,
        name: name.into(),
        vram,
        index,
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
fn heap_is_the_largest_device_local_one() {
    let mut props = MemoryProperties::zeroed();
    props.memory_heap_count = 3;
    props.memory_heaps[0] = MemoryHeap {
        size: 16 * GIB,
        flags: 0,
    };
    props.memory_heaps[1] = MemoryHeap {
        size: 12 * GIB,
        flags: VK_MEMORY_HEAP_DEVICE_LOCAL_BIT,
    };
    props.memory_heaps[2] = MemoryHeap {
        size: 256 * (1 << 20),
        flags: VK_MEMORY_HEAP_DEVICE_LOCAL_BIT,
    };
    assert_eq!(largest_local_heap(&props), 12 * GIB);
}

#[test]
fn heap_ignores_host_only_heaps() {
    let mut props = MemoryProperties::zeroed();
    props.memory_heap_count = 2;
    props.memory_heaps[0] = MemoryHeap {
        size: 32 * GIB,
        flags: 0,
    };
    props.memory_heaps[1] = MemoryHeap {
        size: 16 * GIB,
        flags: 2,
    };
    assert_eq!(largest_local_heap(&props), 0);
}

#[test]
fn garbled_heap_count_gives_zero() {
    let mut props = MemoryProperties::zeroed();
    props.memory_heap_count = 17;
    props.memory_heaps[0] = MemoryHeap {
        size: 12 * GIB,
        flags: VK_MEMORY_HEAP_DEVICE_LOCAL_BIT,
    };
    assert_eq!(largest_local_heap(&props), 0);
    props.memory_heap_count = u32::MAX;
    assert_eq!(largest_local_heap(&props), 0);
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
    let picked = pick_card(&list).expect("a discrete card is present");
    assert_eq!(picked.name, "Big-First");
    assert_eq!(picked.index, 2);
}

#[test]
fn integrated_is_picked_only_without_a_discrete_card() {
    let only_integrated = [
        device(Gpu::Integrated, "iGPU-Small", 2 * GIB, 0),
        device(Gpu::Integrated, "iGPU-Big", 4 * GIB, 1),
    ];
    let picked =
        pick_card(&only_integrated).expect("integrated card is picked when no discrete exists");
    assert_eq!(picked.name, "iGPU-Big");
    assert_eq!(picked.index, 1);

    let with_discrete = [
        device(Gpu::Integrated, "iGPU-Big", 16 * GIB, 0),
        device(Gpu::Discrete, "dGPU-Small", 2 * GIB, 1),
    ];
    let picked = pick_card(&with_discrete).expect("discrete card wins");
    assert_eq!(picked.name, "dGPU-Small");
}

#[test]
fn software_devices_are_never_picked() {
    let list = [
        device(Gpu::None, "llvmpipe", 32 * GIB, 0),
        device(Gpu::None, "SwiftShader", 16 * GIB, 1),
    ];
    assert_eq!(pick_card(&list), None);
    assert_eq!(pick_card(&[]), None);
}

#[test]
fn hybrid_laptop_keeps_the_discrete_cards_own_index() {
    let list = [
        device(Gpu::Integrated, "Intel Iris Xe", 8 * GIB, 0),
        device(Gpu::Discrete, "NVIDIA RTX 4060", 8 * GIB, 1),
    ];
    let picked = pick_card(&list).expect("discrete card on hybrid laptop");
    assert_eq!(picked.kind, Gpu::Discrete);
    assert_eq!(picked.index, 1);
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
        let mut state = State {
            reported: bogus,
            fill_calls: 0,
        };
        let ptr = (&mut state as *mut State).cast::<c_void>();
        let res = listed(mock_enum, ptr);
        assert_eq!(res, Err(EnumerateError::Failed));
        assert_eq!(
            state.fill_calls, 0,
            "bogus count {bogus} must not reach fill"
        );
    }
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

    let res = listed(mock_enum, std::ptr::null_mut());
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
    let res = listed(mock_null_enum, std::ptr::null_mut());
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
    let mut stale = StaleState {
        fill_calls: 0,
        slot1_was_cleared: false,
    };
    let res = listed(mock_stale_enum, (&mut stale as *mut StaleState).cast());
    assert!(
        stale.slot1_was_cleared,
        "buffer must be cleared before each fill attempt"
    );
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
        out.memory_heaps[0] = MemoryHeap {
            size: d.vram,
            flags: VK_MEMORY_HEAP_DEVICE_LOCAL_BIT,
        };
    }

    let mut d0 = FakeDev {
        device_type: VK_DEVICE_TYPE_INTEGRATED_GPU,
        name: b"iGPU\0",
        vram: 4 * GIB,
    };
    let mut d1 = FakeDev {
        device_type: 0,
        name: b"llvmpipe\0",
        vram: 16 * GIB,
    };
    let mut d2 = FakeDev {
        device_type: VK_DEVICE_TYPE_DISCRETE_GPU,
        name: b"RX 6700 XT\0",
        vram: 12 * GIB,
    };
    let mut state = EnumState {
        handles: [
            (&mut d0 as *mut FakeDev).cast(),
            (&mut d1 as *mut FakeDev).cast(),
            (&mut d2 as *mut FakeDev).cast(),
        ],
        supplied_sizes: Vec::new(),
    };

    let handles = listed(mock_enum, (&mut state as *mut EnumState).cast())
        .expect("buffer should grow on VK_INCOMPLETE until all 3 devices fit");
    assert_eq!(state.supplied_sizes, vec![1, 2, 4]);
    assert_eq!(handles.len(), 3);

    let devices = unsafe { query_devices(&handles, mock_props, mock_mem) };
    let picked = pick_card(&devices).expect("discrete card should be picked");
    assert_eq!(picked.name, "RX 6700 XT");
    assert_eq!(
        picked.index, 2,
        "original Vulkan enumeration index must be preserved"
    );
}

#[test]
fn an_enumeration_that_never_settles_may_be_tried_later() {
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
    assert_eq!(
        listed(always_incomplete, std::ptr::null_mut()),
        Err(EnumerateError::Retryable)
    );
}

#[test]
fn the_instance_is_destroyed_on_a_panic_too() {
    unsafe extern "system" fn destroy(instance: *mut c_void, _: *const c_void) {
        let destroyed = unsafe { &*instance.cast::<Cell<u32>>() };
        destroyed.set(destroyed.get() + 1);
    }
    let destroyed = Cell::new(0u32);
    let instance = || Instance {
        handle: (&raw const destroyed).cast_mut().cast(),
        destroy,
    };
    drop(instance());
    assert_eq!(destroyed.get(), 1);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _instance = instance();
        panic!("a panic while the instance is live");
    }));
    assert!(result.is_err());
    assert_eq!(destroyed.get(), 2);
}
