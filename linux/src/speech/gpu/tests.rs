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
