use super::SkipShown;
use super::next::{FileEnd, PipEnd, PromptKeyAction, decide_file_end, decide_next_prompt_key};
use super::skip::{end_skip_yields_to_next, skip_prompt, undo_yields_to_next};
use super::sleep::{
    LADDER, PowerAnswer, next_setting, power_goes_ahead, read_power_answer, run_power, setting_text,
};
use crate::dialogs::confirm::PowerChoice;
use crate::i18n::{self, Key};
use crate::input::{Key as K, Mods};
use crate::platform::power::{Power, fake::RecordingPower};
use lanterna_core::media::chapters::{ChapterKind, SkipSegment};
use lanterna_core::media::sleep::{SleepAction, SleepSetting};

#[test]
fn the_sleep_key_walks_the_ladder_and_comes_back_to_off() {
    let mut setting = SleepSetting::Off;
    let mut seen = Vec::new();
    for _ in 0..LADDER.len() {
        setting = next_setting(setting);
        seen.push(setting);
    }
    assert_eq!(seen.last(), Some(&SleepSetting::Off));
    assert_eq!(seen[0], SleepSetting::Minutes(15));
    assert!(seen.contains(&SleepSetting::EndOfFile));
    assert!(seen.contains(&SleepSetting::EndOfPlaylist));
}

#[test]
fn a_minutes_value_that_is_not_on_the_ladder_restarts_it() {
    assert_eq!(
        next_setting(SleepSetting::Minutes(7)),
        SleepSetting::Minutes(15)
    );
}

#[test]
fn only_the_button_or_an_unanswered_deadline_goes_ahead() {
    assert_eq!(read_power_answer(PowerChoice::Now, false), PowerAnswer::Now);
    assert_eq!(
        read_power_answer(PowerChoice::Cancel, false),
        PowerAnswer::Cancelled
    );
    assert_eq!(
        read_power_answer(PowerChoice::Closed, false),
        PowerAnswer::Cancelled,
        "Esc"
    );
    assert_eq!(
        read_power_answer(PowerChoice::Closed, true),
        PowerAnswer::Expired
    );
    assert_eq!(
        read_power_answer(PowerChoice::Cancel, true),
        PowerAnswer::Cancelled,
        "a Cancel that arrives with the deadline still cancels"
    );
    assert!(power_goes_ahead(PowerAnswer::Now, false));
    assert!(power_goes_ahead(PowerAnswer::Expired, true));
    assert!(!power_goes_ahead(PowerAnswer::Expired, false));
    assert!(!power_goes_ahead(PowerAnswer::Cancelled, true));
}

#[test]
fn only_suspend_and_shutdown_call_the_system() {
    let power = RecordingPower::default();
    for action in SleepAction::ALL {
        let result = std::rc::Rc::new(std::cell::Cell::new(false));
        let seen = std::rc::Rc::clone(&result);
        run_power(&power, action, Box::new(move |r| seen.set(r.is_ok())));
        assert!(result.get());
    }
    assert_eq!(*power.calls.borrow(), ["suspend", "shutdown"]);
}

#[test]
fn an_action_the_system_cannot_do_is_not_offered() {
    let none: &dyn Power = &RecordingPower::default();
    assert!(none.can(SleepAction::Pause) && none.can(SleepAction::Close));
    assert!(!none.can(SleepAction::Suspend) && !none.can(SleepAction::Shutdown));
    let both = RecordingPower {
        suspend_ok: true,
        shutdown_ok: true,
        ..Default::default()
    };
    let both: &dyn Power = &both;
    assert!(both.can(SleepAction::Suspend) && both.can(SleepAction::Shutdown));
}

#[test]
fn logind_answers_that_allow_an_action() {
    use crate::platform::power::allows;
    assert!(allows("yes"));
    assert!(allows("challenge"));
    assert!(!allows("no"));
    assert!(!allows("na"));
    assert!(!allows(""));
}

#[test]
fn the_message_of_a_minutes_timer_shows_what_is_left() {
    let text = setting_text(SleepSetting::Minutes(30), Some(12));
    assert!(text.contains("12"), "{text}");
    assert!(!text.contains("30"), "{text}");
}

