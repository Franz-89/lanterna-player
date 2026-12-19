use super::*;
use crate::speech::gpu::CpuInfo;

fn cap(gpu: Gpu, vram: u64, cpu: CpuState) -> Capacity {
    Capacity { gpu, vram, cpu }
}

#[test]
fn accurate_needs_a_discrete_card_with_7_5_gib() {
    let below = cap(Gpu::Discrete, ACCURATE_MIN_VRAM - 1, CpuState::Passed);
    assert_eq!(
        availability(TranslationModel::Accurate, &below),
        Err(Why::NeedsGpu { gib_needed: 7.5 })
    );

    let exact = cap(
        Gpu::Discrete,
        ACCURATE_MIN_VRAM,
        CpuState::Unfit(CpuReason::NoAvx2),
    );
    assert_eq!(
        availability(TranslationModel::Accurate, &exact),
        Ok(Placement::Gpu)
    );
    assert_eq!(
        choose(TranslationChoice::Accurate, &exact),
        Some(Plan {
            model: TranslationModel::Accurate,
            placement: Placement::Gpu
        })
    );

    let integrated = cap(Gpu::Integrated, 16 * GIB, CpuState::Passed);
    assert_eq!(
        availability(TranslationModel::Accurate, &integrated),
        Err(Why::NeedsGpu { gib_needed: 7.5 })
    );

    let cpu_only = cap(Gpu::None, 0, CpuState::Passed);
    assert_eq!(
        availability(TranslationModel::Accurate, &cpu_only),
        Err(Why::NeedsGpu { gib_needed: 7.5 })
    );
}

#[test]
fn light_needs_2_gib_on_a_discrete_card() {
    let below_usable = cap(Gpu::Discrete, LIGHT_MIN_VRAM - 1, CpuState::Untested);
    assert_eq!(
        availability(TranslationModel::Light, &below_usable),
        Ok(Placement::Cpu)
    );
    assert_eq!(
        choose(TranslationChoice::Light, &below_usable),
        Some(Plan {
            model: TranslationModel::Light,
            placement: Placement::Cpu
        })
    );

    let below_passed = cap(Gpu::Discrete, LIGHT_MIN_VRAM - 1, CpuState::Passed);
    assert_eq!(
        availability(TranslationModel::Light, &below_passed),
        Ok(Placement::Cpu)
    );

    let below_unfit = cap(
        Gpu::Discrete,
        LIGHT_MIN_VRAM - 1,
        CpuState::Unfit(CpuReason::NoAvx2),
    );
    assert_eq!(
        availability(TranslationModel::Light, &below_unfit),
        Err(Why::Cpu(CpuReason::NoAvx2))
    );
    assert_eq!(choose(TranslationChoice::Light, &below_unfit), None);

    let exact = cap(
        Gpu::Discrete,
        LIGHT_MIN_VRAM,
        CpuState::Unfit(CpuReason::NoAvx2),
    );
    assert_eq!(
        availability(TranslationModel::Light, &exact),
        Ok(Placement::Gpu)
    );
    assert_eq!(
        choose(TranslationChoice::Light, &exact),
        Some(Plan {
            model: TranslationModel::Light,
            placement: Placement::Gpu
        })
    );

    let integrated = cap(Gpu::Integrated, 16 * GIB, CpuState::Passed);
    assert_eq!(
        availability(TranslationModel::Light, &integrated),
        Ok(Placement::Cpu)
    );
    assert_eq!(
        choose(TranslationChoice::Light, &integrated),
        Some(Plan {
            model: TranslationModel::Light,
            placement: Placement::Cpu
        })
    );
}

