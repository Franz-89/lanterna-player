use super::*;

fn playing_machine(t: Instant) -> Machine {
    let mut m = Machine::new(0.0, 100.0);
    m.started(t);
    m.on_tv(Tv::State(TransportState::Transitioning), t);
    m.on_tv(Tv::State(TransportState::Playing), t);
    m
}

#[test]
fn a_new_session_connects_then_waits_then_plays() {
    let t = Instant::now();
    let mut m = Machine::new(12.0, 100.0);
    assert_eq!(
        (m.phase(), m.position(), m.duration()),
        (Phase::Connecting, 12.0, Some(100.0))
    );
    m.started(t);
    assert_eq!(m.phase(), Phase::Waiting);
    assert!(
        m.on_tv(Tv::State(TransportState::Transitioning), t)
            .is_empty()
    );
    assert_eq!(m.phase(), Phase::Waiting);
    m.on_tv(Tv::State(TransportState::Playing), t);
    assert_eq!(m.phase(), Phase::Playing);
    m.on_tv(Tv::State(TransportState::Paused), t);
    assert_eq!(m.phase(), Phase::Paused);
    m.on_tv(Tv::Position(Some(30.5), Some(120.0)), t);
    assert_eq!((m.position(), m.duration()), (30.5, Some(120.0)));
}

#[test]
fn four_seconds_of_transitioning_after_the_load_ask_to_accept_once() {
    let t = Instant::now();
    let mut m = Machine::new(0.0, 100.0);
    m.started(t);
    m.on_tv(
        Tv::State(TransportState::Transitioning),
        t + Duration::from_millis(500),
    );
    assert!(m.tick(t + Duration::from_secs(3)).is_empty());
    assert_eq!(
        m.tick(t + Duration::from_secs(4)),
        vec![Effect::Hint(Notice::AcceptHint)]
    );
    assert!(m.tick(t + Duration::from_secs(5)).is_empty(), "only once");
    // Once playing, a later transition (a seek) does not bring the hint back.
    m.on_tv(
        Tv::State(TransportState::Playing),
        t + Duration::from_secs(6),
    );
    m.on_tv(
        Tv::State(TransportState::Transitioning),
        t + Duration::from_secs(10),
    );
    assert!(m.tick(t + Duration::from_secs(20)).is_empty());
}

#[test]
fn no_hint_when_the_tv_starts_in_time() {
    let t = Instant::now();
    let mut m = Machine::new(0.0, 100.0);
    m.started(t);
    m.on_tv(
        Tv::State(TransportState::Playing),
        t + Duration::from_secs(2),
    );
    assert!(m.tick(t + Duration::from_secs(10)).is_empty());
}

#[test]
fn stopped_near_the_end_after_playing_leaves_as_ended() {
    let t = Instant::now();
    let mut m = playing_machine(t);
    m.on_tv(Tv::Position(Some(98.0), Some(100.0)), t);
    assert_eq!(
        m.on_tv(Tv::State(TransportState::Stopped), t),
        vec![Effect::Leave(Leave::Ended)]
    );
    assert!(
        m.on_tv(Tv::State(TransportState::NoMedia), t).is_empty(),
        "leaves once"
    );
    assert!(m.tick(t + Duration::from_secs(10)).is_empty());
}

#[test]
fn stopped_in_the_middle_leaves_only_if_it_lasts() {
    let t = Instant::now();
    let mut m = playing_machine(t);
    m.on_tv(Tv::Position(Some(40.0), Some(100.0)), t);
    assert!(m.on_tv(Tv::State(TransportState::Stopped), t).is_empty());
    assert!(m.tick(t + Duration::from_secs(1)).is_empty());
    // A seek went through the stopped state and the TV plays again.
    m.on_tv(
        Tv::State(TransportState::Playing),
        t + Duration::from_millis(1500),
    );
    assert!(m.tick(t + Duration::from_secs(5)).is_empty());
    // This time it stays stopped.
    m.on_tv(
        Tv::State(TransportState::Stopped),
        t + Duration::from_secs(6),
    );
    assert_eq!(
        m.tick(t + Duration::from_secs(8)),
        vec![Effect::Leave(Leave::StoppedOnTv)]
    );
}