#[test]
fn the_prompt_key_accepts_only_fresh_unmodified_presses() {
    let plain = Mods::default();
    let alt = Mods { alt: true, ..plain };
    let ctrl = Mods {
        ctrl: true,
        ..plain
    };
    let shift = Mods {
        shift: true,
        ..plain
    };
    let key = decide_next_prompt_key;
    assert_eq!(
        key(K::Escape, plain, false, false, true),
        Some(PromptKeyAction::Cancel)
    );
    // Esc cancels even while another control holds focus.
    assert_eq!(
        key(K::Escape, plain, false, true, true),
        Some(PromptKeyAction::Cancel)
    );
    // Repeated or modified Esc does not cancel.
    assert_eq!(key(K::Escape, plain, true, false, true), None);
    assert_eq!(key(K::Escape, ctrl, false, false, true), None);
    assert_eq!(key(K::Escape, alt, false, false, true), None);
    // Enter plays only when fresh, unmodified and unfocused.
    assert_eq!(
        key(K::Enter, plain, false, false, true),
        Some(PromptKeyAction::PlayNow)
    );
    assert_eq!(key(K::Enter, alt, false, false, true), None);
    assert_eq!(key(K::Enter, shift, false, false, true), None);
    assert_eq!(key(K::Enter, plain, true, false, true), None);
    assert_eq!(key(K::Enter, plain, false, true, true), None);
    assert_eq!(key(K::Escape, plain, false, false, false), None);
    assert_eq!(key(K::Char('x'), plain, false, false, true), None);
}

#[test]
fn a_cancelled_countdown_stops_even_with_end_of_playlist_sleep_timer() {
    assert_eq!(
        decide_file_end(false, false, false, true, true, false, PipEnd::default()),
        FileEnd::Stop
    );
    assert_eq!(
        decide_file_end(false, true, true, false, true, false, PipEnd::default()),
        FileEnd::Stop
    );
    assert_eq!(
        decide_file_end(false, false, false, false, true, false, PipEnd::default()),
        FileEnd::Advanced
    );
    assert_eq!(
        decide_file_end(false, false, true, false, false, false, PipEnd::default()),
        FileEnd::Advanced
    );
    assert_eq!(
        decide_file_end(false, false, false, false, false, false, PipEnd::default()),
        FileEnd::Continue
    );
    // The last file has nothing to play through to.
    assert_eq!(
        decide_file_end(false, false, false, false, true, true, PipEnd::default()),
        FileEnd::Continue
    );
    assert_eq!(
        decide_file_end(true, false, true, false, true, false, PipEnd::default()),
        FileEnd::Stop
    );
}

#[test]
fn the_skip_button_keeps_its_action_and_message() {
    let intro = ChapterKind::Intro;
    let offer = skip_prompt(SkipShown::Offer(intro), Some("Skipping in 3 s".into())).unwrap();
    assert_eq!(offer.label, i18n::text(Key::SkipIntro));
    assert_eq!(offer.message.as_deref(), Some("Skipping in 3 s"));
    assert!(!offer.end);
    let undo = skip_prompt(
        SkipShown::Undo(intro),
        Some(i18n::text(Key::SkippedIntro).into()),
    )
    .unwrap();
    assert_eq!(undo.label, i18n::text(Key::SkipUndo));
    assert_eq!(undo.message.as_deref(), Some(i18n::text(Key::SkippedIntro)));
    assert!(skip_prompt(SkipShown::Hidden, None).is_none());
    assert!(
        skip_prompt(SkipShown::Offer(ChapterKind::Credits), None)
            .unwrap()
            .end
    );
}