#[test]
fn auto_takes_the_7b_only_from_10_gib() {
    let below_ten = cap(
        Gpu::Discrete,
        AUTO_ACCURATE_VRAM - 1,
        CpuState::Unfit(CpuReason::NoAvx2),
    );
    assert_eq!(
        choose(TranslationChoice::Auto, &below_ten),
        Some(Plan {
            model: TranslationModel::Light,
            placement: Placement::Gpu
        })
    );

    let ten = cap(
        Gpu::Discrete,
        AUTO_ACCURATE_VRAM,
        CpuState::Unfit(CpuReason::NoAvx2),
    );
    assert_eq!(
        choose(TranslationChoice::Auto, &ten),
        Some(Plan {
            model: TranslationModel::Accurate,
            placement: Placement::Gpu
        })
    );

    // An "8 GB" card reports slightly under 8 GiB: Auto stays on Light, Accurate is selectable manually.
    let card_8gb = cap(Gpu::Discrete, 7 * GIB + 9 * GIB / 10, CpuState::Passed);
    assert_eq!(
        choose(TranslationChoice::Auto, &card_8gb),
        Some(Plan {
            model: TranslationModel::Light,
            placement: Placement::Gpu
        })
    );
    assert_eq!(
        availability(TranslationModel::Accurate, &card_8gb),
        Ok(Placement::Gpu)
    );
    assert_eq!(
        choose(TranslationChoice::Accurate, &card_8gb),
        Some(Plan {
            model: TranslationModel::Accurate,
            placement: Placement::Gpu
        })
    );
}

#[test]
fn auto_falls_back_to_the_processor_then_to_nothing() {
    assert!(CpuState::Untested.usable());
    assert!(CpuState::Passed.usable());
    assert!(!CpuState::TooSlow.usable());
    assert!(!CpuState::Unfit(CpuReason::NoAvx2).usable());

    let gpu_light = cap(
        Gpu::Discrete,
        LIGHT_MIN_VRAM,
        CpuState::Unfit(CpuReason::NoAvx2),
    );
    assert_eq!(
        choose(TranslationChoice::Auto, &gpu_light),
        Some(Plan {
            model: TranslationModel::Light,
            placement: Placement::Gpu
        })
    );

    let cpu_untested = cap(Gpu::None, 0, CpuState::Untested);
    assert_eq!(
        choose(TranslationChoice::Auto, &cpu_untested),
        Some(Plan {
            model: TranslationModel::Light,
            placement: Placement::Cpu
        })
    );

    let integrated_cpu = cap(Gpu::Integrated, 8 * GIB, CpuState::Passed);
    assert_eq!(
        choose(TranslationChoice::Auto, &integrated_cpu),
        Some(Plan {
            model: TranslationModel::Light,
            placement: Placement::Cpu
        })
    );

    let unfit = cap(Gpu::None, 0, CpuState::Unfit(CpuReason::LittleRam));
    assert_eq!(choose(TranslationChoice::Auto, &unfit), None);

    let slow = cap(Gpu::Discrete, LIGHT_MIN_VRAM - 1, CpuState::TooSlow);
    assert_eq!(choose(TranslationChoice::Auto, &slow), None);
}

#[test]
fn unavailable_reasons_carry_the_real_cause() {
    for reason in [
        CpuReason::NoAvx2,
        CpuReason::FewProcessors,
        CpuReason::LittleRam,
        CpuReason::LowFreeRam,
    ] {
        let c = cap(Gpu::None, 0, CpuState::Unfit(reason));
        assert_eq!(
            availability(TranslationModel::Light, &c),
            Err(Why::Cpu(reason))
        );
        assert_eq!(
            availability(TranslationModel::Accurate, &c),
            Err(Why::NeedsGpu { gib_needed: 7.5 })
        );
    }

    let slow = cap(Gpu::Integrated, 16 * GIB, CpuState::TooSlow);
    assert_eq!(
        availability(TranslationModel::Light, &slow),
        Err(Why::TooSlow)
    );
    assert_eq!(
        availability(TranslationModel::Accurate, &slow),
        Err(Why::NeedsGpu { gib_needed: 7.5 })
    );

    let small_gpu = cap(Gpu::Discrete, 6 * GIB, CpuState::Passed);
    assert_eq!(
        availability(TranslationModel::Accurate, &small_gpu),
        Err(Why::NeedsGpu { gib_needed: 7.5 })
    );
}

