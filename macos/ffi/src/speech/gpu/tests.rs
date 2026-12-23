use super::*;

#[test]
fn apple_silicon_counts_as_a_full_gpu() {
    assert_eq!(
        probe().gpu.kind == Gpu::Discrete,
        cfg!(target_arch = "aarch64")
    );
}

#[test]
fn the_gpu_may_use_two_thirds_of_the_ram() {
    assert_eq!(gpu_budget(8 * GIB), 8 * GIB / 3 * 2);
    assert!(gpu_budget(16 * GIB) > 10 * GIB && gpu_budget(16 * GIB) < 11 * GIB);
    assert_eq!(gpu_budget(0), 0);
}

#[test]
fn an_intel_mac_has_no_gpu_for_the_engines() {
    let intel = hardware_from(false, "Intel(R) Core(TM) i7".into(), 16 * GIB);
    assert_eq!(
        (intel.gpu, intel.cpu.ram_total),
        (GpuInfo::none(), 16 * GIB)
    );
    let apple = hardware_from(true, "Apple M2".into(), 16 * GIB);
    assert_eq!(
        (apple.gpu.kind, apple.gpu.vram),
        (Gpu::Discrete, gpu_budget(16 * GIB))
    );
    assert_eq!(apple.gpu.name, "Apple M2");
}

#[test]
fn this_mac_is_read() {
    let hw = probe();
    assert!(hw.cpu.ram_total >= 2 * GIB);
    if cfg!(target_arch = "aarch64") {
        assert!(hw.gpu.name.starts_with("Apple"), "{}", hw.gpu.name);
    }
}
