//! Decisions for automatic subtitle translation that need no window, process or disk.

use lanterna_core::speech::{TranslationEngine, lang::is_same_language, planner::GAP_EPS};

use super::logic::{Gpu, is_local_file};
use super::{TFail, TOutcome};

/// A trimmed subtitle language tag, if it names a known language.
pub fn known_language(tag: Option<&str>) -> Option<&str> {
    let tag = tag?.trim();
    (!tag.is_empty() && !["und", "mis", "mul", "zxx"].iter().any(|unknown| tag.eq_ignore_ascii_case(unknown)))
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
    /// Whether the file is local and playback is on this PC.
    pub available: bool,
}

/// Whether the file needs a translation into the target language.
pub fn needs_translation(need: &Need) -> bool {
    need.available
        && need.selected_is_text
        && known_language(need.selected_lang.as_deref()).is_some_and(|lang| !is_same_language(lang, &need.target))
        && !need.other_langs.iter().filter_map(|lang| known_language(lang.as_deref())).any(|lang| is_same_language(lang, &need.target))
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
    /// Whether automatic translation is enabled.
    pub option_on: bool,
    /// Whether the user chose not to be asked again.
    pub never_ask: bool,
    /// Whether the chosen engine is ready without setup.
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
    if !i.needed || i.file.took_over || i.running {
        return AutoAction::Nothing;
    }
    if i.option_on {
        return if i.engine_ready && !i.file.started { AutoAction::Start } else { AutoAction::Nothing };
    }
    if i.never_ask || i.file.asked || i.file.declined || i.dialog_open { AutoAction::Nothing } else { AutoAction::Ask }
}

/// Whether the playback position is within a covered range, allowing for the planner's tolerance.
pub fn position_covered(covered: &[(f64, f64)], position: f64) -> bool {
    covered.iter().any(|&(start, end)| position >= start - GAP_EPS && position <= end + GAP_EPS)
}

/// Whether the translation engine can start without setup or a prompt.
pub fn engine_ready(engine: TranslationEngine, gpu: Option<Gpu>, missing_local: bool, online_usable: bool, notice_ok: bool) -> bool {
    match engine {
        TranslationEngine::Local => gpu == Some(Gpu::Discrete) && !missing_local,
        TranslationEngine::Online => online_usable && notice_ok,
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

/// Only an explicit opt-in can authorize a setup or a download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnableAction {
    Wait,
    Setup,
    Start,
}

pub fn enable_action(engine: TranslationEngine, gpu: Option<Gpu>, online_usable: bool) -> EnableAction {
    match engine {
        TranslationEngine::Local if gpu.is_none() => EnableAction::Wait,
        TranslationEngine::Local if gpu != Some(Gpu::Discrete) => EnableAction::Setup,
        TranslationEngine::Online if !online_usable => EnableAction::Setup,
        _ => EnableAction::Start,
    }
}

pub fn available(has_media: bool, casting: bool, loaded: Option<&str>, playing: Option<&str>) -> bool {
    has_media && !casting && loaded == playing && loaded.is_some_and(is_local_file)
}

pub fn takes_over(file: FileState, waiting: bool, automatic: bool, stopped: bool) -> bool {
    stopped || waiting || file.started || automatic
}

#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    Enable,
    No { decline_file: bool, never_ask: bool },
}

pub fn answer(yes: bool, never: bool, same_path: bool) -> Answer {
    if yes { Answer::Enable } else { Answer::No { decline_file: same_path, never_ask: never } }
}

#[derive(Debug, PartialEq, Eq)]
pub enum EnableResult {
    Disable,
    Pending,
    Done,
}

pub fn enable_result(enabling: bool, outcome: TOutcome, stopped: bool, shutting_down: bool) -> EnableResult {
    if !enabling || shutting_down {
        return EnableResult::Done;
    }
    match outcome {
        TOutcome::Declined | TOutcome::Failed(TFail::Download(_)) => EnableResult::Disable,
        TOutcome::Cancelled if stopped => EnableResult::Disable,
        TOutcome::Cancelled => EnableResult::Pending,
        _ => EnableResult::Done,
    }
}

pub fn retry_cache_hit(loading: bool, running: bool, same_target: bool) -> bool {
    loading || running || !same_target
}

#[derive(Debug, PartialEq, Eq)]
pub enum FollowAction {
    Drop,
    Retry,
    Start,
}

pub fn follow_action(option_on: bool, took_over: bool, ready: bool) -> FollowAction {
    if !option_on || took_over { FollowAction::Drop } else if ready { FollowAction::Start } else { FollowAction::Retry }
}

pub fn select_cached(option_on: bool, file: FileState) -> bool {
    option_on && !file.took_over
}

#[cfg(test)]
mod tests {
    use super::*;
    use lanterna_core::speech::TranslationEngine::{Local, Online};