#[test]
fn speech_accurate_is_blocked_without_a_card_or_under_2_gib() {
    assert!(!speech_accurate_fits(Gpu::None, 0));
    assert!(!speech_accurate_fits(Gpu::None, 8 * GIB));
    assert!(!speech_accurate_fits(
        Gpu::Discrete,
        SPEECH_ACCURATE_MIN_VRAM - 1
    ));
    assert!(!speech_accurate_fits(
        Gpu::Integrated,
        SPEECH_ACCURATE_MIN_VRAM - 1
    ));
    assert!(speech_accurate_fits(
        Gpu::Discrete,
        SPEECH_ACCURATE_MIN_VRAM
    ));
    assert!(speech_accurate_fits(
        Gpu::Integrated,
        SPEECH_ACCURATE_MIN_VRAM
    ));

    assert_eq!(
        effective_speech_choice(ModelChoice::Accurate, Gpu::None, 0),
        ModelChoice::Auto
    );
    assert_eq!(
        effective_speech_choice(
            ModelChoice::Accurate,
            Gpu::Discrete,
            SPEECH_ACCURATE_MIN_VRAM - 1
        ),
        ModelChoice::Auto
    );
    assert_eq!(
        effective_speech_choice(
            ModelChoice::Accurate,
            Gpu::Integrated,
            SPEECH_ACCURATE_MIN_VRAM
        ),
        ModelChoice::Accurate
    );
    assert_eq!(
        effective_speech_choice(
            ModelChoice::Accurate,
            Gpu::Discrete,
            SPEECH_ACCURATE_MIN_VRAM
        ),
        ModelChoice::Accurate
    );
    assert_eq!(
        effective_speech_choice(ModelChoice::Auto, Gpu::None, 0),
        ModelChoice::Auto
    );
    assert_eq!(
        effective_speech_choice(ModelChoice::Fast, Gpu::None, 0),
        ModelChoice::Fast
    );
}

#[test]
fn a_saved_choice_that_no_longer_fits_acts_as_auto() {
    let card_6gb = cap(Gpu::Discrete, 6 * GIB, CpuState::Passed);
    assert_eq!(
        effective_choice(TranslationChoice::Accurate, &card_6gb),
        TranslationChoice::Auto
    );
    assert_eq!(
        choose(TranslationChoice::Accurate, &card_6gb),
        choose(TranslationChoice::Auto, &card_6gb)
    );
    assert_eq!(
        choose(TranslationChoice::Accurate, &card_6gb),
        Some(Plan {
            model: TranslationModel::Light,
            placement: Placement::Gpu
        })
    );

    let cpu_only = cap(Gpu::None, 0, CpuState::Passed);
    assert_eq!(
        effective_choice(TranslationChoice::Accurate, &cpu_only),
        TranslationChoice::Auto
    );
    assert_eq!(
        choose(TranslationChoice::Accurate, &cpu_only),
        Some(Plan {
            model: TranslationModel::Light,
            placement: Placement::Cpu
        })
    );

    let nothing_fits = cap(Gpu::None, 0, CpuState::TooSlow);
    assert_eq!(
        effective_choice(TranslationChoice::Light, &nothing_fits),
        TranslationChoice::Auto
    );
    assert_eq!(choose(TranslationChoice::Light, &nothing_fits), None);
}

#[test]
fn an_unavailable_saved_choice_is_not_overwritten() {
    let saved = TranslationChoice::Accurate;
    let card_6gb = cap(Gpu::Discrete, 6 * GIB, CpuState::Passed);
    let card_12gb = cap(Gpu::Discrete, 12 * GIB, CpuState::Passed);

    assert_eq!(effective_choice(saved, &card_6gb), TranslationChoice::Auto);
    assert_eq!(
        effective_choice(saved, &card_12gb),
        TranslationChoice::Accurate
    );
    assert_eq!(saved, TranslationChoice::Accurate);
}

fn good_cpu_facts() -> CpuFacts {
    CpuFacts {
        logical: 4,
        avx2: true,
        ram_total: 4 * GIB,
        ram_available: 2 * GIB,
    }
}

#[test]
fn cpu_requires_avx2() {
    let mut facts = good_cpu_facts();
    assert_eq!(cpu_requirements(&facts), Ok(()));
    facts.avx2 = false;
    assert_eq!(cpu_requirements(&facts), Err(CpuReason::NoAvx2));
}

#[test]
fn cpu_requires_at_least_4_logical_processors() {
    let mut facts = good_cpu_facts();
    facts.logical = 3;
    assert_eq!(cpu_requirements(&facts), Err(CpuReason::FewProcessors));
    facts.logical = 4;
    assert_eq!(cpu_requirements(&facts), Ok(()));
}

#[test]
fn cpu_requires_at_least_4_gib_total_ram() {
    let mut facts = good_cpu_facts();
    facts.ram_total = 4 * GIB - 1;
    assert_eq!(cpu_requirements(&facts), Err(CpuReason::LittleRam));
    facts.ram_total = 4 * GIB;
    assert_eq!(cpu_requirements(&facts), Ok(()));
}