#[test]
fn an_end_skip_yields_to_eligible_autoplay_before_the_countdown_shows() {
    let segment = |kind, start, end| SkipSegment { kind, start, end };
    let credits = segment(ChapterKind::Credits, 1300.0, 1400.0);
    let preview = segment(ChapterKind::Preview, 1350.0, 1400.0);
    let intro = segment(ChapterKind::Intro, 60.0, 150.0);
    let early_credits = segment(ChapterKind::Credits, 90.0, 180.0);
    // Eligible autoplay suppresses credits and preview in the second half even before it shows.
    assert!(end_skip_yields_to_next(credits, 1400.0, false, true));
    assert!(end_skip_yields_to_next(preview, 1400.0, false, true));
    assert!(end_skip_yields_to_next(credits, 1400.0, true, true));
    // Cancelling or disabling autoplay lets the end skip appear.
    assert!(!end_skip_yields_to_next(credits, 1400.0, false, false));
    assert!(!end_skip_yields_to_next(preview, 1400.0, false, false));
    // Start skips and first-half credits songs do not yield before Next is shown.
    assert!(!end_skip_yields_to_next(intro, 1400.0, true, true));
    assert!(!end_skip_yields_to_next(early_credits, 1400.0, false, true));
    assert!(undo_yields_to_next(ChapterKind::Credits, true));
    assert!(!undo_yields_to_next(ChapterKind::Intro, true));
}

#[test]
fn the_intro_is_looked_up_once_the_file_can_be_fingerprinted() {
    use super::intro::lookup_due;
    use std::path::Path;
    let file = Path::new("a.mkv");
    // Opened before its audio track was known: nothing looked up, then the track arrives.
    assert!(!lookup_due(None, None));
    assert!(lookup_due(Some(file), None));
    // Already looked up (also after a manual audio track change): no second lookup.
    assert!(!lookup_due(Some(file), Some(file)));
    // A replacement can publish a pathless state before the next load supplies its path.
    assert!(!lookup_due(None, Some(file)));
    // Another file (N / P) is due again.
    assert!(lookup_due(Some(Path::new("b.mkv")), Some(file)));
}

#[test]
fn a_failed_forget_recovers_the_saved_mark_and_preserves_a_known_mark_if_reading_fails() {
    use super::intro::IntroState;
    use lanterna_core::media::intro::IntroMark;

    let mark = |id: &str| -> IntroMark {
        let numbers = vec!["1"; 100].join(", ");
        toml::from_str(&format!(
            "version = 2\nid = \"{id}\"\nseconds = 5.0\nepisode_seconds = 60.0\naudio_index = 0\nhashes = [{numbers}]\ntimes = [{numbers}]\n"
        ))
        .unwrap()
    };
    let mut intro = IntroState::default();
    let old = mark("0000000000000001");
    let new = mark("0000000000000002");
    assert!(intro.restore_saved_mark(Some(old)));
    assert!(intro.restore_saved_mark(Some(new.clone())));
    assert!(!intro.restore_saved_mark(None));
    assert!(!intro.restore_saved_mark(Some(new)));
}

#[test]
fn the_folder_scan_owns_lookup_until_it_is_replaced_or_the_source_changes() {
    use super::intro::IntroState;
    use std::sync::atomic::Ordering;

    let mut intro = IntroState::default();
    intro.set_folder(Some("show".into()));
    let lookup = intro.start_lookup();
    let old = intro.start_scan();
    assert!(lookup.load(Ordering::SeqCst));
    assert!(intro.defer_lookup());
    intro.set_folder(Some("show".into()));
    assert!(intro.accepts_scan(&old));
    assert!(!old.load(Ordering::SeqCst));

    let new = intro.start_scan();
    assert!(old.load(Ordering::SeqCst));
    assert!(!intro.accepts_scan(&old));
    assert!(intro.accepts_scan(&new));
    intro.set_folder(Some("other show".into()));
    assert!(new.load(Ordering::SeqCst));
    assert!(!intro.defer_lookup());

    let lookup = intro.start_lookup();
    intro.set_folder(None);
    assert!(lookup.load(Ordering::SeqCst));
    let scan = intro.start_scan();
    intro.set_folder(Some("next show".into()));
    assert!(scan.load(Ordering::SeqCst));
    let scan = intro.start_scan();
    intro.set_folder(None);
    assert!(scan.load(Ordering::SeqCst));
    assert!(!intro.accepts_scan(&scan));
}

