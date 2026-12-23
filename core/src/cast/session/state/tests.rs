use super::*;
use crate::cast::Reason;
use crate::cast::dlna::{CommandKind, TransportState};
use crate::cast::machine::{ACCEPT_HINT_AFTER, POLL_ERRORS_TO_LOSE, STOP_DEBOUNCE, Tv};
use std::time::Duration;

const FILM: Local = Local {
    position: 1200.0,
    duration: 3600.0,
    volume: 70.0,
    paused: false,
};

/// A window whose clock the test moves.
struct Window {
    state: State,
    now: Instant,
    connected: bool,
    opening: bool,
}

impl Window {
    fn new() -> Window {
        Window {
            state: State::default(),
            now: Instant::now(),
            connected: false,
            opening: false,
        }
    }

    /// Casting `local`, still connecting. The session is number 1.
    fn connecting(local: Local) -> Window {
        let mut w = Window::new();
        assert_eq!(w.on(Input::Start(local)).len(), 2);
        w
    }

    /// The TV has been told to load the file.
    fn loading(local: Local) -> Window {
        let mut w = Window::connecting(local);
        w.connected = true;
        assert_eq!(w.report(started()), []);
        w
    }

    /// The TV plays the file at `position`.
    fn playing(local: Local, position: f64) -> Window {
        let mut w = Window::loading(local);
        w.tv(Tv::State(TransportState::Playing));
        w.tv(Tv::Position(Some(position), Some(3600.0)));
        assert_eq!(w.view().position, position);
        w
    }

    fn on(&mut self, input: Input) -> Vec<Action> {
        let moment = Moment {
            now: self.now,
            connected: self.connected,
            opening: self.opening,
        };
        self.state.apply(input, &moment)
    }

    fn report_of(&mut self, id: u64, report: Report) -> Vec<Action> {
        self.on(Input::Report { id, report })
    }

    fn report(&mut self, report: Report) -> Vec<Action> {
        self.report_of(1, report)
    }

    fn tv(&mut self, event: Tv) -> Vec<Action> {
        self.report(Report::Tv(event))
    }

    fn after(&mut self, wait: Duration) -> Vec<Action> {
        self.now += wait;
        self.on(Input::Tick)
    }

    fn view(&self) -> View {
        self.state.view().expect("casting")
    }
}

fn started() -> Report {
    Report::Started {
        reasons: Vec::new(),
    }
}

fn stopped(position: impl Into<Option<f64>>) -> Report {
    Report::Stopped {
        position: position.into(),
    }
}

fn stop(report: bool) -> Action {
    Action::Tv(TvAction::Stop { report })
}

fn left(resume: Resume, message: impl Into<Option<Message>>) -> Action {
    Action::Here(Here::Left(Left {
        resume,
        message: message.into(),
    }))
}

fn show(message: Message) -> Action {
    Action::Here(Here::Show(message))
}

/// Where the TV was in the tests that open another file.
const AT: Option<f64> = Some(1500.0);

const PAUSED: Local = Local {
    paused: true,
    ..FILM
};

// ------------------------------------------------------------------ starting

#[test]
fn a_start_pauses_here_and_casts_from_the_same_position() {
    let mut w = Window::new();
    assert_eq!(
        w.on(Input::Start(FILM)),
        [
            Action::Here(Here::Pause),
            Action::Tv(TvAction::Cast {
                id: 1,
                start_at: 1200.0
            })
        ]
    );
    let view = w.view();
    assert_eq!(
        (view.phase, view.position, view.duration, view.volume),
        (Phase::Connecting, 1200.0, Some(3600.0), 70.0)
    );
    assert_eq!(w.state.position_on_tv(), None, "the TV has not played it");
}

#[test]
fn a_tv_that_is_loading_does_not_put_the_user_at_the_beginning() {
    let mut w = Window::loading(FILM);
    w.tv(Tv::Position(Some(0.0), None));
    assert_eq!(w.view().position, 1200.0);
}

#[test]
fn of_two_quick_starts_the_second_does_nothing() {
    let mut w = Window::connecting(FILM);
    let other = Local {
        position: 5.0,
        ..FILM
    };
    assert_eq!(w.on(Input::Start(other)), []);
    assert_eq!(w.view().position, 1200.0);
    // Also while the first one is stopping: its TV has not answered.
    w.on(Input::Stop);
    assert_eq!(w.on(Input::Start(other)), []);
    w.report(stopped(None));
    assert_eq!(w.on(Input::Start(other)).len(), 2);
}