#[test]
fn cpu_requires_at_least_2_gib_available_ram() {
    let mut facts = good_cpu_facts();
    facts.ram_available = 2 * GIB - 1;
    assert_eq!(cpu_requirements(&facts), Err(CpuReason::LowFreeRam));
    facts.ram_available = 2 * GIB;
    assert_eq!(cpu_requirements(&facts), Ok(()));
}

#[test]
fn the_first_missing_requirement_is_reported() {
    let all_missing = CpuFacts {
        logical: 2,
        avx2: false,
        ram_total: 2 * GIB,
        ram_available: GIB,
    };
    assert_eq!(cpu_requirements(&all_missing), Err(CpuReason::NoAvx2));

    let from_logical = CpuFacts {
        avx2: true,
        ..all_missing
    };
    assert_eq!(
        cpu_requirements(&from_logical),
        Err(CpuReason::FewProcessors)
    );

    let from_total = CpuFacts {
        logical: 4,
        ..from_logical
    };
    assert_eq!(cpu_requirements(&from_total), Err(CpuReason::LittleRam));

    let from_avail = CpuFacts {
        ram_total: 4 * GIB,
        ..from_total
    };
    assert_eq!(cpu_requirements(&from_avail), Err(CpuReason::LowFreeRam));
}

#[test]
fn calibration_passes_at_20_s_and_fails_above() {
    assert!(calibration_passes(0.0, CALIBRATION_MAX_SECS));
    assert!(calibration_passes(11.3, CALIBRATION_MAX_SECS));
    assert!(calibration_passes(20.0, CALIBRATION_MAX_SECS));
    assert!(!calibration_passes(20.01, CALIBRATION_MAX_SECS));
    assert!(!calibration_passes(f64::NAN, CALIBRATION_MAX_SECS));
    assert!(!calibration_passes(f64::INFINITY, CALIBRATION_MAX_SECS));
    assert!(!calibration_passes(f64::NEG_INFINITY, CALIBRATION_MAX_SECS));
    assert!(!calibration_passes(-0.1, CALIBRATION_MAX_SECS));
    assert!(!calibration_passes(10.0, f64::NAN));
    assert!(!calibration_passes(10.0, 0.0));
    assert!(!calibration_passes(10.0, f64::INFINITY));

    assert_eq!(
        classify(Duration::from_secs(20), CALIBRATION_MAX_SECS),
        CalibrationOutcome::Passed(20.0)
    );
    assert_eq!(
        classify(Duration::from_millis(20_010), CALIBRATION_MAX_SECS),
        CalibrationOutcome::TooSlow(20.01)
    );
}

#[test]
fn a_saved_result_counts_only_for_the_same_cpu_and_model() {
    let model = TranslationModel::Light.id();
    let saved = CpuCheck {
        cpu: "AMD Ryzen 5 3600".into(),
        model: model.into(),
        secs: 11.3,
        limit: CALIBRATION_MAX_SECS,
    };

    assert_eq!(
        cpu_state(Ok(()), Some(&saved), "AMD Ryzen 5 3600", model),
        CpuState::Passed
    );
    assert_eq!(
        cpu_state(Ok(()), Some(&saved), "Intel Core i5-12400", model),
        CpuState::Untested
    );
    assert_eq!(
        cpu_state(
            Ok(()),
            Some(&saved),
            "AMD Ryzen 5 3600",
            TranslationModel::Accurate.id()
        ),
        CpuState::Untested
    );
    assert_eq!(
        cpu_state(Ok(()), None, "AMD Ryzen 5 3600", model),
        CpuState::Untested
    );

    let slow = CpuCheck {
        secs: 25.0,
        ..saved
    };
    assert_eq!(
        cpu_state(Ok(()), Some(&slow), "AMD Ryzen 5 3600", model),
        CpuState::TooSlow
    );
    assert_eq!(
        cpu_state(Ok(()), Some(&slow), "Intel Core i5-12400", model),
        CpuState::Untested
    );
}

