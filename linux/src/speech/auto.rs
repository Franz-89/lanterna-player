//! Decisions for automatic subtitle translation that need no window, process or disk. Same rules
//! as `windows/src/speech/auto.rs`: the local engine is judged from the hardware plan (see
//! [`Local`], [`engine_ready`], [`calibrates_first`]).

use std::path::Path;

use lanterna_core::speech::{lang::is_same_language, planner::GAP_EPS};

use lanterna_core::speech::TranslationChoice;

use super::logic::{self, is_local_file};
use super::models::{self, Capacity, CpuState, Placement, Plan};
use super::translate::LocalPlan;
use super::{TFail, TOutcome, TPhase};

/// A trimmed subtitle language tag, if it names a known language.
pub fn known_language(tag: Option<&str>) -> Option<&str> {
    let tag = tag?.trim();
    (!tag.is_empty()
        && !["und", "mis", "mul", "zxx"]
            .iter()
            .any(|unknown| tag.eq_ignore_ascii_case(unknown)))
    .then_some(tag)
}

/// The selected subtitle and alternatives for the current file.
#[derive(Debug, Clone)]
pub struct Need {
    /// Language of the subtitle track being shown.
    pub selected_lang: Option<String>,
    /// Whether the shown track has text that can be translated.
    pub selected_is_text: bool,
    /// Languages of all other subtitle tracks, including generated and translated ones.
    pub other_langs: Vec<Option<String>>,
    /// The desired subtitle language.
    pub target: String,
    /// Whether the file is local and playback is on this computer.
    pub available: bool,
}

/// Whether the file needs a translation into the target language.
pub fn needs_translation(need: &Need) -> bool {
    need.available
        && need.selected_is_text
        && known_language(need.selected_lang.as_deref())
            .is_some_and(|lang| !is_same_language(lang, &need.target))
        && !need
            .other_langs
            .iter()
            .filter_map(|lang| known_language(lang.as_deref()))
            .any(|lang| is_same_language(lang, &need.target))
}

/// The automatic translation decisions already made for this file load.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct FileState {
    /// The question was shown.
    pub asked: bool,
    /// The user answered No to the question.
    pub declined: bool,
    /// The user picked a track by hand or stopped the run.
    pub took_over: bool,
    /// An automatic run was started.
    pub started: bool,
}

/// What automatic translation should do at the current state change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoAction {
    /// Leave playback as it is.
    Nothing,
    /// Ask whether to enable automatic translation.
    Ask,
    /// Begin an automatic translation.
    Start,
}

/// Current playback, settings and file state for an automatic translation decision.
#[derive(Debug, Clone, Copy)]
pub struct Inputs {
    /// Whether the selected subtitle needs translation.
    pub needed: bool,
    /// Whether local translation is known to be unavailable on this computer.
    pub unavailable: bool,
    /// Whether automatic translation is enabled.
    pub option_on: bool,
    /// Whether the user chose not to be asked again.
    pub never_ask: bool,
    /// Whether the local engine and model are installed and usable without setup.
    pub engine_ready: bool,
    /// Whether another dialog is open.
    pub dialog_open: bool,
    /// Whether a translation is already running.
    pub running: bool,
    /// Decisions already made for this file load.
    pub file: FileState,
}

/// Chooses whether to ask, start a run, or leave playback as it is.
pub fn decide(i: &Inputs) -> AutoAction {
    if !i.needed || i.unavailable || i.file.took_over || i.running {
        return AutoAction::Nothing;
    }
    if i.option_on {
        return if i.engine_ready && !i.file.started {
            AutoAction::Start
        } else {
            AutoAction::Nothing
        };
    }
    if i.never_ask || i.file.asked || i.file.declined || i.dialog_open {
        AutoAction::Nothing
    } else {
        AutoAction::Ask
    }
}

/// Whether the playback position is within a covered range, allowing for the planner's tolerance.
pub fn position_covered(covered: &[(f64, f64)], position: f64) -> bool {
    covered
        .iter()
        .any(|&(start, end)| position >= start - GAP_EPS && position <= end + GAP_EPS)
}