#[test]
fn intro_results_are_scoped_to_the_episode_identity_and_mark() {
    use super::intro::IntroState;
    use lanterna_core::media::intro::{EpisodeIdentity, Found};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("episode.mkv");
    std::fs::write(&path, b"episode").unwrap();
    let old = EpisodeIdentity::read(&path).unwrap();
    let found = Found {
        start: 5.0,
        end: 15.0,
        votes: 100,
        partial: false,
    };
    let mut intro = IntroState::default();
    intro.record_result(old.clone(), "mark-a", Some(found));
    assert_eq!(intro.result_for(old.clone(), "mark-a"), Some(Some(found)));
    assert_eq!(intro.result_for(old, "mark-b"), None);

    std::fs::write(&path, b"new episode").unwrap();
    let new = EpisodeIdentity::read(&path).unwrap();
    assert_eq!(intro.result_for(new.clone(), "mark-a"), None);
    intro.record_result(new.clone(), "mark-a", None);
    assert_eq!(intro.result_for(new, "mark-a"), Some(None));
}

#[test]
fn the_intro_uses_the_selected_internal_audio_tracks_index_and_language() {
    use lanterna_core::media::tracks::{Track, TrackKind};
    use lanterna_core::speech::source::selected_audio_stream;

    let track = |id, kind, lang: &str, external| Track {
        id,
        kind,
        title: None,
        lang: Some(lang.into()),
        codec: None,
        default: false,
        forced: false,
        external,
        albumart: false,
        image: false,
    };
    let tracks = [
        track(2, TrackKind::Video, "ita", false),
        track(1, TrackKind::Audio, "spa", false),
        track(2, TrackKind::Subtitle, "fra", false),
        track(2, TrackKind::Audio, "eng", false),
        track(3, TrackKind::Audio, "deu", true),
    ];
    let (index, selected) = selected_audio_stream(&tracks, Some(2)).unwrap();
    assert_eq!(index, 1);
    assert_eq!(selected.lang.as_deref(), Some("eng"));
    assert!(selected_audio_stream(&tracks, Some(3)).is_none());
}

#[test]
fn a_countdown_whose_dialog_never_answers_ends_a_second_after_the_deadline() {
    use super::sleep::countdown_is_stuck;
    assert!(!countdown_is_stuck(30_000, 30_000));
    assert!(!countdown_is_stuck(30_999, 30_000));
    assert!(countdown_is_stuck(31_000, 30_000));
}

#[test]
fn while_the_sleep_pause_lasts_no_prompt_tick_runs() {
    use super::{TickPlan, tick_plan};
    assert_eq!(tick_plan(true, true), TickPlan::Sleeping);
    assert_eq!(tick_plan(true, false), TickPlan::Sleeping);
    assert_eq!(tick_plan(false, true), TickPlan::Prompts);
    assert_eq!(tick_plan(false, false), TickPlan::Held);
}

#[test]
fn the_sleep_hold_lasts_from_the_firing_until_the_user_resumes() {
    use super::SleepHold::{None, Paused, Pausing};
    // The pause is not reported yet: held, even though the file still reads as playing.
    assert_eq!(Pausing(1000).advance(false, 1250), Pausing(1000));
    assert!(Pausing(1000).advance(false, 1250).is_held());
    // Reported: held for as long as it stays paused.
    assert_eq!(Pausing(1000).advance(true, 1500), Paused);
    assert_eq!(Paused.advance(true, 60_000), Paused);
    // The user resumes: nothing stays held.
    assert_eq!(Paused.advance(false, 61_000), None);
    // A file that was already paused and resumed before it was reported does not hold for ever.
    assert_eq!(Pausing(1000).advance(false, 3000), None);
    assert_eq!(None.advance(false, 0), None);
}

#[test]
fn the_end_of_the_file_does_not_advance_while_the_sleep_pause_is_held() {
    assert_eq!(
        decide_file_end(true, false, true, false, true, false, pip_end()),
        FileEnd::Stop
    );
}

