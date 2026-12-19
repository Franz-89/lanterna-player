use super::*;

#[test]
fn enable_action_waits_for_hardware_and_stops_when_nothing_fits() {
    use lanterna_core::speech::TranslationModel;
    let gpu_plan = Some(Plan {
        model: TranslationModel::Accurate,
        placement: Placement::Gpu,
    });
    let cpu_plan = Some(Plan {
        model: TranslationModel::Light,
        placement: Placement::Cpu,
    });
    assert_eq!(enable_action(false, None), EnableAction::Wait);
    assert_eq!(enable_action(false, gpu_plan), EnableAction::Wait);
    assert_eq!(enable_action(true, None), EnableAction::Unavailable);
    assert_eq!(enable_action(true, cpu_plan), EnableAction::Start);
    assert_eq!(enable_action(true, gpu_plan), EnableAction::Start);
}

#[test]
fn enable_result_turns_the_option_off_when_too_slow() {
    use EnableResult::*;
    assert_eq!(
        enable_result(true, TOutcome::TooSlow, false, false),
        Disable
    );
    assert_eq!(enable_result(false, TOutcome::TooSlow, false, false), Done);
    assert_eq!(enable_result(true, TOutcome::TooSlow, false, true), Done);
}

#[test]
fn only_refusal_undoes_an_opt_in() {
    use EnableResult::*;
    for outcome in [
        TOutcome::Declined,
        TOutcome::Failed(TFail::Download(crate::speech::Fail::Disk)),
    ] {
        assert_eq!(enable_result(true, outcome, false, false), Disable);
        assert_eq!(enable_result(false, outcome, false, false), Done);
    }
    assert_eq!(
        enable_result(true, TOutcome::Cancelled, true, false),
        Disable
    );
    assert_eq!(
        enable_result(true, TOutcome::Cancelled, false, false),
        Pending
    );
    assert_eq!(enable_result(true, TOutcome::Cancelled, false, true), Done);
    for outcome in [
        TOutcome::Complete,
        TOutcome::UpTo,
        TOutcome::Failed(TFail::Engine),
    ] {
        assert_eq!(enable_result(true, outcome, false, false), Done);
    }
}

#[test]
fn only_a_lasting_reason_turns_the_option_off() {
    use super::super::models::CpuReason;
    let low_ram = Why::Cpu(CpuReason::LowFreeRam);
    for why in [
        Why::Cpu(CpuReason::NoAvx2),
        Why::Cpu(CpuReason::FewProcessors),
        Why::Cpu(CpuReason::LittleRam),
        Why::TooSlow,
        Why::NeedsGpu { gib_needed: 7.5 },
    ] {
        assert_eq!(
            unavailable_action(true, false, why),
            UnavailableAction::Disable,
            "{why:?}"
        );
        assert!(!why.is_temporary());
    }
    assert!(low_ram.is_temporary());
    assert_eq!(
        unavailable_action(true, false, low_ram),
        UnavailableAction::Keep
    );
    // A card that may still turn up: look again once, then keep the option rather than decide on a guess.
    assert_eq!(
        unavailable_action(false, false, Why::TooSlow),
        UnavailableAction::Reprobe
    );
    assert_eq!(
        unavailable_action(false, true, Why::TooSlow),
        UnavailableAction::Keep
    );
    assert_eq!(
        unavailable_action(true, true, Why::TooSlow),
        UnavailableAction::Disable
    );
}

#[test]
fn a_missing_component_or_a_low_memory_start_is_not_a_refusal() {
    use EnableResult::*;
    assert_eq!(
        enable_result(true, TOutcome::NotReady, false, false),
        Pending
    );
    assert_eq!(enable_result(false, TOutcome::NotReady, false, false), Done);
    assert_eq!(
        enable_result(true, TOutcome::NotReady, true, false),
        Pending
    );
}

#[test]
fn runs_require_local_playback() {
    let local = Some("C:/film.mkv");
    let remote = Some("https://example.org/film.mkv");
    assert!(available(true, false, local, local));
    assert!(!available(true, true, local, local));
    assert!(!available(false, false, local, local));
    assert!(!available(true, false, remote, remote));
    assert!(!available(true, false, local, None));
}