#[test]
fn a_finished_file_starts_from_the_beginning_on_the_tv_and_keeps_its_place_here() {
    let ended = Local {
        position: 3599.0,
        paused: true,
        ..FILM
    };
    let mut w = Window::new();
    let actions = w.on(Input::Start(ended));
    assert!(actions.contains(&Action::Tv(TvAction::Cast {
        id: 1,
        start_at: 0.0
    })));
    w.on(Input::Stop);
    assert_eq!(
        w.report(stopped(None)),
        [left(Resume::AsBefore { paused: true }, None)]
    );
}

#[test]
fn a_start_that_fails_leaves_everything_as_it_was() {
    for (local, failure) in [
        (FILM, Failure::NoEncoder),
        (PAUSED, Failure::NoFfmpeg),
        (FILM, Failure::FirewallDeclined),
    ] {
        let mut w = Window::connecting(local);
        assert_eq!(
            w.report(Report::Failed(failure)),
            [
                stop(false),
                left(
                    Resume::AsBefore {
                        paused: local.paused
                    },
                    Message::Failed(failure)
                )
            ]
        );
        assert!(!w.state.is_casting());
    }
}

#[test]
fn a_start_ended_by_the_app_says_nothing_more() {
    let mut w = Window::connecting(FILM);
    assert_eq!(
        w.report(Report::Failed(Failure::NotStarted)),
        [stop(false), left(Resume::AsBefore { paused: false }, None)]
    );
}

#[test]
fn a_tv_that_refuses_the_file_leaves_the_player_waiting_where_it_was() {
    let mut w = Window::loading(FILM);
    w.tv(Tv::Position(Some(0.0), None));
    assert_eq!(
        w.tv(Tv::Error(CommandKind::Load)),
        [
            stop(false),
            left(Resume::Pause(1200.0), Message::Failed(Failure::Other))
        ]
    );
}

#[test]
fn lossy_colors_and_a_silent_tv_are_told() {
    let mut w = Window::connecting(FILM);
    w.connected = true;
    let report = Report::Started {
        reasons: vec![Reason::HdrToneMapFlat(crate::cast::Hdr::Hdr10)],
    };
    assert_eq!(
        w.report(report),
        [show(Message::Notice(Notice::ColorsDiffer))]
    );
    assert_eq!(w.view().phase, Phase::Waiting);
    assert_eq!(
        w.after(ACCEPT_HINT_AFTER),
        [show(Message::Notice(Notice::AcceptHint))]
    );
    assert_eq!(
        w.tv(Tv::NoConnection),
        [show(Message::Notice(Notice::NoConnection))]
    );
    assert_eq!(w.view().phase, Phase::Error);
}

// ------------------------------------------------------------------ the user stops

#[test]
fn a_stop_waits_for_the_tv_then_plays_on_from_its_position() {
    let mut w = Window::playing(FILM, 1500.0);
    assert_eq!(w.on(Input::Stop), [stop(true)]);
    let view = w.view();
    assert_eq!((view.phase, view.leaving), (Phase::Waiting, true));
    // Nothing else counts until the TV has answered.
    assert_eq!(w.on(Input::Stop), []);
    assert_eq!(w.tv(Tv::Position(Some(0.0), None)), []);
    assert_eq!(w.tv(Tv::State(TransportState::Stopped)), []);
    assert_eq!(w.report(Report::Failed(Failure::Other)), []);
    assert_eq!(w.after(STOP_DEBOUNCE * 2), []);
    for command in [
        Input::Play,
        Input::Pause,
        Input::TogglePause,
        Input::SeekTo(10.0),
        Input::SeekBy(10.0),
        Input::SetVolume(5.0),
        Input::ToggleMute,
        Input::TracksChanged,
    ] {
        assert_eq!(w.on(command.clone()), [], "{command:?}");
    }
    assert_eq!((w.view().position, w.view().volume), (1500.0, 70.0));
    assert_eq!(
        w.report(stopped(1501.5)),
        [left(Resume::Play(1501.5), None)]
    );
    assert!(w.state.view().is_none());
}

