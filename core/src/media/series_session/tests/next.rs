//! The next-episode countdown and what the end of a file means.

use super::*;
use crate::library::playlist::Repeat;
use crate::media::chapters::ChapterKind;

fn button(remaining_ms: u64, now_ms: u64, running: bool, appeared: bool) -> Fx {
    Effect::Next(Some(NextButton {
        remaining_ms,
        now_ms,
        running,
        episode: FOLLOWING.into(),
        appeared,
    }))
}

#[test]
fn the_countdown_shows_at_the_credits_and_asks_for_the_next_file_exactly_once() {
    let mut r = Rig::episode();
    r.at(31.0);
    r.beat();
    assert_eq!(r.take(), [button(10_000, r.f.now_ms, true, true)]);
    r.beat();
    assert_eq!(r.take(), [button(9_750, r.f.now_ms, true, false)]);
    let n = r.beats_until(60, |e| matches!(e, Effect::PlayNext { .. }));
    assert_eq!(n, 39);
    let all = r.take();
    assert_eq!(
        all[all.len() - 2..],
        [
            Effect::Next(None),
            Effect::PlayNext {
                load: LOAD,
                at_end: false
            }
        ]
    );
    r.beats(40);
    assert!(plays(&r.take()).is_empty());
    // The end of this file does not ask again.
    r.at(40.0);
    r.f.eof_reached = true;
    let (end, out) = r.file_ended(Some(FOLLOWING));
    assert_eq!(end, FileEnd::Continue);
    assert!(out.is_empty());
}

#[test]
fn a_pause_holds_the_countdown() {
    let mut r = Rig::episode();
    r.at(31.0);
    r.beats(3);
    r.take();
    r.f.paused = true;
    r.state_changed();
    r.beats(80);
    let out = r.take();
    assert!(plays(&out).is_empty());
    let last = last_next(&out).unwrap().unwrap();
    assert!(!last.running);
    assert_eq!(last.remaining_ms, 9_500);
    r.f.paused = false;
    r.state_changed();
    r.beat();
    assert!(last_next(&r.take()).unwrap().unwrap().running);
}

#[test]
fn a_panel_hides_the_button_and_holds_the_countdown() {
    let mut r = Rig::episode();
    r.at(31.0);
    r.beats(2);
    r.take();
    r.f.overlay_open = true;
    assert_eq!(r.s.prompts_covered(&r.f), [Effect::Next(None)]);
    r.beats(80);
    assert!(r.take().is_empty());
    r.f.overlay_open = false;
    r.beat();
    assert_eq!(r.take(), [button(9_500, r.f.now_ms, true, true)]);
}

#[test]
fn escape_cancels_and_offers_the_skip_again() {
    let mut r = Rig::episode();
    r.at(31.0);
    r.beat();
    r.take();
    let out = r.s.next_cancel(&r.f);
    assert_eq!(
        out,
        [
            Effect::Next(None),
            skip_fx(SkipShown::Offer(ChapterKind::Credits), None, true),
            Effect::Notice(Notice::NextCancelled)
        ]
    );
    r.beats(60);
    assert!(plays(&r.take()).is_empty());
}

#[test]
fn after_a_cancel_the_end_of_the_file_stops() {
    let mut r = Rig::episode();
    r.at(31.0);
    r.beat();
    r.s.next_cancel(&r.f);
    r.take();
    r.at(40.0);
    r.f.eof_reached = true;
    let (end, out) = r.file_ended(Some(FOLLOWING));
    assert_eq!(end, FileEnd::Stop);
    assert!(out.is_empty());
}

#[test]
fn the_button_plays_the_next_episode_now_when_it_is_still_due() {
    let mut r = Rig::episode();
    r.at(31.0);
    r.beat();
    r.take();
    let out = r.s.next_play_now(Some(FOLLOWING.into()), &r.f);
    assert_eq!(
        out,
        [
            Effect::Next(None),
            Effect::PlayNext {
                load: LOAD,
                at_end: false
            }
        ]
    );
    // It was asked for: the end of the file does not ask again.
    r.at(40.0);
    r.f.eof_reached = true;
    assert_eq!(r.file_ended(Some(FOLLOWING)).0, FileEnd::Continue);
}