#[test]
fn feedback_begins_at_the_first_translation_phase() {
    let file = FileState::default();
    for phase in [
        TPhase::Preparing,
        TPhase::Downloading,
        TPhase::Starting,
        TPhase::Waiting,
    ] {
        assert!(!begins_feedback(phase, false, false));
    }
    assert!(!feedback_active(false, file));
    assert!(begins_feedback(TPhase::Translating, false, false));
    assert!(!begins_feedback(TPhase::Translating, true, false));
    assert!(!begins_feedback(TPhase::Translating, false, true));
    assert!(feedback_active(true, file));
    assert!(!feedback_active(
        true,
        FileState {
            took_over: true,
            ..file
        }
    ));
    assert!(select_produced(file, false, false)); // Cached text can arrive before the phase.
    assert!(select_produced(file, true, true));
    assert!(!select_produced(file, false, true));
}

fn inputs() -> Inputs {
    Inputs {
        needed: true,
        unavailable: false,
        option_on: false,
        never_ask: false,
        engine_ready: false,
        dialog_open: false,
        running: false,
        file: FileState::default(),
    }
}

#[test]
fn engine_ready_needs_plan_installed_model_and_passed_calibration() {
    use super::super::models::CpuReason;
    use lanterna_core::speech::TranslationModel;

    let gpu_light = Plan {
        model: TranslationModel::Light,
        placement: Placement::Gpu,
    };
    let gpu_accurate = Plan {
        model: TranslationModel::Accurate,
        placement: Placement::Gpu,
    };
    let cpu_light = Plan {
        model: TranslationModel::Light,
        placement: Placement::Cpu,
    };

    // No viable plan is never ready.
    assert!(!engine_ready(None, false, CpuState::Passed));
    assert!(!engine_ready(None, true, CpuState::Passed));

    // GPU plans need only the installed model (CPU calibration does not apply).
    for plan in [gpu_light, gpu_accurate] {
        assert!(!engine_ready(Some(plan), true, CpuState::Passed));
        assert!(engine_ready(Some(plan), false, CpuState::Untested));
        assert!(engine_ready(Some(plan), false, CpuState::TooSlow));
        assert!(engine_ready(
            Some(plan),
            false,
            CpuState::Unfit(CpuReason::NoAvx2)
        ));
    }

    // CPU plan requires the installed model and a verdict that is passed or not yet known.
    assert!(!engine_ready(Some(cpu_light), true, CpuState::Passed));
    assert!(!engine_ready(Some(cpu_light), true, CpuState::Untested));
    assert!(engine_ready(Some(cpu_light), false, CpuState::Untested));
    assert!(calibrates_first(Some(cpu_light), CpuState::Untested));
    assert!(!calibrates_first(Some(cpu_light), CpuState::Passed));
    assert!(!calibrates_first(Some(gpu_light), CpuState::Untested));
    assert!(!engine_ready(Some(cpu_light), false, CpuState::TooSlow));
    assert!(!engine_ready(
        Some(cpu_light),
        false,
        CpuState::Unfit(CpuReason::LowFreeRam)
    ));
    assert!(engine_ready(Some(cpu_light), false, CpuState::Passed));
}

#[test]
fn a_too_slow_calibration_turns_the_option_off_whatever_the_overrides() {
    assert!(too_slow_turns_option_off(TOutcome::TooSlow, true, false));
    assert!(!too_slow_turns_option_off(TOutcome::TooSlow, false, false));
    assert!(!too_slow_turns_option_off(TOutcome::TooSlow, true, true));
    assert!(!too_slow_turns_option_off(TOutcome::NotReady, true, false));
    // The opt-in's own path: a too slow result is a disable.
    assert_eq!(
        enable_result(true, TOutcome::TooSlow, false, false),
        EnableResult::Disable
    );
}

#[test]
fn option_on_starts_on_cpu_with_untested_or_passed_verdict_only() {
    use super::super::models::CpuReason;
    use lanterna_core::speech::TranslationModel;
    let cpu_light = Some(Plan {
        model: TranslationModel::Light,
        placement: Placement::Cpu,
    });
    let action = |cpu| {
        let i = Inputs {
            option_on: true,
            engine_ready: engine_ready(cpu_light, false, cpu),
            ..inputs()
        };
        decide(&i)
    };
    assert_eq!(action(CpuState::Untested), AutoAction::Start);
    assert_eq!(action(CpuState::Passed), AutoAction::Start);
    assert_eq!(action(CpuState::TooSlow), AutoAction::Nothing);
    assert_eq!(
        action(CpuState::Unfit(CpuReason::NoAvx2)),
        AutoAction::Nothing
    );
    // Once started for this file, a transient not-ready outcome does not start it again.
    let started = FileState {
        started: true,
        ..FileState::default()
    };
    let i = Inputs {
        option_on: true,
        engine_ready: true,
        file: started,
        ..inputs()
    };
    assert_eq!(decide(&i), AutoAction::Nothing);
}
