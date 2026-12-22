//! The cast mode as a state machine (pure): what a stream of TV events means for the window.

use super::dlna::{CommandKind, TransportState};
use super::plan::Reason;
use std::time::{Duration, Instant};

/// The TV shows nothing yet this long after the load: tell the user to accept the connection.
pub const ACCEPT_HINT_AFTER: Duration = Duration::from_secs(4);

/// A stop that is not the end of the file counts after it lasted this long (seeks may pass through it).
pub const STOP_DEBOUNCE: Duration = Duration::from_secs(2);

/// A stop this close to the end is the end of the file.
pub const END_MARGIN_SECS: f64 = 5.0;

/// Poll errors (each one already means several failed polls) after which the TV counts as lost.
pub const POLL_ERRORS_TO_LOSE: u32 = 2;

/// How far before the start asked for a TV may report itself and still count as being there.
const START_TOLERANCE_SECS: f64 = 5.0;

/// A TV that plays this long without getting near the start asked for cannot jump: what it reports is true.
const START_SETTLE: Duration = Duration::from_secs(8);

/// The word shown after "Casting to <TV>" (each app maps it to its own text).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Connecting,
    Waiting,
    Playing,
    Paused,
    Error,
}

/// What the TV reported, with the session it belongs to.
#[derive(Debug, Clone, PartialEq)]
pub enum Tv {
    State(TransportState),
    Position(Option<f64>, Option<f64>),
    Loaded,
    Error(CommandKind),
    SubtitleUnavailable,
    NoConnection,
}

/// A message for the user that the machine or the plan asks for (each app maps it to its own text).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    /// The TV shows nothing yet: it may be asking to allow the connection.
    AcceptHint,
    /// The TV is not reading the video.
    NoConnection,
    SubtitleUnavailable,
    /// HDR was turned into SDR in a lossy way.
    ColorsDiffer,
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
    Hint(Notice),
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
    /// The start asked for by the load under way. A TV reports 0 while it loads and until it has jumped there:
    /// those positions are not where the user is.
    expected: Option<f64>,
    playing_since: Option<Instant>,
    ever_played: bool,
}

/// The start a load has to reach, when it is not the beginning.
fn start_to_reach(position: f64) -> Option<f64> {
    (position > 1.0).then_some(position)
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
            expected: start_to_reach(position),
            playing_since: None,
            ever_played: false,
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
        if self.expected.is_some() {
            self.expected = Some(position);
        }
    }

    /// The TV has played the file at some point, also before the load under way.
    pub fn ever_played(&self) -> bool {
        self.ever_played
    }

    /// What the TV reports now is where the user is: it is not loading, on its way to the start asked
    /// for, or stopped (a stopped TV reports 0).
    pub fn position_settled(&self) -> bool {
        self.expected.is_none() && self.stopped_since.is_none()
    }

    fn plays(&mut self, now: Instant) {
        self.saw_playing = true;
        self.ever_played = true;
        self.reloading = false;
        self.waiting_since = None;
        self.stopped_since = None;
        self.playing_since.get_or_insert(now);
    }

    fn accepts_position(&mut self, position: f64, now: Instant) -> bool {
        if self.stopped_since.is_some() {
            return false;
        }
        let Some(expected) = self.expected else {
            return true;
        };
        let arrived = position >= expected - START_TOLERANCE_SECS;
        let settled = self
            .playing_since
            .is_some_and(|t| arrived || now.saturating_duration_since(t) >= START_SETTLE);
        if settled {
            self.expected = None;
        }
        settled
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
        self.expected = start_to_reach(self.position);
        self.playing_since = None;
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
                        self.plays(now);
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
                if let Some(t) = time.map(|t| t.max(0.0))
                    && self.accepts_position(t, now)
                {
                    self.position = t;
                }
                if let Some(d) = duration.filter(|d| *d > 0.0) {
                    self.duration = Some(d);
                }
                Vec::new()
            }
            Tv::Loaded => {
                self.phase = Phase::Playing;
                self.plays(now);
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
            Tv::SubtitleUnavailable => vec![Effect::Hint(Notice::SubtitleUnavailable)],
            Tv::NoConnection => {
                if !self.saw_playing {
                    self.phase = Phase::Error;
                }
                vec![Effect::Hint(Notice::NoConnection)]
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
            return vec![Effect::Hint(Notice::AcceptHint)];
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
pub fn plan_notice(reasons: &[Reason]) -> Option<Notice> {
    reasons
        .iter()
        .any(|r| matches!(r, Reason::HdrToneMapClipped(_) | Reason::HdrToneMapFlat(_)))
        .then_some(Notice::ColorsDiffer)
}

#[cfg(test)]
mod tests;