    #[test]
    fn a_partial_cache_resumes_only_with_the_option_on_and_local_playback() {
        let mut need = Need {
            selected_lang: Some("en".into()), selected_is_text: true,
            other_langs: vec![], target: "it".into(), available: true,
        };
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
    fn explicit_opt_in_waits_for_the_gpu_and_offers_online_setup_when_needed() {
        assert_eq!(enable_action(Local, None, false), EnableAction::Wait);
        assert_eq!(enable_action(Local, Some(Gpu::Integrated), true), EnableAction::Setup);
        assert_eq!(enable_action(Local, Some(Gpu::None), false), EnableAction::Setup);
        assert_eq!(enable_action(Local, Some(Gpu::Discrete), false), EnableAction::Start);
        assert_eq!(enable_action(Online, None, false), EnableAction::Setup);
        assert_eq!(enable_action(Online, None, true), EnableAction::Start);
    }

    #[test]
    fn only_refusal_undoes_an_opt_in() {
        use EnableResult::*;
        for outcome in [TOutcome::Declined, TOutcome::Failed(TFail::Download(crate::speech::Fail::Disk))] {
            assert_eq!(enable_result(true, outcome, false, false), Disable);
            assert_eq!(enable_result(false, outcome, false, false), Done);
        }
        assert_eq!(enable_result(true, TOutcome::Cancelled, true, false), Disable);
        assert_eq!(enable_result(true, TOutcome::Cancelled, false, false), Pending);
        assert_eq!(enable_result(true, TOutcome::Cancelled, false, true), Done);
        for outcome in [TOutcome::Complete, TOutcome::UpTo, TOutcome::Failed(TFail::Engine)] {
            assert_eq!(enable_result(true, outcome, false, false), Done);
        }
    }

    #[test]
    fn picks_after_start_and_all_stops_take_over() {
        let file = FileState::default();
        assert!(!takes_over(file, false, false, false));
        assert!(takes_over(file, true, false, false));
        assert!(takes_over(FileState { started: true, ..file }, false, false, false));
        assert!(takes_over(file, false, true, false));
        assert!(takes_over(file, false, false, true));
    }

    #[test]
    fn global_answers_survive_file_changes() {
        assert_eq!(answer(true, true, false), Answer::Enable);
        assert_eq!(answer(false, true, false), Answer::No { decline_file: false, never_ask: true });
        assert_eq!(answer(false, false, true), Answer::No { decline_file: true, never_ask: false });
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
        let local = Some("C:/film.mkv");
        let remote = Some("https://example.org/film.mkv");
        assert!(available(true, false, local, local));
        assert!(!available(true, true, local, local));
        assert!(!available(false, false, local, local));
        assert!(!available(true, false, remote, remote));
        assert!(!available(true, false, local, None));
    }

    #[test]
    fn cached_track_respects_the_option_and_manual_choice() {
        let file = FileState::default();
        assert!(select_cached(true, file));
        assert!(!select_cached(false, file));
        assert!(!select_cached(true, FileState { took_over: true, ..file }));
    }

    #[test]
    fn only_a_known_tag_names_a_language() {
        for tag in [None, Some(""), Some(" \t"), Some("und"), Some(" mis "), Some("MUL"), Some("zxx")] {
            assert_eq!(known_language(tag), None, "{tag:?}");
        }
        assert_eq!(known_language(Some(" eng ")), Some("eng"));
    }

    #[test]
    fn translation_needs_a_foreign_text_track_and_no_target_track() {
        let mut need = Need {
            selected_lang: Some("eng".into()),
            selected_is_text: true,
            other_langs: vec![None, Some("und".into())],
            target: "en".into(),
            available: true,
        };
        assert!(!needs_translation(&need));
        need.target = "it".into();
        assert!(needs_translation(&need));
        need.other_langs.push(Some(" ita ".into()));
        assert!(!needs_translation(&need));
        need.other_langs.pop();
        assert!(!needs_translation(&Need { selected_is_text: false, ..need.clone() }));
        assert!(!needs_translation(&Need { available: false, ..need.clone() }));
        assert!(!needs_translation(&Need { selected_lang: Some("mis".into()), ..need }));
    }

    fn inputs() -> Inputs {
        Inputs {
            needed: true,
            option_on: false,
            never_ask: false,
            engine_ready: false,
            dialog_open: false,
            running: false,
            file: FileState::default(),
        }
    }

    #[test]
    fn asks_once_when_the_option_is_off_and_the_dialog_can_open() {
        let i = inputs();
        assert_eq!(decide(&i), AutoAction::Ask);
        for blocked in [
            Inputs { never_ask: true, ..i },
            Inputs { dialog_open: true, ..i },
            Inputs { file: FileState { asked: true, ..i.file }, ..i },
            Inputs { file: FileState { declined: true, ..i.file }, ..i },
        ] {
            assert_eq!(decide(&blocked), AutoAction::Nothing);
        }
    }

    #[test]
    fn the_option_starts_one_ready_run_without_asking() {
        let mut i = Inputs { option_on: true, ..inputs() };
        assert_eq!(decide(&i), AutoAction::Nothing);
        i.engine_ready = true;
        assert_eq!(decide(&i), AutoAction::Start);
        assert_eq!(decide(&Inputs { file: FileState { started: true, ..i.file }, ..i }), AutoAction::Nothing);
    }

    #[test]
    fn neither_action_runs_when_unneeded_taken_over_or_already_running() {
        for option_on in [false, true] {
            let i = Inputs { option_on, engine_ready: true, ..inputs() };
            for blocked in [
                Inputs { needed: false, ..i },
                Inputs { file: FileState { took_over: true, ..i.file }, ..i },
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
        for position in [1.0 - GAP_EPS - 0.001, 3.0 + GAP_EPS + 0.001] {
            assert!(!position_covered(&covered, position), "{position}");
        }
        assert!(!position_covered(&[], 0.0));
    }

    #[test]
    fn local_needs_a_discrete_gpu_and_online_needs_an_accepted_service() {
        for gpu in [None, Some(Gpu::None), Some(Gpu::Integrated)] {
            assert!(!engine_ready(Local, gpu, false, true, true));
        }
        assert!(!engine_ready(Local, Some(Gpu::Discrete), true, true, true));
        assert!(engine_ready(Local, Some(Gpu::Discrete), false, false, false));
        assert!(!engine_ready(Online, None, false, true, false));
        assert!(!engine_ready(Online, None, false, false, true));
        assert!(engine_ready(Online, None, true, true, true));
    }
}