#[test]
fn play_now_is_checked_again_and_a_stale_press_starts_nothing() {
    // Nothing counts down yet.
    let mut r = Rig::episode();
    r.at(5.0);
    r.beat();
    r.take();
    assert!(plays(&r.s.next_play_now(Some(FOLLOWING.into()), &r.f)).is_empty());
    // The following episode is gone.
    r.at(31.0);
    r.beat();
    r.take();
    let out = r.s.next_play_now(None, &r.f);
    assert!(plays(&out).is_empty());
    assert_eq!(out, [Effect::Next(None)]);
    // The setting was switched off.
    let mut r = Rig::episode();
    r.at(31.0);
    r.beat();
    r.f.auto_next = false;
    assert!(plays(&r.s.next_play_now(Some(FOLLOWING.into()), &r.f)).is_empty());
    // A panel covers the button.
    let mut r = Rig::episode();
    r.at(31.0);
    r.beat();
    r.f.overlay_open = true;
    assert!(plays(&r.s.next_play_now(Some(FOLLOWING.into()), &r.f)).is_empty());
}

#[test]
fn a_playlist_change_while_the_button_shows_follows_it() {
    let mut r = Rig::episode();
    r.at(31.0);
    r.beat();
    r.take();
    // Another following episode: the label changes.
    let out = r.s.playlist_changed(Some("S01E05".into()), &r.f);
    let Some(Some(next)) = last_next(&out) else {
        panic!("{out:?}")
    };
    assert_eq!(next.episode, "S01E05");
    assert!(!next.appeared);
    // No following episode: the button goes and the credits can be skipped.
    let out = r.s.playlist_changed(None, &r.f);
    assert_eq!(
        out,
        [
            Effect::Next(None),
            skip_fx(SkipShown::Offer(ChapterKind::Credits), None, true)
        ]
    );
    r.beats(60);
    assert!(plays(&r.take()).is_empty());
}

#[test]
fn a_setting_that_forbids_the_countdown_removes_the_button() {
    for change in 0..2 {
        let mut r = Rig::episode();
        r.at(31.0);
        r.beat();
        r.take();
        match change {
            0 => r.f.ab_loop = true,
            _ => r.f.repeat = Repeat::File,
        }
        let out = r.s.settings_changed(&r.f);
        assert!(out.contains(&Effect::Next(None)), "{out:?}");
        r.beats(60);
        assert!(plays(&r.take()).is_empty());
    }
}

#[test]
fn in_picture_in_picture_no_button_shows_and_the_next_episode_starts_at_the_end() {
    let mut r = Rig::episode();
    r.f.pip = true;
    r.at(31.0);
    r.beats(60);
    assert!(r.take().is_empty());
    r.at(40.0);
    r.f.eof_reached = true;
    let (end, out) = r.file_ended(Some(FOLLOWING));
    assert_eq!(end, FileEnd::Advanced);
    assert_eq!(
        out,
        [Effect::PlayNext {
            load: LOAD,
            at_end: true
        }]
    );
    // Once only.
    assert_eq!(r.file_ended(Some(FOLLOWING)).0, FileEnd::Continue);
}

#[test]
fn in_picture_in_picture_nothing_starts_without_a_following_episode_or_with_the_setting_off() {
    let mut r = Rig::episode();
    r.f.pip = true;
    r.f.eof_reached = true;
    assert_eq!(r.file_ended(None).0, FileEnd::Continue);
    r.f.auto_next = false;
    assert_eq!(r.file_ended(Some(FOLLOWING)).0, FileEnd::Continue);
    // A cancelled countdown stays cancelled there too.
    let mut r = Rig::episode();
    r.at(31.0);
    r.beat();
    r.s.next_cancel(&r.f);
    r.f.pip = true;
    r.f.eof_reached = true;
    assert_eq!(r.file_ended(Some(FOLLOWING)).0, FileEnd::Stop);
}