#[test]
fn after_a_stop_the_player_is_paused_only_if_it_was_and_the_tv_was_too() {
    for (local, tv, plays) in [
        (FILM, TransportState::Playing, true),
        (FILM, TransportState::Paused, true),
        (PAUSED, TransportState::Playing, true),
        (PAUSED, TransportState::Paused, false),
    ] {
        let mut w = Window::playing(local, 1500.0);
        w.tv(Tv::State(tv.clone()));
        w.on(Input::Stop);
        let resume = if plays {
            Resume::Play(1500.0)
        } else {
            Resume::Pause(1500.0)
        };
        assert_eq!(
            w.report(stopped(None)),
            [left(resume, None)],
            "{local:?} {tv:?}"
        );
    }
}

#[test]
fn a_stop_before_the_tv_plays_goes_back_to_before_the_cast() {
    for local in [FILM, PAUSED] {
        for loading in [false, true] {
            let mut w = if loading {
                Window::loading(local)
            } else {
                Window::connecting(local)
            };
            w.on(Input::Stop);
            assert_eq!(
                w.report(stopped(0.0)),
                [left(
                    Resume::AsBefore {
                        paused: local.paused
                    },
                    None
                )]
            );
        }
    }
}

#[test]
fn a_stop_while_the_tv_loads_again_keeps_the_position() {
    let mut w = Window::playing(FILM, 1500.0);
    w.on(Input::TracksChanged);
    w.tv(Tv::Position(Some(0.0), None));
    w.on(Input::Stop);
    // The last word of a TV that loads is 0.
    assert_eq!(w.report(stopped(0.0)), [left(Resume::Play(1500.0), None)]);
}

#[test]
fn a_tv_that_could_not_be_stopped_is_not_played_over() {
    let mut w = Window::playing(FILM, 1500.0);
    w.on(Input::Stop);
    assert_eq!(
        w.report(Report::NotStopped),
        [left(Resume::Pause(1500.0), Message::MayStillPlay)]
    );
}

// ------------------------------------------------------------------ the TV ends it

#[test]
fn the_end_of_the_file_leaves_the_player_just_before_it() {
    let mut w = Window::playing(FILM, 3598.0);
    assert_eq!(
        w.tv(Tv::State(TransportState::Stopped)),
        [stop(false), left(Resume::Pause(3599.0), Message::Ended)]
    );
}

#[test]
fn a_stop_with_the_tv_remote_pauses_here_at_the_position() {
    let mut w = Window::playing(FILM, 1500.0);
    assert_eq!(w.tv(Tv::State(TransportState::Stopped)), []);
    // A stopped TV says 0.
    w.tv(Tv::Position(Some(0.0), Some(3600.0)));
    assert_eq!(w.after(STOP_DEBOUNCE / 2), []);
    assert_eq!(
        w.after(STOP_DEBOUNCE),
        [
            stop(false),
            left(Resume::Pause(1500.0), Message::StoppedOnTv)
        ]
    );
}

#[test]
fn a_lost_tv_pauses_here_since_it_may_still_play() {
    let mut w = Window::playing(FILM, 1500.0);
    for _ in 1..POLL_ERRORS_TO_LOSE {
        assert_eq!(w.tv(Tv::Error(CommandKind::Poll)), []);
    }
    assert_eq!(
        w.tv(Tv::Error(CommandKind::Poll)),
        [stop(false), left(Resume::Pause(1500.0), Message::Lost)]
    );
}

#[test]
fn a_load_again_that_fails_pauses_at_the_position_of_the_tv() {
    let mut w = Window::playing(FILM, 1500.0);
    w.on(Input::TracksChanged);
    assert_eq!(
        w.report(Report::Failed(Failure::NoEncoder)),
        [
            stop(false),
            left(Resume::Pause(1500.0), Message::Failed(Failure::NoEncoder))
        ]
    );
}

#[test]
fn a_command_that_fails_is_told_and_the_cast_goes_on() {
    let mut w = Window::playing(FILM, 1500.0);
    assert_eq!(
        w.tv(Tv::Error(CommandKind::Seek)),
        [show(Message::CommandFailed)]
    );
    assert_eq!(
        w.tv(Tv::SubtitleUnavailable),
        [show(Message::Notice(Notice::SubtitleUnavailable))]
    );
    assert!(w.state.is_casting());
}