#[test]
fn a_saved_verdict_is_read_with_its_own_limit() {
    let model = TranslationModel::Light.id();
    let passed_under_higher_limit = CpuCheck {
        cpu: "Ryzen".into(),
        model: model.into(),
        secs: 25.0,
        limit: 30.0,
    };
    assert_eq!(
        cpu_state(Ok(()), Some(&passed_under_higher_limit), "Ryzen", model),
        CpuState::Passed
    );

    let failed_under_stricter_limit = CpuCheck {
        cpu: "Ryzen".into(),
        model: model.into(),
        secs: 15.0,
        limit: 10.0,
    };
    assert_eq!(
        cpu_state(Ok(()), Some(&failed_under_stricter_limit), "Ryzen", model),
        CpuState::TooSlow
    );
}

#[test]
fn debug_overrides_never_persist() {
    let model = TranslationModel::Light.id();
    let passed = CalibrationOutcome::Passed(11.3);
    let slow = CalibrationOutcome::TooSlow(24.0);

    assert!(to_save(passed, "Ryzen", model, CALIBRATION_MAX_SECS, true).is_none());
    assert!(to_save(slow, "Ryzen", model, 5.0, true).is_none());

    let saved_pass = to_save(passed, "Ryzen", model, CALIBRATION_MAX_SECS, false);
    assert_eq!(
        saved_pass,
        Some(CpuCheck {
            cpu: "Ryzen".into(),
            model: model.into(),
            secs: 11.3,
            limit: CALIBRATION_MAX_SECS,
        })
    );
    let saved_slow = to_save(slow, "Ryzen", model, CALIBRATION_MAX_SECS, false);
    assert_eq!(
        saved_slow,
        Some(CpuCheck {
            cpu: "Ryzen".into(),
            model: model.into(),
            secs: 24.0,
            limit: CALIBRATION_MAX_SECS,
        })
    );

    // Only the calibration-time override fakes the verdict; the hardware ones give real measurements.
    assert!(!DebugOverrides::default().fakes_verdict());
    assert!(
        !DebugOverrides {
            no_gpu: true,
            ..Default::default()
        }
        .fakes_verdict()
    );
    assert!(
        !DebugOverrides {
            vram_gib: Some(6.0),
            ..Default::default()
        }
        .fakes_verdict()
    );
    assert!(
        DebugOverrides {
            calibration_max_secs: Some(5.0),
            ..Default::default()
        }
        .fakes_verdict()
    );

    // Verify `is_active` detects any single override.
    assert!(!DebugOverrides::default().is_active());
    assert!(
        DebugOverrides {
            no_gpu: true,
            ..Default::default()
        }
        .is_active()
    );
    assert!(
        DebugOverrides {
            vram_gib: Some(6.0),
            ..Default::default()
        }
        .is_active()
    );
    assert!(
        DebugOverrides {
            calibration_max_secs: Some(5.0),
            ..Default::default()
        }
        .is_active()
    );
}

#[test]
fn a_saved_verdict_does_not_stand_in_the_way_of_a_debug_timing_override() {
    let model = TranslationModel::Light.id();
    let saved = CpuCheck {
        cpu: "Ryzen".into(),
        model: model.into(),
        secs: 11.0,
        limit: CALIBRATION_MAX_SECS,
    };
    let session = CpuCheck {
        secs: 30.0,
        limit: 5.0,
        ..saved.clone()
    };
    let timing = DebugOverrides {
        calibration_max_secs: Some(5.0),
        ..Default::default()
    };
    // No override: the saved verdict counts and the session one is not looked at.
    assert_eq!(
        effective_cpu_check(&DebugOverrides::default(), Some(&saved), Some(&session)),
        Some(&saved)
    );
    // An override: the saved verdict is out of play, so the check runs (untested) and its result stays here.
    // The hardware overrides leave the saved verdict in force.
    let hardware = DebugOverrides {
        no_gpu: true,
        vram_gib: Some(4.0),
        ..Default::default()
    };
    assert_eq!(
        effective_cpu_check(&hardware, Some(&saved), Some(&session)),
        Some(&saved)
    );
    assert_eq!(effective_cpu_check(&timing, Some(&saved), None), None);
    assert_eq!(
        cpu_state(
            Ok(()),
            effective_cpu_check(&timing, Some(&saved), None),
            "Ryzen",
            model
        ),
        CpuState::Untested
    );
    assert_eq!(
        effective_cpu_check(&timing, Some(&saved), Some(&session)),
        Some(&session)
    );
    assert_eq!(
        cpu_state(
            Ok(()),
            effective_cpu_check(&timing, Some(&saved), Some(&session)),
            "Ryzen",
            model
        ),
        CpuState::TooSlow
    );
}