#[test]
fn entering_picture_in_picture_during_the_countdown_hides_it_and_leaving_shows_it_again() {
    let mut r = Rig::episode();
    r.at(31.0);
    r.beats(2);
    r.take();
    r.f.pip = true;
    r.beat();
    assert_eq!(r.take(), [Effect::Next(None)]);
    r.f.pip = false;
    r.beat();
    assert!(last_next(&r.take()).unwrap().is_some());
}

#[test]
fn the_end_of_a_file_whose_countdown_was_showing_starts_the_next_one() {
    let mut r = Rig::episode();
    r.at(39.9);
    r.beat();
    r.take();
    r.f.eof_reached = true;
    let (end, out) = r.file_ended(Some(FOLLOWING));
    assert_eq!(end, FileEnd::Advanced);
    assert_eq!(
        out,
        [
            Effect::Next(None),
            Effect::PlayNext {
                load: LOAD,
                at_end: true
            }
        ]
    );
}

#[test]
fn the_end_of_a_file_with_no_countdown_and_no_selection_goes_nowhere() {
    let mut r = Rig::episode();
    r.at(20.0);
    r.f.eof_reached = true;
    let (end, out) = r.file_ended(Some(FOLLOWING));
    assert_eq!(end, FileEnd::Continue);
    assert!(out.is_empty());
}

#[test]
fn the_end_while_another_file_loads_decides_nothing() {
    let mut r = Rig::episode();
    r.s.set_sleep(SleepSetting::EndOfFile, &r.f);
    r.f.selection = true;
    r.f.loading = true;
    r.f.eof_reached = true;
    let (end, out) = r.file_ended(Some(FOLLOWING));
    assert_eq!(end, FileEnd::Continue);
    assert!(out.is_empty());
    // The timer still waits for the end of the file that plays.
    assert_eq!(r.s.sleep_setting(), SleepSetting::EndOfFile);
}

#[test]
fn a_panel_open_at_the_end_keeps_the_file_there_and_withdraws_the_countdown() {
    let mut r = Rig::episode();
    r.at(35.0);
    r.beat();
    r.take();
    r.f.overlay_open = true;
    r.f.eof_reached = true;
    let (end, out) = r.file_ended(Some(FOLLOWING));
    assert_eq!(end, FileEnd::Stop);
    assert_eq!(out, [Effect::Next(None)]);
    // The next file of a selection starts all the same.
    let mut r = Rig::episode();
    r.f.selection = true;
    r.f.overlay_open = true;
    r.f.eof_reached = true;
    assert_eq!(r.file_ended(Some(FOLLOWING)).0, FileEnd::Advanced);
}

#[test]
fn files_chosen_together_go_on_once_per_file_and_stay_after_the_last() {
    let mut r = Rig::plain();
    r.f.selection = true;
    r.f.eof_reached = true;
    let (end, out) = r.file_ended(None);
    assert_eq!(end, FileEnd::Advanced);
    assert_eq!(
        out,
        [Effect::PlayNext {
            load: LOAD,
            at_end: true
        }]
    );
    assert_eq!(r.file_ended(None).0, FileEnd::Continue);
    let mut r = Rig::plain();
    r.f.selection = true;
    r.f.is_last = true;
    r.f.eof_reached = true;
    assert_eq!(r.file_ended(None).0, FileEnd::Continue);
}

#[test]
fn a_selection_stays_at_the_end_after_a_cancelled_countdown() {
    let mut r = Rig::episode();
    r.f.selection = true;
    r.at(31.0);
    r.beat();
    r.s.next_cancel(&r.f);
    r.f.eof_reached = true;
    assert_eq!(r.file_ended(Some(FOLLOWING)).0, FileEnd::Stop);
}