// ------------------------------------------------------------------ another file, closing

#[test]
fn a_new_file_plays_when_the_tv_is_silent() {
    let mut w = Window::playing(FILM, 1500.0);
    assert_eq!(
        w.on(Input::NewFile),
        [
            stop(true),
            left(
                Resume::NewFile {
                    paused: true,
                    at: AT
                },
                None
            )
        ]
    );
    assert!(!w.state.is_casting());
    assert_eq!(w.report(stopped(1500.0)), [Action::Here(Here::PlayNewFile)]);
    assert_eq!(w.report(stopped(1500.0)), [], "once");
}

#[test]
fn a_new_file_stays_paused_when_the_player_was_paused_before_the_cast() {
    let mut w = Window::playing(PAUSED, 1500.0);
    assert_eq!(
        w.on(Input::NewFile),
        [
            stop(false),
            left(
                Resume::NewFile {
                    paused: true,
                    at: AT
                },
                None
            )
        ]
    );
}

#[test]
fn a_new_file_during_a_stop_waits_for_the_answer_already_expected() {
    let mut w = Window::playing(FILM, 1500.0);
    w.on(Input::Stop);
    assert_eq!(
        w.on(Input::NewFile),
        [left(
            Resume::NewFile {
                paused: true,
                at: AT
            },
            None
        )]
    );
    assert_eq!(w.report(stopped(1500.0)), [Action::Here(Here::PlayNewFile)]);
}

#[test]
fn an_end_while_another_file_opens_does_not_move_that_file() {
    // The user stopped the cast, then opened a file; the TV answers before it has loaded.
    let mut w = Window::playing(FILM, 1500.0);
    w.on(Input::Stop);
    w.opening = true;
    assert_eq!(
        w.report(stopped(1500.0)),
        [left(
            Resume::NewFile {
                paused: false,
                at: AT
            },
            None
        )]
    );
    // The TV gets to the end by itself meanwhile.
    let mut w = Window::playing(FILM, 3599.0);
    w.opening = true;
    assert_eq!(
        w.tv(Tv::State(TransportState::Stopped)),
        [
            stop(true),
            left(
                Resume::NewFile {
                    paused: true,
                    at: Some(3599.0)
                },
                Message::Ended
            )
        ]
    );
    assert_eq!(w.report(stopped(None)), [Action::Here(Here::PlayNewFile)]);
}

#[test]
fn a_cast_of_the_new_file_before_the_old_tv_is_silent_knows_it_was_playing() {
    let mut w = Window::playing(FILM, 1500.0);
    w.on(Input::NewFile);
    // The new file waits, paused: that is not the user's pause.
    assert_eq!(w.on(Input::Start(PAUSED)).len(), 2);
    assert_eq!(w.report_of(1, stopped(1500.0)), [], "the new cast goes on");
    w.on(Input::Stop);
    assert_eq!(
        w.report_of(2, stopped(None)),
        [left(Resume::AsBefore { paused: false }, None)]
    );
}

#[test]
fn a_new_cast_that_ends_first_leaves_the_file_waiting_for_the_old_tv() {
    for fails in [false, true] {
        let mut w = Window::playing(FILM, 1500.0);
        w.on(Input::NewFile);
        w.on(Input::Start(PAUSED));
        w.connected = false;
        let end = if fails {
            w.report_of(2, Report::Failed(Failure::NotStarted))
        } else {
            w.on(Input::Stop);
            w.report_of(2, stopped(None))
        };
        assert_eq!(
            end.last(),
            Some(&left(Resume::AsBefore { paused: true }, None)),
            "the first TV may still play"
        );
        assert_eq!(
            w.report_of(1, stopped(1500.0)),
            [Action::Here(Here::PlayNewFile)]
        );
    }
}

