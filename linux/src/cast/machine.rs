//! The state machine of the cast: phases, effects and the decisions on each event.

use super::*;

// ---------------------------------------------------------------------------------------------
// The cast mode as a state machine (pure)
// ---------------------------------------------------------------------------------------------

/// The TV shows nothing yet this long after the load: tell the user to accept the connection.
pub const ACCEPT_HINT_AFTER: Duration = Duration::from_secs(4);
/// A stop that is not the end of the file counts after it lasted this long (seeks may pass through it).
pub const STOP_DEBOUNCE: Duration = Duration::from_secs(2);
/// A stop this close to the end is the end of the file.
pub const END_MARGIN_SECS: f64 = 5.0;
/// Poll errors (each one already means several failed polls) after which the TV counts as lost.
pub const POLL_ERRORS_TO_LOSE: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Connecting,
    Waiting,
    Playing,
    Paused,
    Error,
}

impl Phase {
    /// The word shown after "Casting to <TV>".
    pub fn key(self) -> Key {
        match self {
            Phase::Connecting => Key::CastStateConnecting,
            Phase::Waiting => Key::CastStateWaiting,
            Phase::Playing => Key::CastStatePlaying,
            Phase::Paused => Key::CastStatePaused,
            Phase::Error => Key::CastStateError,
        }
    }
}

/// Why the window stops being a remote control by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leave {
    /// The TV reached the end of the file.
    Ended,
    /// Playback was stopped on the TV (its remote control), away from the end.
    StoppedOnTv,
    /// The TV stopped answering.
    Lost,
    /// The TV refused the file.
    LoadFailed,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// A message for the screen.
    Hint(Key),
    /// A command of the user did not reach the TV.
    CommandFailed,
    Leave(Leave),
}

#[derive(Debug, Clone)]
pub struct Machine {
    phase: Phase,
    position: f64,
    duration: Option<f64>,
    saw_playing: bool,
    /// A load is under way: a stop in this time is the load's own.
    reloading: bool,
    waiting_since: Option<Instant>,
    accept_hint_shown: bool,
    stopped_since: Option<Instant>,
    poll_errors: u32,
    done: bool,
}

impl Machine {
    /// `position` and `duration` are the local ones, shown until the TV reports its own.
    pub fn new(position: f64, duration: f64) -> Machine {
        Machine {
            phase: Phase::Connecting,
            position,
            duration: (duration > 0.0).then_some(duration),
            saw_playing: false,
            reloading: true,
            waiting_since: None,
            accept_hint_shown: false,
            stopped_since: None,
            poll_errors: 0,
            done: false,
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn position(&self) -> f64 {
        self.position
    }

    pub fn duration(&self) -> Option<f64> {
        self.duration
    }

    /// Shows a position the user just asked for, until the TV reports its own.
    pub fn set_position(&mut self, position: f64) {
        self.position = position;
    }

    /// The TV was told to load the file (the first time): waits for it to play. When it already
    /// reported that it plays (its reports can come before this one), nothing is undone.
    pub fn started(&mut self, now: Instant) {
        if self.saw_playing {
            return;
        }
        if self.phase == Phase::Connecting {
            self.phase = Phase::Waiting;
        }
        self.waiting_since = Some(now);
    }

    /// A new load is requested (another audio or subtitle track): the TV stops and loads again,
    /// and the machine waits for it to play.
    pub fn reload(&mut self, now: Instant) {
        self.phase = Phase::Waiting;
        self.saw_playing = false;
        self.reloading = true;
        self.waiting_since = Some(now);
        self.accept_hint_shown = false;
        self.stopped_since = None;
        self.poll_errors = 0;
    }

    fn near_end(&self) -> bool {
        self.duration
            .is_some_and(|d| d > 0.0 && self.position >= d - END_MARGIN_SECS)
    }

    fn leave(&mut self, why: Leave) -> Vec<Effect> {
        self.done = true;
        vec![Effect::Leave(why)]
    }

    pub fn on_tv(&mut self, event: Tv, now: Instant) -> Vec<Effect> {
        if self.done {
            return Vec::new();
        }
        match event {
            Tv::State(state) => {
                self.poll_errors = 0;
                match state {
                    TransportState::Playing | TransportState::Paused => {
                        self.phase = if state == TransportState::Playing {
                            Phase::Playing
                        } else {
                            Phase::Paused
                        };
                        self.saw_playing = true;
                        self.reloading = false;
                        self.waiting_since = None;
                        self.stopped_since = None;
                    }
                    TransportState::Transitioning => {
                        self.stopped_since = None;
                        if self.phase != Phase::Error {
                            self.phase = Phase::Waiting;
                        }
                        if !self.saw_playing {
                            self.waiting_since.get_or_insert(now);
                        }
                    }
                    TransportState::Stopped | TransportState::NoMedia => {
                        if self.reloading || !self.saw_playing {
                            return Vec::new();
                        }
                        if self.near_end() {
                            return self.leave(Leave::Ended);
                        }
                        self.stopped_since.get_or_insert(now);
                    }
                    TransportState::Other(_) => {}
                }
                Vec::new()
            }
            Tv::Position(time, duration) => {
                self.poll_errors = 0;
                if let Some(t) = time {
                    self.position = t.max(0.0);
                }
                if let Some(d) = duration.filter(|d| *d > 0.0) {
                    self.duration = Some(d);
                }
                Vec::new()
            }
            Tv::Loaded => {
                self.phase = Phase::Playing;
                self.saw_playing = true;
                self.reloading = false;
                self.waiting_since = None;
                Vec::new()
            }
            Tv::Error(CommandKind::Poll) => {
                self.poll_errors += 1;
                if self.poll_errors >= POLL_ERRORS_TO_LOSE {
                    self.leave(Leave::Lost)
                } else {
                    Vec::new()
                }
            }
            Tv::Error(CommandKind::Load) => self.leave(Leave::LoadFailed),
            Tv::Error(CommandKind::Play | CommandKind::Pause | CommandKind::Seek) => {
                vec![Effect::CommandFailed]
            }
            Tv::Error(CommandKind::Stop | CommandKind::SetVolume) => Vec::new(),
            Tv::SubtitleUnavailable => vec![Effect::Hint(Key::CastSubtitleUnavailable)],
            Tv::NoConnection => {
                if !self.saw_playing {
                    self.phase = Phase::Error;
                }
                vec![Effect::Hint(Key::CastHintNoConnection)]
            }
        }
    }

    /// Called about once a second while casting.
    pub fn tick(&mut self, now: Instant) -> Vec<Effect> {
        if self.done {
            return Vec::new();
        }
        if !self.saw_playing
            && !self.accept_hint_shown
            && self
                .waiting_since
                .is_some_and(|t| now.saturating_duration_since(t) >= ACCEPT_HINT_AFTER)
        {
            self.accept_hint_shown = true;
            return vec![Effect::Hint(Key::CastHintAccept)];
        }
        if self
            .stopped_since
            .is_some_and(|t| now.saturating_duration_since(t) >= STOP_DEBOUNCE)
        {
            return self.leave(Leave::StoppedOnTv);
        }
        Vec::new()
    }
}

/// The notice about colors for a plan whose HDR is turned into SDR in a lossy way.
pub fn plan_notice(reasons: &[Reason]) -> Option<Key> {
    reasons
        .iter()
        .any(|r| matches!(r, Reason::HdrToneMapClipped(_) | Reason::HdrToneMapFlat(_)))
        .then_some(Key::CastColorsDiffer)
}
