use super::*;
use lanterna_core::speech::host::hardware_from;

#[test]
fn a_16_gb_apple_mac_runs_both_models() {
    let state = state_for(&hardware_from(true, "Apple M2 Pro".into(), 16 * GIB));
    assert_eq!(
        (state.chip.as_str(), state.memory_gb, state.has_gpu),
        ("Apple M2 Pro", 16, true)
    );
    assert_eq!(
        (state.light, state.accurate),
        (ModelAvailability::Available, ModelAvailability::Available)
    );
    assert!(!state.accurate_may_slow_down && state.speech_accurate_fits);
}

#[test]
fn an_8_gb_apple_mac_runs_only_the_light_model() {
    let state = state_for(&hardware_from(true, "Apple M1".into(), 8 * GIB));
    assert_eq!(state.light, ModelAvailability::Available);
    assert_eq!(
        state.accurate,
        ModelAvailability::NeedsMemory { ram_gib: 16 }
    );
    assert!(!state.accurate_may_slow_down && state.speech_accurate_fits);
}

#[test]
fn a_mac_in_between_warns_that_the_accurate_model_may_slow_the_generation() {
    let mut hw = hardware_from(true, "Apple M?".into(), 12 * GIB);
    hw.gpu.vram = 8 * GIB;
    let state = state_for(&hw);
    assert_eq!(
        (state.light, state.accurate),
        (ModelAvailability::Available, ModelAvailability::Available)
    );
    assert!(state.accurate_may_slow_down);
}

#[test]
fn an_intel_mac_has_nothing_to_offer() {
    let state = state_for(&hardware_from(
        false,
        "Intel(R) Core(TM) i9".into(),
        32 * GIB,
    ));
    assert_eq!(state.chip, "");
    assert_eq!(state.memory_gb, 32);
    assert!(!state.has_gpu && !state.speech_accurate_fits);
    assert_eq!(
        (state.light, state.accurate),
        (
            ModelAvailability::NoAppleChip,
            ModelAvailability::NoAppleChip
        )
    );
    assert!(!state.accurate_may_slow_down);
}
