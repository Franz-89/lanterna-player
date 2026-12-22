//! The cast mode of a window, decided in one place and without side effects: an [`Input`] goes in (what the
//! user did, what a worker reported, the clock), the state changes, and a list of [`Action`]s comes out for
//! the TV and for the player here. No locks, threads or callbacks: [`Cast`](super::Cast) carries the actions
//! for the TV out, the app those for the player and the screen.

use super::control::{TvVolume, seek_target};
use super::events::{Failure, Report};
use crate::cast::jobs::start_position;
use crate::cast::machine::{Effect, Leave, Machine, Notice, Phase, plan_notice};
use std::time::Instant;

/// The player here when a cast starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Local {
    pub position: f64,
    /// 0 when unknown.
    pub duration: f64,
    /// The user's volume, shown until the TV says its own.
    pub volume: f64,
    pub paused: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    /// The user picked a TV.
    Start(Local),
    /// A worker of session `id` reports.
    Report {
        id: u64,
        report: Report,
    },
    /// About once a second while casting.
    Tick,
    /// The user stops the cast.
    Stop,
    /// Another file has replaced the one being cast.
    NewFile,
    /// The app is closing.
    Quit,
    Play,
    Pause,
    TogglePause,
    SeekTo(f64),
    SeekBy(f64),
    SetVolume(f64),
    ToggleMute,
    /// The user chose another audio or subtitle track.
    TracksChanged,
}

/// What is true when an input comes, beyond the state.
#[derive(Debug, Clone, Copy)]
pub struct Moment {
    pub now: Instant,
    /// The session has a controller: commands reach the TV.
    pub connected: bool,
    /// Another file is being opened here: positions of the file being cast mean nothing to it.
    pub opening: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Tv(TvAction),
    Here(Here),
}

/// What to do with the TV and the workers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TvAction {
    /// Connect and cast the file.
    Cast {
        id: u64,
        start_at: f64,
    },
    /// Load the file again with the tracks chosen now.
    CastAgain {
        start_at: f64,
    },
    Play,
    Pause,
    Seek(f64),
    Volume(u8),
    /// Stop the TV and close the connection, or give up connecting. `report`: a [`Report::Stopped`] must follow.
    Stop {
        report: bool,
    },
}

/// What to do with the player here and the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Here {
    /// The cast begins: the picture waits where it is.
    Pause,
    Show(Message),
    /// The cast mode is over.
    Left(Left),
    /// Every TV that was left is silent now: the file that waited for it plays.
    PlayNewFile,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Left {
    pub resume: Resume,
    pub message: Option<Message>,
}

/// How the player here goes on when the cast ends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Resume {
    /// Play from this position.
    Play(f64),
    /// Wait at this position.
    Pause(f64),
    /// The TV never played the file: as it was before the cast, where it is.
    AsBefore { paused: bool },
    /// Another file is open, or on its way: only the pause made for the cast is undone. Should that file be
    /// refused, the one that was cast is at `at`.
    NewFile { paused: bool, at: Option<f64> },
}

impl Resume {
    pub fn paused(self) -> bool {
        match self {
            Resume::Play(_) => false,
            Resume::Pause(_) => true,
            Resume::AsBefore { paused } | Resume::NewFile { paused, .. } => paused,
        }
    }

    /// Where the file that was cast goes on, when that is not where it is.
    pub fn position(self) -> Option<f64> {
        match self {
            Resume::Play(at) | Resume::Pause(at) => Some(at),
            Resume::AsBefore { .. } => None,
            Resume::NewFile { at, .. } => at,
        }
    }
}

/// A message for the user (each app has its own texts).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Message {
    Notice(Notice),
    /// A command did not reach the TV.
    CommandFailed,
    Ended,
    StoppedOnTv,
    Lost,
    /// The TV has not confirmed the stop.
    MayStillPlay,
    /// Never [`Failure::NotStarted`]: the user knows.
    Failed(Failure),
}

/// What the window shows of the TV.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub phase: Phase,
    pub position: f64,
    pub duration: Option<f64>,
    /// 0 to 100.
    pub volume: f64,
    pub muted: bool,
    /// The user has stopped the cast and the TV has not answered yet.
    pub leaving: bool,
}

