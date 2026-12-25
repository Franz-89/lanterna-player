//! An end of file that waits for the answer to a question.

use super::*;

/// A selection whose file ended, paused at its end, under a question.
fn held() -> Rig {
    let mut r = Rig::plain();
    r.f.selection = true;
    r.f.question_open = true;
    r.f.paused = true;
    r.f.eof_reached = true;
    r.at(40.0);
    let (end, out) = r.file_ended(None);
    assert_eq!(end, FileEnd::Wait);
    assert!(out.is_empty());
    r
}

#[test]
fn the_next_file_waits_under_a_question_and_starts_when_it_is_answered() {
    let mut r = held();
    assert!(r.needs_clock());
    r.beats(8);
    assert!(r.take().is_empty());
    r.f.question_open = false;
    r.beat();
    assert_eq!(
        r.take(),
        [Effect::PlayNext {
            load: LOAD,
            at_end: true
        }]
    );
    r.beats(8);
    assert!(r.take().is_empty());
    assert!(!r.needs_clock());
}

#[test]
fn playing_the_file_again_forgets_the_held_end() {
    let mut r = held();
    r.f.eof_reached = false;
    r.f.paused = false;
    r.at(2.0);
    r.beat();
    r.f.question_open = false;
    r.beats(8);
    assert!(r.take().is_empty());
}

#[test]
fn starting_a_cast_forgets_the_held_end() {
    let mut r = held();
    r.f.casting = true;
    r.beat();
    r.f.casting = false;
    r.f.question_open = false;
    r.beats(8);
    assert!(r.take().is_empty());
}

#[test]
fn a_held_end_on_the_tv_asks_the_app_to_cast_the_next_file_when_answered() {
    let mut r = Rig::plain();
    r.f.selection = true;
    r.f.question_open = true;
    r.f.paused = true;
    assert!(!r.s.tv_ended(&r.f));
    assert!(r.needs_clock());
    r.beats(8);
    assert!(r.take().is_empty());
    r.f.question_open = false;
    r.beat();
    assert_eq!(r.take(), [Effect::CastNext]);
    // The app asks again and gets its answer, once.
    assert!(r.s.tv_ended(&r.f));
    r.beats(4);
    assert!(r.take().is_empty());
}

#[test]
fn a_held_end_on_the_tv_is_forgotten_when_the_player_plays_again() {
    let mut r = Rig::plain();
    r.f.selection = true;
    r.f.question_open = true;
    r.f.paused = true;
    assert!(!r.s.tv_ended(&r.f));
    r.f.paused = false;
    r.beat();
    r.f.paused = true;
    r.f.question_open = false;
    r.beats(4);
    assert!(r.take().is_empty());
}

#[test]
fn the_tv_end_of_a_single_file_or_of_a_stopped_sleep_timer_goes_nowhere() {
    let mut r = Rig::plain();
    assert!(!r.s.tv_ended(&r.f));
    r.f.selection = true;
    assert!(r.s.tv_ended(&r.f));
    r.s.set_sleep(SleepSetting::EndOfFile, &r.f);
    assert!(!r.s.tv_ended(&r.f));
}