#[test]
fn the_stop_of_a_reload_is_not_the_end() {
    let t = Instant::now();
    let mut m = playing_machine(t);
    m.on_tv(Tv::Position(Some(99.0), Some(100.0)), t);
    m.reload(t + Duration::from_secs(1)); // another audio track: the TV stops and loads again
    assert!(
        m.on_tv(
            Tv::State(TransportState::Stopped),
            t + Duration::from_secs(1)
        )
        .is_empty()
    );
    assert!(
        m.tick(t + Duration::from_secs(9))
            .iter()
            .all(|e| !matches!(e, Effect::Leave(_)))
    );
}

#[test]
fn a_late_started_does_not_undo_what_the_tv_already_reported() {
    let t = Instant::now();
    let mut m = Machine::new(0.0, 100.0);
    // The TV plays before the "started" report reaches the machine.
    m.on_tv(Tv::Loaded, t);
    m.on_tv(Tv::State(TransportState::Playing), t);
    m.started(t + Duration::from_secs(1));
    assert_eq!(m.phase(), Phase::Playing);
    assert!(
        m.tick(t + Duration::from_secs(30)).is_empty(),
        "no accept hint for a TV that plays"
    );
    // A stop on the TV remote is still noticed.
    m.on_tv(
        Tv::State(TransportState::Stopped),
        t + Duration::from_secs(31),
    );
    assert_eq!(
        m.tick(t + Duration::from_secs(34)),
        vec![Effect::Leave(Leave::StoppedOnTv)]
    );
}

#[test]
fn a_reload_waits_again_even_after_playing() {
    let t = Instant::now();
    let mut m = playing_machine(t);
    m.reload(t);
    assert_eq!(m.phase(), Phase::Waiting);
    assert_eq!(
        m.tick(t + ACCEPT_HINT_AFTER),
        vec![Effect::Hint(Notice::AcceptHint)]
    );
    m.on_tv(Tv::Loaded, t);
    m.started(t + Duration::from_secs(5));
    assert_eq!(m.phase(), Phase::Playing);
}

#[test]
fn a_stop_before_anything_played_is_ignored() {
    let t = Instant::now();
    let mut m = Machine::new(0.0, 100.0);
    m.started(t);
    assert!(m.on_tv(Tv::State(TransportState::Stopped), t).is_empty());
    assert!(m.on_tv(Tv::State(TransportState::NoMedia), t).is_empty());
}

#[test]
fn repeated_poll_errors_mean_the_network_is_lost() {
    let t = Instant::now();
    let mut m = playing_machine(t);
    assert!(m.on_tv(Tv::Error(CommandKind::Poll), t).is_empty());
    // The TV answered in between: the count starts again.
    m.on_tv(Tv::Position(Some(10.0), None), t);
    assert!(m.on_tv(Tv::Error(CommandKind::Poll), t).is_empty());
    assert_eq!(
        m.on_tv(Tv::Error(CommandKind::Poll), t),
        vec![Effect::Leave(Leave::Lost)]
    );
}

#[test]
fn command_errors() {
    let t = Instant::now();
    let mut m = playing_machine(t);
    assert_eq!(
        m.on_tv(Tv::Error(CommandKind::Seek), t),
        vec![Effect::CommandFailed]
    );
    assert!(m.on_tv(Tv::Error(CommandKind::SetVolume), t).is_empty());
    assert_eq!(
        m.on_tv(Tv::Error(CommandKind::Load), t),
        vec![Effect::Leave(Leave::LoadFailed)]
    );
}

