use super::SkipShown;
use super::next::{FileEnd, PromptKeyAction, decide_file_end, decide_next_prompt_key};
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
        run_power(&power, action).unwrap();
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
        decide_file_end(false, false, false, true, true, false),
        FileEnd::Stop
    );
    assert_eq!(
        decide_file_end(false, true, true, false, true, false),
        FileEnd::Stop
    );
    assert_eq!(
        decide_file_end(false, false, false, false, true, false),
        FileEnd::Advanced
    );
    assert_eq!(
        decide_file_end(false, false, true, false, false, false),
        FileEnd::Advanced
    );
    assert_eq!(
        decide_file_end(false, false, false, false, false, false),
        FileEnd::Continue
    );
    // The last file has nothing to play through to.
    assert_eq!(
        decide_file_end(false, false, false, false, true, true),
        FileEnd::Continue
    );
    assert_eq!(
        decide_file_end(true, false, true, false, true, false),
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
fn a_countdown_whose_dialog_never_answers_ends_a_second_after_the_deadline() {
    use super::sleep::countdown_is_stuck;
    assert!(!countdown_is_stuck(30_000, 30_000));
    assert!(!countdown_is_stuck(30_999, 30_000));
    assert!(countdown_is_stuck(31_000, 30_000));
}

#[test]
fn the_beat_where_the_sleep_timer_fires_runs_no_prompt_tick() {
    use super::{TickPlan, tick_plan};
    assert_eq!(tick_plan(true, true), TickPlan::Sleeping);
    assert_eq!(tick_plan(true, false), TickPlan::Sleeping);
    assert_eq!(tick_plan(false, true), TickPlan::Prompts);
    assert_eq!(tick_plan(false, false), TickPlan::Held);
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
