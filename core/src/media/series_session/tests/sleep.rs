//! The sleep timer: setting it, the fade, the pause and the hold it puts over the playlist.

use super::*;

#[test]
fn setting_the_timer_says_what_it_is_set_to() {
    let mut r = Rig::plain();
    let out = r.s.set_sleep(SleepSetting::Minutes(30), &r.f);
    assert_eq!(
        out,
        [Effect::Notice(Notice::SleepSet(SleepSetting::Minutes(30)))]
    );
    assert_eq!(r.s.sleep_minutes_left(r.f.now_ms), Some(30));
    let out = r.s.cycle_sleep(&r.f);
    assert_eq!(
        out,
        [Effect::Notice(Notice::SleepSet(SleepSetting::Minutes(60)))]
    );
    assert_eq!(r.s.sleep_setting(), SleepSetting::Minutes(60));
}

#[test]
fn a_minutes_timer_fades_then_pauses_once_in_order_and_gives_the_volume_back() {
    let mut r = Rig::plain();
    r.at(15.0);
    r.s.set_sleep(SleepSetting::Minutes(1), &r.f);
    let n = r.beats_until(400, |e| matches!(e, Effect::Pause));
    assert_eq!(n, 240);
    let out = r.take();
    let gains = fades(&out);
    let (last, fading) = gains.split_last().unwrap();
    assert_eq!(*last, 1.0);
    assert!((fading[0] - 0.975).abs() < 1e-9, "{fading:?}");
    assert!(fading.iter().all(|g| *g < 1.0 && *g > 0.0));
    assert!(fading.windows(2).all(|w| w[0] > w[1]));
    assert_eq!(
        out[out.len() - 3..],
        [
            Effect::Pause,
            Effect::FadeGain(1.0),
            Effect::Notice(Notice::SleepPaused)
        ]
    );
    r.f.paused = true;
    r.state_changed();
    r.beats(40);
    assert!(r.take().is_empty(), "it fires once");
}

#[test]
fn the_action_close_gives_the_volume_back_then_closes() {
    let mut r = Rig::plain();
    r.f.sleep_action = SleepAction::Close;
    r.s.set_sleep(SleepSetting::Minutes(1), &r.f);
    r.beats_until(400, |e| matches!(e, Effect::Close));
    let out = r.take();
    assert_eq!(out[out.len() - 2..], [Effect::FadeGain(1.0), Effect::Close]);
}

#[test]
fn the_pause_holds_until_the_user_resumes_also_when_the_clock_is_not_needed() {
    let mut r = Rig::plain();
    r.f.selection = true;
    let out = r.run_out_the_timer(1);
    assert_eq!(out, [Effect::Pause, Effect::Notice(Notice::SleepPaused)]);
    r.f.paused = true;
    r.state_changed();
    assert!(!r.needs_clock());
    // The end of the file stops, even though no beat ran.
    r.at(40.0);
    r.f.eof_reached = true;
    assert_eq!(r.file_ended(None).0, FileEnd::Stop);
    // The user resumes: the app tells the session, and the end of the file goes on.
    r.f.paused = false;
    r.f.eof_reached = false;
    r.state_changed();
    r.f.eof_reached = true;
    let (end, out) = r.file_ended(None);
    assert_eq!(end, FileEnd::Advanced);
    assert_eq!(plays(&out), [(LOAD, true)]);
}

#[test]
fn a_hold_stays_through_long_pauses_without_a_beat_in_between() {
    let mut r = Rig::plain();
    r.f.selection = true;
    r.run_out_the_timer(1);
    r.f.paused = true;
    r.state_changed();
    r.f.now_ms += 3_600_000;
    r.beats(2);
    r.f.eof_reached = true;
    assert_eq!(r.file_ended(None).0, FileEnd::Stop);
}

#[test]
fn a_pause_nobody_reports_is_given_up_after_two_seconds() {
    let mut r = Rig::plain();
    r.f.selection = true;
    r.run_out_the_timer(1);
    r.beats(7);
    r.f.eof_reached = true;
    assert_eq!(r.file_ended(None).0, FileEnd::Stop);
    r.f.eof_reached = false;
    r.beat();
    assert!(!r.needs_clock());
    r.f.eof_reached = true;
    assert_eq!(r.file_ended(None).0, FileEnd::Advanced);
}