#[test]
fn warnings_from_the_controller() {
    let t = Instant::now();
    let mut m = Machine::new(0.0, 100.0);
    m.started(t);
    assert_eq!(
        m.on_tv(Tv::NoConnection, t),
        vec![Effect::Hint(Notice::NoConnection)]
    );
    assert_eq!(m.phase(), Phase::Error);
    m.on_tv(Tv::State(TransportState::Playing), t);
    assert_eq!(m.phase(), Phase::Playing, "it recovers when the TV plays");
    assert_eq!(
        m.on_tv(Tv::SubtitleUnavailable, t),
        vec![Effect::Hint(Notice::SubtitleUnavailable)]
    );
}

#[test]
fn lossy_hdr_conversions_warn_about_colors() {
    use crate::cast::media::Hdr;
    assert_eq!(
        plan_notice(&[
            Reason::AudioTrackNotDefault,
            Reason::HdrToneMapClipped(Hdr::Hdr10)
        ]),
        Some(Notice::ColorsDiffer)
    );
    assert_eq!(
        plan_notice(&[Reason::HdrToneMapFlat(Hdr::Hlg)]),
        Some(Notice::ColorsDiffer)
    );
    assert_eq!(
        plan_notice(&[Reason::HdrToneMapped(Hdr::Hdr10), Reason::ImageSubtitles]),
        None
    );
    assert_eq!(plan_notice(&[]), None);
}

#[test]
fn a_stopped_tv_that_reports_zero_does_not_lose_the_position() {
    let t = Instant::now();
    let mut m = playing_machine(t);
    m.on_tv(Tv::Position(Some(1200.0), Some(3600.0)), t);
    m.on_tv(Tv::State(TransportState::Stopped), t);
    assert!(!m.position_settled());
    m.on_tv(Tv::Position(Some(0.0), None), t);
    assert_eq!(
        m.tick(t + STOP_DEBOUNCE),
        vec![Effect::Leave(Leave::StoppedOnTv)]
    );
    assert_eq!(m.position(), 1200.0);
}

#[test]
fn positions_from_before_the_jump_to_the_start_are_ignored() {
    let t = Instant::now();
    let mut m = Machine::new(1200.0, 3600.0);
    m.on_tv(Tv::Position(Some(0.0), Some(3600.0)), t);
    assert_eq!(m.position(), 1200.0, "still loading");
    assert!(!m.ever_played());
    m.on_tv(Tv::Loaded, t);
    m.on_tv(Tv::Position(Some(1.0), None), t);
    assert_eq!((m.position(), m.position_settled()), (1200.0, false));
    m.on_tv(Tv::Position(Some(1198.0), None), t);
    assert_eq!((m.position(), m.position_settled()), (1198.0, true));
    // From here on the TV is believed, also when someone jumps back with its remote control.
    m.on_tv(Tv::Position(Some(3.0), None), t);
    assert_eq!(m.position(), 3.0);
    // The same after another load.
    m.set_position(600.0);
    m.reload(t);
    m.on_tv(Tv::Position(Some(0.0), None), t);
    assert_eq!(m.position(), 600.0);
}

#[test]
fn a_tv_that_cannot_jump_is_believed_after_a_while() {
    let t = Instant::now();
    let mut m = Machine::new(1200.0, 3600.0);
    m.on_tv(Tv::Loaded, t);
    m.on_tv(Tv::Position(Some(7.0), None), t + Duration::from_secs(7));
    assert_eq!(m.position(), 1200.0);
    m.on_tv(Tv::Position(Some(8.0), None), t + START_SETTLE);
    assert_eq!(m.position(), 8.0);
}

#[test]
fn a_jump_asked_for_while_loading_becomes_the_start_to_reach() {
    let t = Instant::now();
    let mut m = Machine::new(1200.0, 3600.0);
    m.set_position(60.0);
    m.on_tv(Tv::Loaded, t);
    m.on_tv(Tv::Position(Some(0.0), None), t);
    assert_eq!(m.position(), 60.0);
    m.on_tv(Tv::Position(Some(61.0), None), t);
    assert_eq!(m.position(), 61.0);
}