/// What the local translation engine looks like on this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Local {
    /// It cannot translate here at all (no engine to be had, or no model fits the hardware).
    pub unavailable: bool,
    /// It can start without a download: the engine and the model are installed and, on the
    /// processor, the processor check did not fail.
    pub ready: bool,
    /// The next run checks the processor first (processor path, no verdict yet).
    pub calibrates: bool,
}

/// Whether the local translation engine can start without a download prompt: a plan exists, its
/// model and engine are installed, and on the processor path the verdict is passed or not yet known
/// (the run then checks the processor first, before translating).
pub fn engine_ready(plan: Option<Plan>, missing: bool, cpu: CpuState) -> bool {
    match plan {
        Some(Plan {
            placement: Placement::Gpu,
            ..
        }) => !missing,
        Some(Plan {
            placement: Placement::Cpu,
            ..
        }) => !missing && cpu.usable(),
        None => false,
    }
}

/// Whether a run on this plan checks the processor first (processor path, verdict not yet known).
pub fn calibrates_first(plan: Option<Plan>, cpu: CpuState) -> bool {
    matches!(
        plan,
        Some(Plan {
            placement: Placement::Cpu,
            ..
        })
    ) && cpu == CpuState::Untested
}

/// Whether the end of a run that no opt-in owns turns the option off: a too slow processor found by
/// the check of the option already on. Debug overrides play no part: this always happens.
pub fn too_slow_turns_option_off(outcome: TOutcome, option_on: bool, shutting_down: bool) -> bool {
    outcome == TOutcome::TooSlow && option_on && !shutting_down
}

/// The state of the local engine from the hardware (`cap`), the model the user chose, where the
/// engine comes from and what is installed in `models`.
pub fn local_state(
    cap: &Capacity,
    choice: TranslationChoice,
    plan: &LocalPlan,
    models: &Path,
) -> Local {
    let nothing = Local {
        unavailable: true,
        ready: false,
        calibrates: false,
    };
    let LocalPlan::Ready { download, .. } = plan else {
        return nothing;
    };
    let Some(chosen) = models::choose(choice, cap) else {
        return nothing;
    };
    let missing =
        !logic::missing_translation_components(models, *download, chosen.model).is_empty();
    Local {
        unavailable: false,
        ready: engine_ready(Some(chosen), missing, cap.cpu),
        calibrates: calibrates_first(Some(chosen), cap.cpu),
    }
}

/// A cached track suppresses the question even before mpv reports the new track list.
/// A partial translation can still resume from its original source.
pub fn need_with_cache(need: &Need, cached: bool, resume: bool, option_on: bool) -> bool {
    if resume {
        need.available && option_on
    } else {
        !cached && needs_translation(need)
    }
}

/// Playback is of a local file on this computer, and it is the file the player holds.
pub fn available(
    has_media: bool,
    casting: bool,
    loaded: Option<&str>,
    playing: Option<&str>,
) -> bool {
    has_media && !casting && loaded == playing && loaded.is_some_and(is_local_file)
}

/// The opt-in may set the engine up without a file to translate, but not while casting.
pub fn may_setup(enabling: bool, casting: bool) -> bool {
    enabling && !casting
}

pub fn begins_feedback(phase: TPhase, setup_only: bool, reached_translation: bool) -> bool {
    phase == TPhase::Translating && !setup_only && !reached_translation
}

pub fn feedback_active(reached_translation: bool, file: FileState) -> bool {
    reached_translation && !file.took_over
}

pub fn select_produced(file: FileState, waiting: bool, reached_translation: bool) -> bool {
    !file.took_over && (waiting || !reached_translation)
}

pub fn takes_over(file: FileState, waiting: bool, automatic: bool, stopped: bool) -> bool {
    stopped || waiting || file.started || automatic
}

