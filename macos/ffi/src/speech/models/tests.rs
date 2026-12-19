use super::*;
use lanterna_core::speech::ModelChoice;
use lanterna_core::speech::model_policy::{ACCURATE_MIN_VRAM, GIB};

/// What a saved choice acts as on `cap`: an explicit choice that does not fit falls back to `Auto`.
fn effective_choice(saved: TranslationChoice, cap: &Capacity) -> TranslationChoice {
    model_policy::effective_choice(saved, &cap.shared(), POLICY)
}

fn apple(ram_gib: u64) -> Capacity {
    Capacity {
        gpu: Gpu::Discrete,
        vram: super::super::gpu::gpu_budget(ram_gib * GIB),
    }
}

const INTEL: Capacity = Capacity {
    gpu: Gpu::None,
    vram: 0,
};

#[test]
fn an_8_gb_mac_runs_light_only_and_auto_picks_it() {
    let mac = apple(8);
    assert_eq!(availability(TranslationModel::Light, &mac), Ok(()));
    assert_eq!(
        availability(TranslationModel::Accurate, &mac),
        Err(Why::NeedsMemory { ram_gib: 16 })
    );
    assert_eq!(
        choose(TranslationChoice::Auto, &mac),
        Some(TranslationModel::Light)
    );
    assert_eq!(
        choose(TranslationChoice::Accurate, &mac),
        Some(TranslationModel::Light)
    );
}

#[test]
fn a_16_gb_mac_runs_both_and_auto_picks_accurate() {
    let mac = apple(16);
    assert_eq!(availability(TranslationModel::Accurate, &mac), Ok(()));
    assert_eq!(
        choose(TranslationChoice::Auto, &mac),
        Some(TranslationModel::Accurate)
    );
    assert_eq!(
        choose(TranslationChoice::Light, &mac),
        Some(TranslationModel::Light)
    );
    assert_eq!(
        choose(TranslationChoice::Accurate, &mac),
        Some(TranslationModel::Accurate)
    );
}

#[test]
fn between_the_two_limits_auto_stays_light_but_accurate_can_be_chosen() {
    let mac = Capacity {
        gpu: Gpu::Discrete,
        vram: 8 * GIB,
    };
    assert_eq!(
        choose(TranslationChoice::Auto, &mac),
        Some(TranslationModel::Light)
    );
    assert_eq!(
        choose(TranslationChoice::Accurate, &mac),
        Some(TranslationModel::Accurate)
    );
    let just_under = Capacity {
        gpu: Gpu::Discrete,
        vram: ACCURATE_MIN_VRAM - 1,
    };
    assert!(availability(TranslationModel::Accurate, &just_under).is_err());
    let just_over = Capacity {
        gpu: Gpu::Discrete,
        vram: AUTO_ACCURATE_VRAM,
    };
    assert_eq!(
        choose(TranslationChoice::Auto, &just_over),
        Some(TranslationModel::Accurate)
    );
}

#[test]
fn an_intel_mac_cannot_translate_locally() {
    for choice in [
        TranslationChoice::Auto,
        TranslationChoice::Light,
        TranslationChoice::Accurate,
    ] {
        assert_eq!(choose(choice, &INTEL), None);
    }
    assert_eq!(
        availability(TranslationModel::Light, &INTEL),
        Err(Why::NoAppleChip)
    );
    assert_eq!(
        effective_choice(TranslationChoice::Accurate, &INTEL),
        TranslationChoice::Auto
    );
}

#[test]
fn a_saved_choice_that_does_not_fit_acts_as_auto() {
    assert_eq!(
        effective_choice(TranslationChoice::Accurate, &apple(8)),
        TranslationChoice::Auto
    );
    assert_eq!(
        effective_choice(TranslationChoice::Accurate, &apple(16)),
        TranslationChoice::Accurate
    );
    assert_eq!(
        effective_choice(TranslationChoice::Light, &apple(8)),
        TranslationChoice::Light
    );
    let tiny = Capacity {
        gpu: Gpu::Discrete,
        vram: GIB,
    };
    assert_eq!(
        effective_choice(TranslationChoice::Light, &tiny),
        TranslationChoice::Auto
    );
    assert_eq!(choose(TranslationChoice::Auto, &tiny), None);
}

#[test]
fn the_speech_accurate_model_needs_a_gpu_with_2_gib() {
    assert!(speech_accurate_fits(Gpu::Discrete, 5 * GIB));
    assert!(!speech_accurate_fits(Gpu::Discrete, GIB));
    assert!(!speech_accurate_fits(Gpu::None, 16 * GIB));
    assert_eq!(
        effective_speech_choice(ModelChoice::Accurate, Gpu::None, 0),
        ModelChoice::Auto
    );
    assert_eq!(
        effective_speech_choice(ModelChoice::Accurate, Gpu::Discrete, 5 * GIB),
        ModelChoice::Accurate
    );
    assert_eq!(
        effective_speech_choice(ModelChoice::Fast, Gpu::None, 0),
        ModelChoice::Fast
    );
}
