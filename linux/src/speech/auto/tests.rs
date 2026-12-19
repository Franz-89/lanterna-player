use super::super::Fail;
use super::super::gpu::GIB;
use super::super::logic::Gpu;
use super::*;
use lanterna_core::speech::TranslationModel;

fn need() -> Need {
    Need {
        selected_lang: Some("en".into()),
        selected_is_text: true,
        other_langs: vec![],
        target: "it".into(),
        available: true,
    }
}

#[test]
fn a_partial_cache_resumes_only_with_the_option_on_and_local_playback() {
    let mut need = need();
    assert!(need_with_cache(&need, false, false, false));
    assert!(!need_with_cache(&need, true, false, false));
    assert!(!need_with_cache(&need, true, false, true));
    need.selected_lang = Some("it".into());
    assert!(!need_with_cache(&need, true, true, false));
    assert!(need_with_cache(&need, true, true, true));
    need.available = false;
    assert!(!need_with_cache(&need, true, true, true));
}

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
fn picks_after_start_and_all_stops_take_over() {
    let file = FileState::default();
    assert!(!takes_over(file, false, false, false));
    assert!(takes_over(file, true, false, false));
    assert!(takes_over(
        FileState {
            started: true,
            ..file
        },
        false,
        false,
        false
    ));
    assert!(takes_over(file, false, true, false));
    assert!(takes_over(file, false, false, true));
}

#[test]
fn an_answer_applies_only_to_the_question_that_is_still_open() {
    assert_eq!(answer(true, true, true, false), Answer::Enable);
    assert_eq!(
        answer(false, true, true, false),
        Answer::No {
            decline_file: true,
            never_ask: true
        }
    );
    assert_eq!(
        answer(false, false, true, false),
        Answer::No {
            decline_file: true,
            never_ask: false
        }
    );
    // A late answer enables nothing and declines nothing; only the ticked box is kept.
    assert_eq!(
        answer(true, true, false, false),
        Answer::Stale { never_ask: false }
    );
    assert_eq!(
        answer(false, true, false, false),
        Answer::Stale { never_ask: true }
    );
    assert_eq!(
        answer(false, false, false, false),
        Answer::Stale { never_ask: false }
    );
}

#[test]
fn a_withdrawn_question_declines_nothing_and_remembers_nothing() {
    for (yes, never, current) in [
        (true, true, true),
        (false, true, true),
        (false, true, false),
        (false, false, true),
    ] {
        assert_eq!(
            answer(yes, never, current, true),
            Answer::Withdrawn,
            "yes={yes} never={never} current={current}"
        );
    }
}

#[test]
fn dropped_hits_need_another_lookup() {
    assert!(retry_cache_hit(true, false, true));
    assert!(retry_cache_hit(false, true, true));
    assert!(retry_cache_hit(false, false, false));
    assert!(!retry_cache_hit(false, false, true));
}

