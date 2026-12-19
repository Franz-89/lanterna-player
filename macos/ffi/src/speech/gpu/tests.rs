use super::*;

#[test]
fn apple_silicon_counts_as_a_full_gpu() {
    assert_eq!(probe().gpu == Gpu::Discrete, cfg!(target_arch = "aarch64"));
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
        (intel.gpu, intel.vram, intel.name.as_str(), intel.ram_total),
        (Gpu::None, 0, "", 16 * GIB)
    );
    let apple = hardware_from(true, "Apple M2".into(), 16 * GIB);
    assert_eq!(
        (apple.gpu, apple.vram),
        (Gpu::Discrete, gpu_budget(16 * GIB))
    );
    assert_eq!(apple.name, "Apple M2");
}

#[test]
fn this_mac_is_read() {
    let hw = probe();
    assert!(hw.ram_total >= 2 * GIB);
    if cfg!(target_arch = "aarch64") {
        assert!(hw.name.starts_with("Apple"), "{}", hw.name);
    }
}

#[test]
fn overrides_only_apply_in_debug_builds_and_change_what_they_name() {
    let env = |key: &str| match key {
        "LANTERNA_DEBUG_NO_GPU" => Some("1".to_string()),
        "LANTERNA_DEBUG_VRAM_GIB" => Some("4.5".to_string()),
        _ => None,
    };
    assert_eq!(DebugOverrides::parse(false, env), DebugOverrides::default());
    let on = DebugOverrides::parse(true, env);
    assert!(on.no_gpu);
    assert_eq!(on.vram_gib, Some(4.5));
    let base = hardware_from(true, "Apple M2".into(), 16 * GIB);
    assert_eq!(on.apply(&base).gpu, Gpu::None);
    let only_memory = DebugOverrides {
        no_gpu: false,
        vram_gib: Some(4.0),
    };
    let small = only_memory.apply(&base);
    assert_eq!((small.gpu, small.vram), (Gpu::Discrete, 4 * GIB));
    assert_eq!(
        DebugOverrides::parse(true, |_| Some("-3".into())).vram_gib,
        None
    );
}
