use super::super::Fail;
use super::super::gpu::GIB;
use super::super::logic::Gpu;
use super::*;
use lanterna_core::speech::TranslationModel;

#[test]
fn only_refusal_undoes_an_opt_in() {
    use EnableResult::*;
    for outcome in [
        TOutcome::Declined,
        TOutcome::Failed(TFail::Download(Fail::Disk)),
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
fn runs_require_local_playback() {
    let local = Some("/home/me/film.mkv");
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

fn gpu_cap(vram_gib: u64) -> Capacity {
    Capacity {
        gpu: Gpu::Discrete,
        vram: vram_gib * GIB,
        cpu: CpuState::Untested,
    }
}

const CPU_ONLY: Capacity = Capacity {
    gpu: Gpu::None,
    vram: 0,
    cpu: CpuState::Untested,
};

#[test]
fn the_local_engine_follows_the_hardware_plan_and_what_is_installed() {
    let nowhere = Path::new("/nonexistent/lanterna-models");
    let engine = EnginePlan {
        exe: "llama-server".into(),
        gpu: true,
        download: None,
    };
    let ready = Some(&engine);
    let auto = TranslationChoice::Auto;
    // No engine to be had: not available at all, whatever the hardware.
    let gone = local_state(&gpu_cap(12), auto, None, nowhere);
    assert!(gone.unavailable && !gone.ready);
    // A processor that cannot do it, and no card: not available.
    let unfit = Capacity {
        cpu: CpuState::Unfit(models::CpuReason::NoAvx2),
        ..CPU_ONLY
    };
    assert!(local_state(&unfit, auto, ready, nowhere).unavailable);
    // A card or a processor that can: available, not ready (the model is not installed).
    for cap in [gpu_cap(12), gpu_cap(4), CPU_ONLY] {
        let l = local_state(&cap, auto, ready, nowhere);
        assert!(!l.unavailable && !l.ready, "{cap:?}");
    }
    // Only the processor path with an untested processor checks it first.
    assert!(local_state(&CPU_ONLY, auto, ready, nowhere).calibrates);
    assert!(!local_state(&gpu_cap(4), auto, ready, nowhere).calibrates);
    // A saved choice that does not fit acts as automatic.
    assert!(!local_state(&CPU_ONLY, TranslationChoice::Accurate, ready, nowhere).unavailable);
}

fn plan(model: TranslationModel, placement: Placement) -> Option<Plan> {
    Some(Plan { model, placement })
}

#[test]
fn engine_ready_needs_a_plan_the_installed_model_and_a_usable_processor() {
    use super::super::models::CpuReason;
    let gpu_light = plan(TranslationModel::Light, Placement::Gpu);
    let gpu_accurate = plan(TranslationModel::Accurate, Placement::Gpu);
    let cpu_light = plan(TranslationModel::Light, Placement::Cpu);
    assert!(!engine_ready(None, false, CpuState::Passed));
    for p in [gpu_light, gpu_accurate] {
        assert!(!engine_ready(p, true, CpuState::Passed));
        for cpu in [
            CpuState::Untested,
            CpuState::TooSlow,
            CpuState::Unfit(CpuReason::NoAvx2),
        ] {
            assert!(engine_ready(p, false, cpu), "{cpu:?}");
        }
    }
    assert!(!engine_ready(cpu_light, true, CpuState::Untested));
    assert!(engine_ready(cpu_light, false, CpuState::Untested));
    assert!(engine_ready(cpu_light, false, CpuState::Passed));
    assert!(!engine_ready(cpu_light, false, CpuState::TooSlow));
    assert!(!engine_ready(
        cpu_light,
        false,
        CpuState::Unfit(CpuReason::LowFreeRam)
    ));
    assert!(calibrates_first(cpu_light, CpuState::Untested));
    assert!(!calibrates_first(cpu_light, CpuState::Passed));
    assert!(!calibrates_first(gpu_light, CpuState::Untested));
}

#[test]
fn a_too_slow_processor_turns_the_option_off_and_not_ready_is_no_refusal() {
    assert!(too_slow_turns_option_off(TOutcome::TooSlow, true, false));
    assert!(!too_slow_turns_option_off(TOutcome::TooSlow, false, false));
    assert!(!too_slow_turns_option_off(TOutcome::TooSlow, true, true));
    assert!(!too_slow_turns_option_off(TOutcome::NotReady, true, false));
    assert_eq!(
        enable_result(true, TOutcome::TooSlow, false, false),
        EnableResult::Disable
    );
    assert_eq!(
        enable_result(false, TOutcome::TooSlow, false, false),
        EnableResult::Done
    );
    assert_eq!(
        enable_result(true, TOutcome::NotReady, false, false),
        EnableResult::Pending
    );
    assert_eq!(
        enable_result(false, TOutcome::NotReady, false, false),
        EnableResult::Done
    );
}