#[test]
fn the_answer_of_an_old_tv_never_plays_here_during_a_new_cast() {
    // The user had pressed play while the new file waited: the player is not paused.
    for local in [FILM, PAUSED] {
        let mut w = Window::playing(FILM, 1500.0);
        w.on(Input::NewFile);
        w.on(Input::Start(local));
        assert_eq!(w.report_of(1, stopped(1500.0)), [], "{local:?}");
        assert!(w.state.is_casting());
        // Nothing is left to wait for.
        w.on(Input::Stop);
        assert_eq!(
            w.report_of(2, stopped(None)),
            [left(Resume::AsBefore { paused: false }, None)]
        );
    }
}

#[test]
fn a_new_file_waits_for_every_tv_that_was_left() {
    let mut w = Window::playing(FILM, 1500.0);
    w.on(Input::NewFile);
    w.on(Input::Start(PAUSED));
    w.on(Input::NewFile);
    assert_eq!(w.report_of(2, stopped(None)), []);
    assert_eq!(
        w.report_of(1, stopped(1500.0)),
        [Action::Here(Here::PlayNewFile)]
    );
}

#[test]
fn a_new_file_plays_with_a_warning_when_the_tv_does_not_confirm_the_stop() {
    let mut w = Window::playing(FILM, 1500.0);
    w.on(Input::NewFile);
    assert_eq!(
        w.report(Report::NotStopped),
        [Action::Here(Here::PlayNewFile), show(Message::MayStillPlay)]
    );
    // During a new cast there is only the warning.
    let mut w = Window::playing(FILM, 1500.0);
    w.on(Input::NewFile);
    w.on(Input::Start(PAUSED));
    assert_eq!(
        w.report_of(1, Report::NotStopped),
        [show(Message::MayStillPlay)]
    );
}

#[test]
fn closing_stops_the_tv_in_every_state_and_nothing_starts_again() {
    let mut stopping = Window::playing(FILM, 1500.0);
    stopping.on(Input::Stop);
    for mut w in [
        Window::connecting(FILM),
        Window::loading(FILM),
        Window::playing(FILM, 1500.0),
        stopping,
    ] {
        assert_eq!(w.on(Input::Quit), [stop(false)]);
        assert!(w.state.is_closed() && !w.state.is_casting());
        assert_eq!(w.on(Input::Start(FILM)), []);
        assert_eq!(w.report(stopped(1500.0)), []);
    }
    assert_eq!(Window::new().on(Input::Quit), []);
}

// ------------------------------------------------------------------ late reports

#[test]
fn reports_of_an_earlier_session_change_nothing() {
    let mut w = Window::playing(FILM, 1500.0);
    w.on(Input::Stop);
    w.report(stopped(1500.0));
    let local = Local {
        position: 60.0,
        ..FILM
    };
    w.on(Input::Start(local));
    let before = w.view();
    for report in [
        started(),
        Report::Volume(3),
        Report::Failed(Failure::Other),
        Report::Tv(Tv::Position(Some(1500.0), Some(10.0))),
        Report::Tv(Tv::State(TransportState::Playing)),
        Report::Tv(Tv::Error(CommandKind::Load)),
        stopped(1500.0),
        Report::NotStopped,
    ] {
        assert_eq!(w.report_of(1, report.clone()), [], "{report:?}");
        assert_eq!(w.view(), before, "{report:?}");
    }
}

#[test]
fn without_a_cast_nothing_happens() {
    let mut w = Window::new();
    for input in [
        Input::Tick,
        Input::Stop,
        Input::NewFile,
        Input::TogglePause,
        Input::SeekTo(5.0),
        Input::ToggleMute,
        Input::TracksChanged,
        Input::Report {
            id: 0,
            report: stopped(None),
        },
    ] {
        assert_eq!(w.on(input.clone()), [], "{input:?}");
    }
}

// ------------------------------------------------------------------ commands

#[test]
fn pause_follows_what_the_tv_does() {
    let mut w = Window::loading(FILM);
    assert_eq!(w.on(Input::TogglePause), [], "nothing plays yet");
    w.tv(Tv::State(TransportState::Playing));
    assert_eq!(w.on(Input::TogglePause), [Action::Tv(TvAction::Pause)]);
    w.tv(Tv::State(TransportState::Paused));
    assert_eq!(w.on(Input::TogglePause), [Action::Tv(TvAction::Play)]);
    assert_eq!(w.on(Input::Play), [Action::Tv(TvAction::Play)]);
    assert_eq!(w.on(Input::Pause), [Action::Tv(TvAction::Pause)]);
}