#[test]
fn a_fade_gives_the_volume_back_when_casting_or_passthrough_starts_or_the_file_closes() {
    use super::sleep::fade_allowed;
    assert!(fade_allowed(false, false, true));
    assert!(!fade_allowed(true, false, true));
    assert!(!fade_allowed(false, true, true));
    assert!(!fade_allowed(false, false, false));
}

#[test]
fn a_volume_the_user_sets_during_the_fade_becomes_the_one_to_give_back() {
    use super::sleep::fade_step;
    let mut fade = super::Fade::default();
    assert_eq!(fade_step(&mut fade, 80.0, 0.5), 40.0);
    // The player reports what the fade asked for: the base stays.
    assert_eq!(fade_step(&mut fade, 40.0, 0.25), 20.0);
    assert_eq!(fade.base, Some(80.0));
    // A key, the wheel, a slider, the menu or MPRIS set 60: the next step fades from it.
    assert_eq!(fade_step(&mut fade, 60.0, 0.5), 30.0);
    assert_eq!(fade.base, Some(60.0));
}

#[test]
fn only_another_load_counts_as_the_user_being_awake() {
    use super::other_load;
    use std::time::{Duration, Instant};
    let a = Instant::now();
    let b = a + Duration::from_secs(1);
    assert!(!other_load(Some(a), a), "late event of the same load");
    assert!(other_load(Some(a), b));
    assert!(other_load(None, a));
}

fn pip_end() -> PipEnd {
    PipEnd {
        in_pip: true,
        autoplay_allowed: true,
        following_episode: true,
        has_trigger: true,
        started: false,
    }
}

#[test]
fn in_picture_in_picture_the_next_episode_starts_at_the_end_of_an_eligible_file() {
    assert_eq!(
        decide_file_end(false, false, false, false, false, false, pip_end()),
        FileEnd::Advanced
    );
    // The same file in the normal window: the usual rules.
    let window = PipEnd {
        in_pip: false,
        ..pip_end()
    };
    assert_eq!(
        decide_file_end(false, false, false, false, false, false, window),
        FileEnd::Continue
    );
}

#[test]
fn in_picture_in_picture_a_cancelled_countdown_still_stops() {
    assert_eq!(
        decide_file_end(false, false, false, true, false, false, pip_end()),
        FileEnd::Stop
    );
}

#[test]
fn in_picture_in_picture_nothing_starts_when_the_setting_the_episode_or_the_trigger_forbid_it() {
    for pip in [
        PipEnd {
            autoplay_allowed: false,
            ..pip_end()
        },
        PipEnd {
            following_episode: false,
            ..pip_end()
        },
        PipEnd {
            has_trigger: false,
            ..pip_end()
        },
        PipEnd {
            started: true,
            ..pip_end()
        },
    ] {
        assert_eq!(
            decide_file_end(false, false, false, false, false, true, pip),
            FileEnd::Continue
        );
    }
}

#[test]
fn in_picture_in_picture_a_timer_that_fired_or_holds_the_end_wins() {
    assert_eq!(
        decide_file_end(true, false, false, false, false, false, pip_end()),
        FileEnd::Stop
    );
    // An open panel still holds the end, as in the window.
    assert_eq!(
        decide_file_end(false, true, false, false, false, false, pip_end()),
        FileEnd::Stop
    );
}

#[test]
fn the_preview_switch_keeps_the_countdown_and_a_manual_reopen_does_not() {
    use super::{follow_preview, other_load};
    use std::time::{Duration, Instant};
    let original = Instant::now();
    let preview = original + Duration::from_secs(2);
    // The preview takes the original's place under the same session: the countdown follows it.
    let followed = follow_preview(Some(original), Some(original), preview);
    assert_eq!(followed, Some(preview));
    assert!(!other_load(followed, preview));
    // A countdown decided for some other load is left alone.
    assert_eq!(follow_preview(None, Some(original), preview), None);
    // The user reopening the file by hand is a new load that is not the one the countdown knows.
    let reopened = preview + Duration::from_secs(5);
    assert!(other_load(followed, reopened));
}