#[test]
fn repeat_folder_starts_again_at_the_last_file_when_a_step_reaches_a_file() {
    let mut r = Rig::plain();
    r.f.repeat = Repeat::Folder;
    r.f.is_last = true;
    r.f.eof_reached = true;
    assert_eq!(r.file_ended(None).0, FileEnd::Advanced);
    let mut r = Rig::plain();
    r.f.repeat = Repeat::Folder;
    r.f.can_step = false;
    r.f.eof_reached = true;
    assert_eq!(r.file_ended(None).0, FileEnd::Continue);
}

#[test]
fn repeat_file_wins_over_a_selection_and_over_the_countdown() {
    let mut r = Rig::plain();
    r.f.selection = true;
    r.f.repeat = Repeat::File;
    r.f.eof_reached = true;
    assert_eq!(r.file_ended(None).0, FileEnd::Continue);
    assert!(!r.s.tv_ended(&r.f));
    let mut r = Rig::episode();
    r.f.repeat = Repeat::File;
    r.at(31.0);
    r.beats(60);
    assert!(r.take().iter().all(|e| !matches!(e, Effect::Next(_))));
}

#[test]
fn an_ab_loop_keeps_the_countdown_from_showing() {
    let mut r = Rig::episode();
    r.f.ab_loop = true;
    r.at(31.0);
    r.beats(60);
    assert!(r.take().iter().all(|e| !matches!(e, Effect::Next(_))));
    r.f.eof_reached = true;
    assert_eq!(r.file_ended(Some(FOLLOWING)).0, FileEnd::Continue);
}

#[test]
fn no_countdown_for_the_last_file_or_without_the_setting() {
    let mut r = Rig::episode();
    r.s.playlist_changed(None, &r.f);
    r.at(31.0);
    r.beats(60);
    assert!(r.take().iter().all(|e| !matches!(e, Effect::Next(_))));
    let mut r = Rig::episode();
    r.f.auto_next = false;
    r.at(31.0);
    r.beats(60);
    assert!(r.take().iter().all(|e| !matches!(e, Effect::Next(_))));
}

#[test]
fn the_sleep_timer_for_the_end_of_the_file_stops_the_countdown_and_the_playlist() {
    let mut r = Rig::episode();
    r.s.set_sleep(SleepSetting::EndOfFile, &r.f);
    r.take();
    r.at(31.0);
    r.beats(20);
    assert!(r.take().iter().all(|e| !matches!(e, Effect::Next(_))));
    r.f.selection = true;
    r.f.eof_reached = true;
    let (end, out) = r.file_ended(Some(FOLLOWING));
    assert_eq!(end, FileEnd::Stop);
    assert_eq!(
        out,
        [
            Effect::Pause,
            Effect::FadeGain(1.0),
            Effect::Notice(Notice::SleepPaused)
        ]
    );
    assert_eq!(r.s.sleep_setting(), SleepSetting::Off);
}

#[test]
fn the_sleep_timer_for_the_end_of_the_playlist_plays_through_up_to_the_last_file() {
    let mut r = Rig::plain();
    r.s.set_sleep(SleepSetting::EndOfPlaylist, &r.f);
    r.f.eof_reached = true;
    let (end, out) = r.file_ended(None);
    assert_eq!(end, FileEnd::Advanced);
    assert_eq!(plays(&out), [(LOAD, true)]);
    assert_eq!(r.s.sleep_setting(), SleepSetting::EndOfPlaylist);
    r.f.is_last = true;
    let mut r2 = Rig::plain();
    r2.s.set_sleep(SleepSetting::EndOfPlaylist, &r.f);
    r2.f.is_last = true;
    r2.f.eof_reached = true;
    let (end, out) = r2.file_ended(None);
    assert_eq!(end, FileEnd::Stop);
    assert_eq!(out, [Effect::Pause, Effect::Notice(Notice::SleepPaused)]);
}