#[test]
fn a_file_already_paused_when_the_timer_fires_is_free_when_the_user_resumes() {
    let mut r = Rig::plain();
    r.f.selection = true;
    r.f.paused = true;
    let out = r.run_out_the_timer(1);
    assert_eq!(out, [Effect::Notice(Notice::SleepPaused)]);
    r.f.paused = false;
    r.state_changed();
    r.f.eof_reached = true;
    assert_eq!(r.file_ended(None).0, FileEnd::Advanced);
}

#[test]
fn the_beat_where_the_timer_fires_and_the_pause_after_it_start_nothing() {
    let mut r = Rig::episode();
    r.s.set_sleep(SleepSetting::Minutes(1), &r.f);
    r.take();
    r.at(20.0);
    r.beats(199);
    // The countdown would run out in the very beat the timer fires.
    r.at(31.0);
    r.beats(40);
    assert!(r.s.next_shown());
    r.take();
    r.beat();
    let out = r.take();
    assert!(out.contains(&Effect::Pause), "{out:?}");
    assert!(plays(&out).is_empty());
    r.f.paused = true;
    r.state_changed();
    r.beats(80);
    assert!(plays(&r.take()).is_empty());
}

#[test]
fn the_end_of_the_file_fades_the_volume_over_its_last_seconds() {
    let mut r = Rig::plain();
    r.s.set_sleep(SleepSetting::EndOfFile, &r.f);
    r.at(25.0);
    r.beat();
    assert!(fades(&r.take()).is_empty());
    r.at(35.0);
    r.beat();
    assert_eq!(fades(&r.take()), [0.5]);
    r.at(38.0);
    r.beat();
    assert_eq!(fades(&r.take()), [0.2]);
}

#[test]
fn the_end_of_the_playlist_fades_only_in_its_last_file() {
    let mut r = Rig::plain();
    r.s.set_sleep(SleepSetting::EndOfPlaylist, &r.f);
    r.at(35.0);
    r.beat();
    assert!(fades(&r.take()).is_empty());
    r.f.is_last = true;
    r.beat();
    assert_eq!(fades(&r.take()), [0.5]);
}

#[test]
fn passthrough_or_a_cast_gives_the_volume_back_and_keeps_it_from_fading() {
    for passthrough in [true, false] {
        let mut r = Rig::plain();
        r.s.set_sleep(SleepSetting::EndOfFile, &r.f);
        r.at(35.0);
        r.beat();
        assert_eq!(fades(&r.take()), [0.5]);
        if passthrough {
            r.f.passthrough = true;
        } else {
            r.f.casting = true;
        }
        r.beat();
        assert_eq!(fades(&r.take()), [1.0]);
        r.beats(4);
        assert!(fades(&r.take()).is_empty());
    }
}

#[test]
fn starting_a_cast_or_closing_the_file_gives_the_volume_back() {
    let mut r = Rig::plain();
    r.s.set_sleep(SleepSetting::EndOfFile, &r.f);
    r.at(35.0);
    r.beat();
    r.take();
    assert_eq!(r.s.cast_started(), [Effect::FadeGain(1.0)]);
    assert!(r.s.cast_started().is_empty());
    let mut r = Rig::plain();
    r.s.set_sleep(SleepSetting::EndOfFile, &r.f);
    r.at(35.0);
    r.beat();
    r.take();
    assert_eq!(r.s.closed(), [Effect::FadeGain(1.0)]);
}

#[test]
fn turning_the_timer_off_gives_the_volume_back_and_stops_the_fade() {
    let mut r = Rig::plain();
    r.s.set_sleep(SleepSetting::EndOfFile, &r.f);
    r.at(35.0);
    r.beat();
    r.take();
    let out = r.s.set_sleep(SleepSetting::Off, &r.f);
    assert_eq!(
        out,
        [
            Effect::FadeGain(1.0),
            Effect::Notice(Notice::SleepSet(SleepSetting::Off))
        ]
    );
    r.beats(4);
    assert!(r.take().is_empty());
}