#[test]
fn a_jump_shows_at_once_and_stays_inside_the_file() {
    let mut w = Window::playing(FILM, 1500.0);
    assert_eq!(
        w.on(Input::SeekBy(-30.0)),
        [Action::Tv(TvAction::Seek(1470.0))]
    );
    assert_eq!(w.view().position, 1470.0);
    assert_eq!(
        w.on(Input::SeekTo(9999.0)),
        [Action::Tv(TvAction::Seek(3599.0))]
    );
    assert_eq!(w.on(Input::SeekTo(f64::NAN)), []);
}

#[test]
fn a_jump_before_the_tv_plays_is_not_lost_by_a_stop() {
    let mut w = Window::loading(FILM);
    w.on(Input::SeekTo(2000.0));
    w.tv(Tv::Position(Some(0.0), None));
    assert_eq!(w.state.position_on_tv(), Some(2000.0));
    w.on(Input::Stop);
    assert_eq!(
        w.report(stopped(2000.0)),
        [left(Resume::Play(2000.0), None)]
    );
}

#[test]
fn a_jump_during_a_load_goes_out_after_it() {
    let mut w = Window::connecting(FILM);
    w.connected = true;
    // Sent now, the load would throw it away.
    assert_eq!(w.on(Input::SeekTo(2000.0)), []);
    assert_eq!(w.view().position, 2000.0);
    assert_eq!(w.report(started()), [Action::Tv(TvAction::Seek(2000.0))]);
    assert_eq!(w.report(started()), [], "once");
    // The same while the file loads again; a load that starts there needs no jump.
    w.on(Input::TracksChanged);
    assert_eq!(w.on(Input::SeekBy(60.0)), []);
    assert_eq!(
        w.on(Input::TracksChanged),
        [Action::Tv(TvAction::CastAgain { start_at: 2060.0 })]
    );
    assert_eq!(w.report(started()), []);
}

#[test]
fn commands_wait_for_the_connection_and_change_nothing_before() {
    let mut w = Window::connecting(FILM);
    let before = w.view();
    for command in [
        Input::Play,
        Input::Pause,
        Input::SeekTo(10.0),
        Input::SetVolume(5.0),
        Input::ToggleMute,
    ] {
        assert_eq!(w.on(command.clone()), [], "{command:?}");
    }
    assert_eq!(w.view(), before);
}

#[test]
fn the_volume_of_the_tv_is_shown_and_mute_gives_it_back() {
    let mut w = Window::playing(FILM, 1500.0);
    w.report(Report::Volume(30));
    assert_eq!(w.view().volume, 30.0);
    assert_eq!(w.on(Input::ToggleMute), [Action::Tv(TvAction::Volume(0))]);
    assert!(w.view().muted);
    // Read again after another load: still muted.
    w.report(Report::Volume(0));
    assert!(w.view().muted);
    assert_eq!(w.on(Input::ToggleMute), [Action::Tv(TvAction::Volume(30))]);
    w.on(Input::ToggleMute);
    assert_eq!(
        w.on(Input::SetVolume(42.4)),
        [Action::Tv(TvAction::Volume(42))]
    );
    assert!(!w.view().muted);
}

#[test]
fn other_tracks_load_the_file_again_from_the_position() {
    let mut w = Window::playing(FILM, 1500.0);
    let again = [Action::Tv(TvAction::CastAgain { start_at: 1500.0 })];
    assert_eq!(w.on(Input::TracksChanged), again);
    assert_eq!(w.view().phase, Phase::Waiting);
    // The stop of the load is not a stop by the user.
    w.tv(Tv::State(TransportState::Stopped));
    assert_eq!(w.after(STOP_DEBOUNCE), []);
    // A second choice while it loads starts from the same place.
    w.tv(Tv::Position(Some(0.0), None));
    assert_eq!(w.on(Input::TracksChanged), again);
}

#[test]
fn other_tracks_while_connecting_do_not_count_as_a_load() {
    let mut w = Window::connecting(FILM);
    assert_eq!(
        w.on(Input::TracksChanged),
        [Action::Tv(TvAction::CastAgain { start_at: 1200.0 })]
    );
    assert_eq!(w.view().phase, Phase::Connecting);
}