#[test]
fn debug_overrides_are_ignored_in_release() {
    let env = |key: &str| match key {
        "LANTERNA_DEBUG_NO_GPU" => Some("1".into()),
        "LANTERNA_DEBUG_VRAM_GIB" => Some("6".into()),
        "LANTERNA_DEBUG_CALIBRATION_SECS" => Some("5".into()),
        _ => None,
    };

    // Release builds ignore every override.
    let release = DebugOverrides::parse_for(false, env);
    assert_eq!(release, DebugOverrides::default());
    assert!(!release.is_active());
    assert_eq!(calibration_limit(&release), CALIBRATION_MAX_SECS);

    let hw = Hardware {
        gpu: GpuInfo {
            kind: Gpu::Discrete,
            name: "RX 6700 XT".into(),
            vram: 12 * GIB,
            index: 0,
        },
        cpu: CpuInfo {
            name: "Ryzen 5 3600".into(),
            logical: 12,
            avx2: true,
            ram_total: 16 * GIB,
        },
    };
    assert_eq!(apply(&release, &hw), hw);

    // Debug builds parse and apply the overrides.
    let debug = DebugOverrides::parse_for(true, env);
    assert!(debug.no_gpu);
    assert_eq!(debug.vram_gib, Some(6.0));
    assert_eq!(debug.calibration_max_secs, Some(5.0));
    assert!(debug.is_active());
    assert_eq!(calibration_limit(&debug), 5.0);

    let no_gpu_hw = apply(&debug, &hw);
    assert_eq!(no_gpu_hw.gpu.kind, Gpu::None);
    assert_eq!(no_gpu_hw.gpu.vram, 0);
    assert_eq!(no_gpu_hw.cpu, hw.cpu);

    let vram_only = DebugOverrides::parse_for(true, |k| match k {
        "LANTERNA_DEBUG_VRAM_GIB" => Some("7.5".into()),
        _ => None,
    });
    let vram_hw = apply(&vram_only, &hw);
    assert_eq!(vram_hw.gpu.kind, Gpu::Discrete);
    assert_eq!(vram_hw.gpu.vram, ACCURATE_MIN_VRAM);
    assert_eq!(vram_hw.gpu.index, 0);

    // `parse` respects the current build profile.
    if cfg!(debug_assertions) {
        assert_eq!(DebugOverrides::parse(env), debug);
    } else {
        assert_eq!(DebugOverrides::parse(env), DebugOverrides::default());
    }
}

#[test]
fn the_calibration_batch_has_ten_lines() {
    assert_eq!(CALIBRATION_LINES.len(), 10);
    for line in CALIBRATION_LINES {
        assert!(!line.trim().is_empty());
        assert_eq!(line, line.trim());
    }
}

#[test]
fn low_free_ram_is_temporary_and_never_saved() {
    assert!(CpuReason::LowFreeRam.is_temporary());
    assert!(!CpuReason::NoAvx2.is_temporary());
    assert!(!CpuReason::FewProcessors.is_temporary());
    assert!(!CpuReason::LittleRam.is_temporary());

    let model = TranslationModel::Light.id();
    let saved = CpuCheck {
        cpu: "Ryzen".into(),
        model: model.into(),
        secs: 11.3,
        limit: CALIBRATION_MAX_SECS,
    };
    // Temporarily low free RAM blocks the CPU now without invalidating a saved calibration.
    assert_eq!(
        cpu_state(Err(CpuReason::LowFreeRam), Some(&saved), "Ryzen", model),
        CpuState::Unfit(CpuReason::LowFreeRam)
    );
    // Once RAM is available again, the saved verdict applies directly.
    assert_eq!(
        cpu_state(Ok(()), Some(&saved), "Ryzen", model),
        CpuState::Passed
    );
}

#[test]
fn an_interrupted_calibration_saves_nothing() {
    let model = TranslationModel::Light.id();
    assert!(
        to_save(
            CalibrationOutcome::Aborted,
            "Ryzen",
            model,
            CALIBRATION_MAX_SECS,
            false
        )
        .is_none()
    );
    assert!(
        to_save(
            CalibrationOutcome::Aborted,
            "Ryzen",
            model,
            CALIBRATION_MAX_SECS,
            true
        )
        .is_none()
    );
}