#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    Enable,
    No {
        decline_file: bool,
        never_ask: bool,
    },
    /// The question was about another file or subtitle than the current one: only a ticked "never
    /// ask again" survives; the choice itself is not applied to what is open now.
    Stale {
        never_ask: bool,
    },
    /// The question was taken back because it no longer applies: nothing is declined, enabled or remembered.
    Withdrawn,
}

/// `current`: the question was asked for the file load and the subtitle that are selected now.
/// `withdrawn`: the question was closed by the application, not answered by the user.
pub fn answer(yes: bool, never: bool, current: bool, withdrawn: bool) -> Answer {
    if withdrawn {
        Answer::Withdrawn
    } else if !current {
        Answer::Stale {
            never_ask: !yes && never,
        }
    } else if yes {
        Answer::Enable
    } else {
        Answer::No {
            decline_file: true,
            never_ask: never,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum EnableResult {
    /// The opt-in is undone: the option goes off again.
    Disable,
    /// The run was cut short without a refusal: the opt-in goes on.
    Pending,
    Done,
}

/// How the end of a run decides about the opt-in it was started under.
pub fn enable_result(
    enabling: bool,
    outcome: TOutcome,
    stopped: bool,
    shutting_down: bool,
) -> EnableResult {
    if !enabling || shutting_down {
        return EnableResult::Done;
    }
    match outcome {
        TOutcome::Declined | TOutcome::TooSlow | TOutcome::Failed(TFail::Download(_)) => {
            EnableResult::Disable
        }
        TOutcome::Cancelled if stopped => EnableResult::Disable,
        // Not ready is no refusal: the opt-in goes on and the window looks again.
        TOutcome::Cancelled | TOutcome::NotReady => EnableResult::Pending,
        _ => EnableResult::Done,
    }
}

pub fn retry_cache_hit(loading: bool, running: bool, same_target: bool) -> bool {
    loading || running || !same_target
}

#[derive(Default, PartialEq, Eq)]
enum LookupStatus {
    #[default]
    Unchecked,
    Pending,
    Checked,
    Exhausted,
}

/// A cache check and its retry budget for the current source and target of a file load.
pub struct CacheLookup<K> {
    key: Option<K>,
    status: LookupStatus,
    retried: bool,
}

impl<K> Default for CacheLookup<K> {
    fn default() -> Self {
        Self {
            key: None,
            status: LookupStatus::Unchecked,
            retried: false,
        }
    }
}

impl<K: PartialEq> CacheLookup<K> {
    pub fn set_key(&mut self, key: K) -> bool {
        if self.key.as_ref() == Some(&key) {
            return false;
        }
        *self = Self {
            key: Some(key),
            ..Self::default()
        };
        true
    }

    pub fn key(&self) -> Option<&K> {
        self.key.as_ref()
    }

    pub fn needs_check(&self) -> bool {
        self.status == LookupStatus::Unchecked
    }

    pub fn pending(&self) -> bool {
        self.status == LookupStatus::Pending
    }

    pub fn start(&mut self) {
        self.status = LookupStatus::Pending;
    }

    pub fn finish(&mut self) {
        self.status = LookupStatus::Checked;
    }

    pub fn recheck(&mut self) {
        if self.status != LookupStatus::Exhausted {
            self.status = LookupStatus::Unchecked;
        }
    }

    pub fn abandon(&mut self) {
        self.status = if std::mem::replace(&mut self.retried, true) {
            LookupStatus::Exhausted
        } else {
            LookupStatus::Unchecked
        };
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum FollowAction {
    Drop,
    Retry,
    Start,
}

pub fn follow_action(option_on: bool, took_over: bool, ready: bool) -> FollowAction {
    if !option_on || took_over {
        FollowAction::Drop
    } else if ready {
        FollowAction::Start
    } else {
        FollowAction::Retry
    }
}

pub fn select_cached(option_on: bool, file: FileState) -> bool {
    option_on && !file.took_over
}

#[cfg(test)]
mod tests {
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
}