#[test]
fn follow_retries_until_ready() {
    assert_eq!(follow_action(true, false, false), FollowAction::Retry);
    assert_eq!(follow_action(true, false, true), FollowAction::Start);
    assert_eq!(follow_action(false, false, false), FollowAction::Drop);
    assert_eq!(follow_action(true, true, true), FollowAction::Drop);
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
fn opt_in_setup_allows_an_empty_player_or_stream_but_waits_for_casting() {
    let stream = Some("https://example.org/film.mkv");
    for (has_media, path) in [(false, None), (true, stream)] {
        assert!(!available(has_media, false, path, path));
        assert!(may_setup(true, false));
        assert!(!may_setup(false, false));
        assert!(!may_setup(true, true));
    }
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

#[test]
fn abandoned_lookup_retries_once_per_file_source_and_target() {
    let mut lookup = CacheLookup::default();
    for key in [(Some(1), "it"), (Some(2), "it"), (Some(2), "fr")] {
        assert!(lookup.set_key(key));
        for attempt in 0..2 {
            assert!(lookup.needs_check());
            lookup.start();
            assert!(lookup.pending());
            assert!(!lookup.set_key(key));
            lookup.abandon();
            assert!(!lookup.pending());
            assert_eq!(lookup.needs_check(), attempt == 0);
        }
        lookup.recheck();
        assert!(!lookup.needs_check());
    }
    lookup = CacheLookup::default(); // A new file load can reuse the same track ID.
    assert!(lookup.set_key((Some(2), "fr")));
    assert!(lookup.needs_check());
}

#[test]
fn cached_track_respects_the_option_and_manual_choice() {
    let file = FileState::default();
    assert!(select_cached(true, file));
    assert!(!select_cached(false, file));
    assert!(!select_cached(
        true,
        FileState {
            took_over: true,
            ..file
        }
    ));
}

#[test]
fn only_a_known_tag_names_a_language() {
    for tag in [
        None,
        Some(""),
        Some(" \t"),
        Some("und"),
        Some(" mis "),
        Some("MUL"),
        Some("zxx"),
    ] {
        assert_eq!(known_language(tag), None, "{tag:?}");
    }
    assert_eq!(known_language(Some(" en ")), Some("en"));
}

#[test]
fn translation_needs_a_foreign_text_track_and_no_target_track() {
    let base = need();
    assert!(needs_translation(&base));
    // The same language with another code.
    assert!(!needs_translation(&Need {
        selected_lang: Some("ita".into()),
        ..base.clone()
    }));
    // An unknown language says nothing.
    assert!(!needs_translation(&Need {
        selected_lang: Some("und".into()),
        ..base.clone()
    }));
    // Picture subtitles cannot be translated.
    assert!(!needs_translation(&Need {
        selected_is_text: false,
        ..base.clone()
    }));
    // A track in the target language is already there (a translated or generated one too).
    assert!(!needs_translation(&Need {
        other_langs: vec![None, Some("it".into())],
        ..base.clone()
    }));
    assert!(needs_translation(&Need {
        other_langs: vec![None, Some("und".into()), Some("fr".into())],
        ..base.clone()
    }));
    assert!(!needs_translation(&Need {
        available: false,
        ..base
    }));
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
fn decide_never_asks_when_unavailable() {
    let i = Inputs {
        unavailable: true,
        ..inputs()
    };
    assert_eq!(decide(&i), AutoAction::Nothing);
    assert_eq!(
        decide(&Inputs {
            option_on: true,
            engine_ready: true,
            ..i
        }),
        AutoAction::Nothing
    );
    assert_eq!(decide(&inputs()), AutoAction::Ask);
}

#[test]
fn asks_once_when_the_option_is_off_and_the_dialog_can_open() {
    let i = inputs();
    assert_eq!(decide(&i), AutoAction::Ask);
    for blocked in [
        Inputs {
            never_ask: true,
            ..i
        },
        Inputs {
            dialog_open: true,
            ..i
        },
        Inputs {
            file: FileState {
                asked: true,
                ..i.file
            },
            ..i
        },
        Inputs {
            file: FileState {
                declined: true,
                ..i.file
            },
            ..i
        },
    ] {
        assert_eq!(decide(&blocked), AutoAction::Nothing);
    }
}

#[test]
fn the_option_starts_one_ready_run_without_asking() {
    let mut i = Inputs {
        option_on: true,
        ..inputs()
    };
    assert_eq!(decide(&i), AutoAction::Nothing);
    i.engine_ready = true;
    assert_eq!(decide(&i), AutoAction::Start);
    assert_eq!(
        decide(&Inputs {
            file: FileState {
                started: true,
                ..i.file
            },
            ..i
        }),
        AutoAction::Nothing
    );
}

#[test]
fn neither_action_runs_when_unneeded_taken_over_or_already_running() {
    for option_on in [false, true] {
        let i = Inputs {
            option_on,
            engine_ready: true,
            ..inputs()
        };
        for blocked in [
            Inputs { needed: false, ..i },
            Inputs {
                file: FileState {
                    took_over: true,
                    ..i.file
                },
                ..i
            },
            Inputs { running: true, ..i },
        ] {
            assert_eq!(decide(&blocked), AutoAction::Nothing);
        }
    }
}

#[test]
fn coverage_includes_both_borders_with_tolerance() {
    let covered = [(1.0, 3.0), (5.0, 10.0)];
    for position in [1.0, 3.0, 1.0 - GAP_EPS, 3.0 + GAP_EPS, 10.0] {
        assert!(position_covered(&covered, position), "{position}");
    }
    for position in [1.0 - GAP_EPS - 0.001, 3.0 + GAP_EPS + 0.001, 4.0, 11.0] {
        assert!(!position_covered(&covered, position), "{position}");
    }
    assert!(!position_covered(&[], 0.0));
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
    let ready = LocalPlan::Ready {
        exe: "llama-server".into(),
        download: None,
    };
    let auto = TranslationChoice::Auto;
    // No engine to be had: not available at all, whatever the hardware.
    let gone = local_state(&gpu_cap(12), auto, &LocalPlan::Unavailable, nowhere);
    assert!(gone.unavailable && !gone.ready);
    // A processor that cannot do it, and no card: not available.
    let unfit = Capacity {
        cpu: CpuState::Unfit(models::CpuReason::NoAvx2),
        ..CPU_ONLY
    };
    assert!(local_state(&unfit, auto, &ready, nowhere).unavailable);
    // A card or a processor that can: available, not ready (the model is not installed).
    for cap in [gpu_cap(12), gpu_cap(4), CPU_ONLY] {
        let l = local_state(&cap, auto, &ready, nowhere);
        assert!(!l.unavailable && !l.ready, "{cap:?}");
    }
    // Only the processor path with an untested processor checks it first.
    assert!(local_state(&CPU_ONLY, auto, &ready, nowhere).calibrates);
    assert!(!local_state(&gpu_cap(4), auto, &ready, nowhere).calibrates);
    // A saved choice that does not fit acts as automatic.
    assert!(!local_state(&CPU_ONLY, TranslationChoice::Accurate, &ready, nowhere).unavailable);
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