/// One TV, one file.
#[derive(Debug, Clone)]
struct Session {
    id: u64,
    machine: Machine,
    volume: TvVolume,
    leaving: bool,
    /// The TV was told to load the file at least once: a later failure is a re-cast failing.
    started: bool,
    /// A load is on its way to the TV: a jump sent now would be thrown away by it.
    loading: bool,
    /// The user jumped during that load: the jump goes out after it.
    jump_waits: bool,
    /// The user jumped somewhere, maybe before the TV played.
    jumped: bool,
    /// Where the player here waits.
    local_position: f64,
    /// The player here was paused when the cast began.
    was_paused: bool,
}

impl Session {
    /// The user got somewhere on the TV; before that the position that counts is the one here.
    fn moved(&self) -> bool {
        self.machine.ever_played() || self.jumped
    }

    fn position(&self) -> f64 {
        if self.moved() {
            self.machine.position()
        } else {
            self.local_position
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct State {
    session: Option<Session>,
    last_id: u64,
    closed: bool,
    /// The sessions left for another file whose TV has not answered the stop yet.
    silencing: Vec<u64>,
    /// The player here is paused only until those TVs are silent.
    plays_when_silent: bool,
}

impl State {
    pub fn is_casting(&self) -> bool {
        self.session.is_some()
    }

    /// [`Input::Quit`] came: nothing starts any more.
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// Nothing may play here: a TV is being cast to, or a file waits for one to be silent.
    pub fn keeps_player_waiting(&self) -> bool {
        self.session.is_some() || self.plays_when_silent
    }

    pub fn view(&self) -> Option<View> {
        self.session.as_ref().map(|s| View {
            phase: if s.leaving {
                Phase::Waiting
            } else {
                s.machine.phase()
            },
            position: s.machine.position(),
            duration: s.machine.duration(),
            volume: s.volume.level(),
            muted: s.volume.is_muted(),
            leaving: s.leaving,
        })
    }

    /// Where the user is in the file, once the TV has played it.
    pub fn position_on_tv(&self) -> Option<f64> {
        let session = self.session.as_ref()?;
        session.moved().then(|| session.machine.position())
    }

    pub fn apply(&mut self, input: Input, moment: &Moment) -> Vec<Action> {
        match input {
            Input::Start(local) => self.start(local),
            Input::Report { id, report } => self.report(id, report, moment),
            Input::NewFile => self.leave_for_new_file(),
            Input::Quit => {
                self.closed = true;
                self.silencing.clear();
                self.plays_when_silent = false;
                let casting = self.session.take().is_some();
                casting
                    .then_some(Action::Tv(TvAction::Stop { report: false }))
                    .into_iter()
                    .collect()
            }
            _ => match self.session.as_mut().filter(|s| !s.leaving) {
                Some(session) => match input {
                    Input::Tick => {
                        let effects = session.machine.tick(moment.now);
                        self.effects(effects, moment)
                    }
                    Input::Stop => {
                        session.leaving = true;
                        vec![Action::Tv(TvAction::Stop { report: true })]
                    }
                    _ => session.command(input, moment).into_iter().collect(),
                },
                None => Vec::new(),
            },
        }
    }

    fn start(&mut self, local: Local) -> Vec<Action> {
        if self.closed || self.session.is_some() {
            return Vec::new();
        }
        // A file waiting for the last TV to be silent is paused only for that. The new cast has it now; the TVs
        // still count, for when this cast ends before they have answered.
        let waited = std::mem::take(&mut self.plays_when_silent);
        let was_paused = local.paused && !waited;
        self.last_id += 1;
        let start_at = start_position(local.position, local.duration);
        self.session = Some(Session {
            id: self.last_id,
            machine: Machine::new(start_at, local.duration),
            volume: TvVolume::new(local.volume),
            leaving: false,
            started: false,
            loading: true,
            jump_waits: false,
            jumped: false,
            local_position: local.position,
            was_paused,
        });
        vec![
            Action::Here(Here::Pause),
            Action::Tv(TvAction::Cast {
                id: self.last_id,
                start_at,
            }),
        ]
    }

    fn report(&mut self, id: u64, report: Report, moment: &Moment) -> Vec<Action> {
        if self.silencing.contains(&id) {
            return self.silenced(id, &report);
        }
        let Some(session) = self.session.as_mut().filter(|s| s.id == id) else {
            // A late report of an earlier session.
            return Vec::new();
        };
        if session.leaving {
            // Only the answer to the stop counts now.
            return match report {
                Report::Stopped { position } => self.stopped(position, moment),
                Report::NotStopped => {
                    let resume = Resume::Pause(session.position());
                    self.leave(resume, Some(Message::MayStillPlay), true, moment.opening)
                }
                _ => Vec::new(),
            };
        }
        match report {
            Report::Started { reasons } => {
                session.machine.started(moment.now);
                session.started = true;
                session.loading = false;
                let jump = std::mem::take(&mut session.jump_waits)
                    .then(|| Action::Tv(TvAction::Seek(session.machine.position())));
                let notice = plan_notice(&reasons)
                    .map(|notice| Action::Here(Here::Show(Message::Notice(notice))));
                jump.into_iter().chain(notice).collect()
            }
            Report::Volume(volume) => {
                session.volume.set(f64::from(volume));
                Vec::new()
            }
            Report::Failed(failure) => {
                let resume = if session.started || session.moved() {
                    Resume::Pause(session.position())
                } else {
                    Resume::AsBefore {
                        paused: session.was_paused,
                    }
                };
                let message = (failure != Failure::NotStarted).then_some(Message::Failed(failure));
                self.leave(resume, message, false, moment.opening)
            }
            Report::Tv(event) => {
                let effects = session.machine.on_tv(event, moment.now);
                self.effects(effects, moment)
            }
            // Nobody asked for a stop.
            Report::Stopped { .. } | Report::NotStopped => Vec::new(),
        }
    }

    /// The TV of a session left for another file has answered the stop, or has not confirmed it.
    fn silenced(&mut self, id: u64, report: &Report) -> Vec<Action> {
        let confirmed = match report {
            Report::Stopped { .. } => true,
            Report::NotStopped => false,
            _ => return Vec::new(),
        };
        self.silencing.retain(|s| *s != id);
        let mut out = Vec::new();
        if self.silencing.is_empty() && std::mem::take(&mut self.plays_when_silent) {
            out.push(Action::Here(Here::PlayNewFile));
        }
        if !confirmed {
            // Waiting for ever would help nobody: the user can stop the TV by hand.
            out.push(Action::Here(Here::Show(Message::MayStillPlay)));
        }
        out
    }

    /// The TV has answered the stop the user asked for.
    fn stopped(&mut self, position: Option<f64>, moment: &Moment) -> Vec<Action> {
        let Some(session) = self.session.as_ref() else {
            return Vec::new();
        };
        let resume = if session.moved() {
            // The last word of the TV, unless it was loading or stopped: then it says 0.
            let position = position
                .filter(|_| session.machine.position_settled())
                .unwrap_or(session.machine.position());
            // Playing again, unless it was paused here and the TV was not playing either.
            if !session.was_paused || session.machine.phase() == Phase::Playing {
                Resume::Play(position)
            } else {
                Resume::Pause(position)
            }
        } else {
            Resume::AsBefore {
                paused: session.was_paused,
            }
        };
        self.leave(resume, None, true, moment.opening)
    }

    fn effects(&mut self, effects: Vec<Effect>, moment: &Moment) -> Vec<Action> {
        let mut out = Vec::new();
        for effect in effects {
            let why = match effect {
                Effect::Hint(notice) => {
                    out.push(Action::Here(Here::Show(Message::Notice(notice))));
                    continue;
                }
                Effect::CommandFailed => {
                    out.push(Action::Here(Here::Show(Message::CommandFailed)));
                    continue;
                }
                Effect::Leave(why) => why,
            };
            let Some(session) = self.session.as_ref() else {
                break;
            };
            let position = session.position();
            // The player here waits: nobody asked for it to play, and a TV that was lost may still play.
            let (position, message) = match why {
                // Just before the end, so that the end does not come again here.
                Leave::Ended => (
                    (session.machine.duration().unwrap_or(position) - 1.0).max(0.0),
                    Message::Ended,
                ),
                Leave::StoppedOnTv => (position, Message::StoppedOnTv),
                Leave::Lost => (position, Message::Lost),
                Leave::LoadFailed => (position, Message::Failed(Failure::Other)),
            };
            out.extend(self.leave(
                Resume::Pause(position),
                Some(message),
                false,
                moment.opening,
            ));
        }
        out
    }

    fn leave_for_new_file(&mut self) -> Vec<Action> {
        let Some(session) = self.session.as_ref() else {
            return Vec::new();
        };
        let resume = if session.moved() {
            Resume::Pause(session.position())
        } else {
            Resume::AsBefore { paused: true }
        };
        self.leave(resume, None, false, true)
    }

    /// Ends the session. `silent`: the TV is stopped already. `other_file`: the player here has, or is about
    /// to have, another file, which must not play before the TV is silent.
    fn leave(
        &mut self,
        mut resume: Resume,
        message: Option<Message>,
        silent: bool,
        other_file: bool,
    ) -> Vec<Action> {
        let Some(session) = self.session.take() else {
            return Vec::new();
        };
        if other_file {
            resume = Resume::NewFile {
                paused: session.was_paused,
                at: resume.position(),
            };
        }
        let mut out = Vec::new();
        let answer_wanted = other_file && !silent && !session.was_paused;
        if answer_wanted {
            self.silencing.push(session.id);
        }
        // While leaving, the stop is on its way already and will report.
        if !silent && !session.leaving {
            out.push(Action::Tv(TvAction::Stop {
                report: answer_wanted,
            }));
        }
        // Nothing plays here before every TV that was left is silent.
        if !resume.paused() && !self.silencing.is_empty() {
            self.plays_when_silent = true;
            resume = match resume {
                Resume::Play(at) => Resume::Pause(at),
                Resume::NewFile { at, .. } => Resume::NewFile { paused: true, at },
                Resume::AsBefore { .. } | Resume::Pause(_) => Resume::AsBefore { paused: true },
            };
        }
        out.push(Action::Here(Here::Left(Left { resume, message })));
        out
    }
}

impl Session {
    /// A command of the user. Without a connection there is nobody to tell and nothing changes.
    fn command(&mut self, input: Input, moment: &Moment) -> Option<Action> {
        if let Input::TracksChanged = input {
            // While connecting nothing is loaded yet: the start takes the new choice.
            if moment.connected {
                self.machine.reload(moment.now);
                self.loading = true;
            }
            // The load starts where the jump went.
            self.jump_waits = false;
            return Some(Action::Tv(TvAction::CastAgain {
                start_at: self.machine.position(),
            }));
        }
        if !moment.connected {
            return None;
        }
        let action = match input {
            Input::Play => TvAction::Play,
            Input::Pause => TvAction::Pause,
            Input::TogglePause => match self.machine.phase() {
                Phase::Playing => TvAction::Pause,
                Phase::Paused => TvAction::Play,
                _ => return None,
            },
            Input::SeekTo(secs) => self.seek(secs)?,
            Input::SeekBy(secs) => self.seek(self.machine.position() + secs)?,
            Input::SetVolume(volume) => {
                self.volume.set(volume);
                TvAction::Volume(self.volume.to_send())
            }
            Input::ToggleMute => {
                self.volume.toggle_mute();
                TvAction::Volume(self.volume.to_send())
            }
            _ => return None,
        };
        Some(Action::Tv(action))
    }

    /// Jumps on the TV and shows the target at once.
    fn seek(&mut self, secs: f64) -> Option<TvAction> {
        let target = seek_target(secs, self.machine.duration())?;
        self.machine.set_position(target);
        self.jumped = true;
        self.jump_waits = self.loading;
        (!self.loading).then_some(TvAction::Seek(target))
    }
}

#[cfg(test)]
mod tests;
