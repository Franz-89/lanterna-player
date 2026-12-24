//! The cast mode of an app window, the same on every platform: the list of TVs, the start on worker threads,
//! what the user and the TV do to a running cast, and how the player here goes on when it ends.
//!
//! [`Cast`] holds it. The app turns what happens into calls on it and carries out the [`Here`] actions that
//! come back; it keeps the texts, the menus, the timers and whatever comes before the start ([`Preflight`]).
//! The decisions are in [`State`], which has no side effects.
//!
//! Workers report through the [`Sink`] as [`CastEvent`]s, which the app hands to [`Cast::report`] on the
//! thread (or under the lock) that owns the `Cast`. No method of `Cast` calls the sink itself.

pub mod control;
mod events;
mod start;
mod state;
mod stops;
mod tools;
mod tvs;

pub use events::{CastEvent, Failure, Report, Sink};
pub use start::{LocalPlayer, Preflight};
pub use state::{Action, Here, Input, Left, Local, Message, Moment, Resume, State, TvAction, View};
pub use stops::{STOP_WAIT, Stops};
pub use tools::{Abilities, CastTools};
pub use tvs::{ListedTv, Tvs};

use super::discovery::CastDevice;
use super::http::LanHttp;
use super::jobs::{self, Recasts, controller_of, take_controller};
use super::{CastController, CastPrefs};
use start::CastJob;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// What to cast, and from where.
pub struct Request {
    pub device: CastDevice,
    pub path: PathBuf,
    /// Shown on the TV.
    pub title: String,
    pub player: Option<Arc<dyn LocalPlayer>>,
    /// `None` when there is none: a file the TV plays as it is can still be cast.
    pub ffmpeg: Option<PathBuf>,
    pub prefs: CastPrefs,
    pub local: Local,
    /// The listener shared with the phone remote.
    pub lan: Arc<LanHttp>,
    pub preflight: Option<Preflight>,
}

/// What came of a call.
#[derive(Debug, Default, PartialEq)]
pub struct Outcome {
    /// To carry out in this order.
    pub here: Vec<Here>,
    /// What the window shows of the TV has changed.
    pub changed: bool,
}

/// The connection of the running session.
struct Link {
    job: CastJob,
    recasts: Arc<Recasts<CastJob>>,
    /// The load being cast, as the player here knows it.
    loaded_at: Option<Instant>,
}

/// A TV and the player here, from the end of a file there to the start of the next one.
struct Ended {
    tv: u64,
    player: Arc<dyn LocalPlayer>,
}

pub struct Cast {
    pub tvs: Tvs,
    state: State,
    link: Option<Link>,
    /// The player that waits for the TV, also after the cast until the TV is silent.
    waiting: Option<Arc<dyn LocalPlayer>>,
    /// The TV on which the file has just ended, and the player here: the next file may follow on it.
    ended: Option<Ended>,
    /// The TV that gets the file being opened here, for as long as the player says that one is.
    next_on: Option<Ended>,
    tools: Arc<CastTools>,
    stops: Stops,
    sink: Sink,
}

impl Drop for Cast {
    /// A player never stays held back for a TV that is no longer looked after.
    fn drop(&mut self) {
        self.next_file_done();
        if let Some(player) = self.waiting.take() {
            player.set_waiting(false);
        }
    }
}

impl Cast {
    pub fn new(sink: Sink) -> Cast {
        Cast {
            tvs: Tvs::default(),
            state: State::default(),
            link: None,
            waiting: None,
            ended: None,
            next_on: None,
            tools: Arc::default(),
            stops: Stops::default(),
            sink,
        }
    }

    pub fn is_casting(&self) -> bool {
        self.state.is_casting()
    }

    /// The app is closing: nothing starts any more.
    pub fn is_closed(&self) -> bool {
        self.state.is_closed()
    }

    pub fn view(&self) -> Option<View> {
        self.state.view()
    }

    /// The TV being cast to.
    pub fn device(&self) -> Option<&CastDevice> {
        self.link.as_ref().map(|l| &l.job.device)
    }

    /// The running session, as its reports name it.
    pub fn session_id(&self) -> Option<u64> {
        self.link.as_ref().map(|l| l.job.id)
    }

    /// The tracks and quality last asked for in the running session.
    pub fn prefs(&self) -> Option<&CastPrefs> {
        self.link.as_ref().map(|l| &l.job.prefs)
    }

    /// Whether volume, mute and jumps reach the TV now: not while connecting, and not once the cast was
    /// stopped. The app shows nothing for a command that does nothing.
    pub fn takes_commands(&self) -> bool {
        self.view().is_some_and(|v| !v.leaving) && self.controller().is_some()
    }

    /// See [`CastTools::cannot_burn_subtitles`].
    pub fn cannot_burn_subtitles(&self) -> bool {
        self.tools.cannot_burn_subtitles()
    }

    /// The stops under way, to wait for them without holding the `Cast`.
    pub fn stops(&self) -> Stops {
        self.stops.clone()
    }

    /// Searches for TVs; see [`Tvs::search`].
    pub fn search(
        &mut self,
        known: Vec<crate::settings::KnownTv>,
        probe_without_addresses: bool,
        from: impl FnOnce() -> Vec<std::net::Ipv4Addr> + Send + 'static,
    ) -> bool {
        self.tvs
            .search(known, probe_without_addresses, from, Arc::clone(&self.sink))
    }

    /// Starts casting. `None` when a cast is running (also one that is stopping) or the app is closing.
    pub fn start(&mut self, request: Request) -> Option<Outcome> {
        let mut local = request.local;
        if self.tv_for_next().is_some() {
            // The file waits here only for the TV: nobody paused it.
            local.paused = false;
        }
        let actions = self.state.apply(Input::Start(local), &self.moment(false));
        let (id, start_at) = actions.iter().find_map(|a| match a {
            Action::Tv(TvAction::Cast { id, start_at }) => Some((*id, *start_at)),
            _ => None,
        })?;
        self.ended = None;
        log::info!(
            "cast: starting on {} ({}) at {start_at:.1} s",
            request.device.name,
            request.device.ip
        );
        let recasts = Recasts::new();
        let job = CastJob {
            id,
            device: request.device,
            path: request.path,
            title: request.title,
            player: request.player,
            ffmpeg: request.ffmpeg,
            prefs: request.prefs,
            start_at,
            lan: request.lan,
            tools: Arc::clone(&self.tools),
            stops: self.stops.clone(),
            sink: Arc::clone(&self.sink),
            slot: Arc::new(Mutex::new(None)),
            cancel: Arc::new(AtomicBool::new(false)),
        };
        self.link = Some(Link {
            loaded_at: job.player.as_ref().and_then(|p| p.loaded_at()),
            job: job.clone(),
            recasts: Arc::clone(&recasts),
        });
        self.keep_player_waiting();
        self.next_file_done();
        let mut here: Vec<Here> = actions.into_iter().filter_map(here_of).collect();
        if !start::spawn_start(job, recasts, request.preflight) {
            let failed = Report::Failed(Failure::Other);
            here.extend(self.run(Input::Report { id, report: failed }, false).here);
        }
        Some(Outcome {
            here,
            changed: true,
        })
    }

    /// Hands over what a worker of session `id` reported. `opening`: see [`Moment::opening`].
    pub fn report(&mut self, id: u64, report: Report, opening: bool) -> Outcome {
        self.run(Input::Report { id, report }, opening)
    }

    /// About once a second while casting: hints and the detection of a stop. `opening`: see [`Moment::opening`].
    pub fn tick(&mut self, opening: bool) -> Outcome {
        self.run(Input::Tick, opening)
    }

    /// A command of the user, [`Input::Stop`] and [`Input::NewFile`] included.
    pub fn input(&mut self, input: Input) -> Outcome {
        self.run(input, false)
    }

    /// A file finished loading here: when it is not the one being cast, the cast is over. When it is, the
    /// position of the TV belongs to the new load from here on.
    pub fn file_loaded(&mut self, path: &Path) -> Outcome {
        match &mut self.link {
            Some(link) if link.job.path != path => return self.input(Input::NewFile),
            Some(link) => link.loaded_at = link.job.player.as_ref().and_then(|p| p.loaded_at()),
            None => {}
        }
        if self.tv_for_next().is_none() {
            self.next_file_done();
        }
        self.save_position();
        Outcome::default()
    }

    /// The file ended on the TV ([`Message::Ended`]) and the app is about to open the next one here, for
    /// the same TV: the player opens it without playing. Once it has loaded, start a cast of it on
    /// [`Cast::tv_for_next`] and then call [`Cast::next_file_done`]. When the step opens nothing, the file
    /// fails or another one is opened, the player forgets the TV by itself
    /// ([`Player::hand_over_next`](crate::Player::hand_over_next)): the app has nothing to tell. `false`
    /// when that TV is not in the list any more.
    pub fn next_file_follows(&mut self) -> bool {
        let Some(ended) = self.ended.take() else {
            return false;
        };
        ended.player.hand_over_next();
        self.next_on = Some(ended);
        true
    }

    /// The TV that gets the file that has just loaded, when it is the next one of a cast.
    pub fn tv_for_next(&self) -> Option<u64> {
        let next = self.next_on.as_ref()?;
        next.player.is_handed_over().then_some(next.tv)
    }

    /// The file that loaded for the TV went there or did not: the player here is free again.
    pub fn next_file_done(&mut self) {
        if let Some(next) = self.next_on.take() {
            next.player.end_hand_over();
        }
    }

    /// The user chose other tracks: the TV loads the file again from where it is. Several quick choices should
    /// come as one call.
    pub fn tracks_changed(&mut self, prefs: CastPrefs) -> Outcome {
        if let Some(link) = &mut self.link {
            link.job.prefs = prefs;
        }
        self.input(Input::TracksChanged)
    }

    /// The app is closing: saves the position of the TV for the file and tells the TV to stop, on a worker.
    /// Then wait for [`Cast::stops`], not longer than [`STOP_WAIT`], before the process ends.
    pub fn quit(&mut self) {
        self.save_position();
        if let Some(player) = self.link.as_ref().and_then(|l| l.job.player.as_ref()) {
            player.save_resume_now();
        }
        self.input(Input::Quit);
    }

    fn moment(&self, opening: bool) -> Moment {
        // The app knows of a request before the player does; the player knows of every load.
        let replaced = self.link.as_ref().is_some_and(|l| {
            let player = l.job.player.as_ref();
            player.is_some_and(|p| p.loaded_at() != l.loaded_at)
        });
        Moment {
            now: Instant::now(),
            connected: self.controller().is_some(),
            opening: opening || replaced,
        }
    }

    fn controller(&self) -> Option<Arc<CastController>> {
        controller_of(&self.link.as_ref()?.job.slot)
    }

    fn run(&mut self, input: Input, opening: bool) -> Outcome {
        let before = (self.view(), self.takes_commands());
        let mut here = Vec::new();
        let mut next = Some(input);
        while let Some(input) = next.take() {
            let moment = self.moment(opening);
            for action in self.state.apply(input, &moment) {
                match action {
                    Action::Here(action) => here.push(action),
                    Action::Tv(action) => next = self.tell_tv(action).or(next),
                }
            }
        }
        for action in &here {
            if let Here::Left(left) = action {
                log::info!("cast: left the cast mode ({:?})", left.resume);
                self.move_here(left.resume);
                self.ended = self.ended_by(left);
                self.pause_is_nobodys(left);
            }
        }
        self.keep_player_waiting();
        if self.is_casting() {
            self.save_position();
        } else {
            self.link = None;
        }
        Outcome {
            here,
            changed: before != (self.view(), self.takes_commands()),
        }
    }

    /// While a TV plays, or may, the player here does not start: not for a file opened at the end of another
    /// one, nor in any other way. Done before the app hears that it may play.
    fn keep_player_waiting(&mut self) {
        if self.state.keeps_player_waiting() {
            let player = self.link.as_ref().and_then(|l| l.job.player.clone());
            if let Some(player) = player {
                player.set_waiting(true);
                self.waiting = Some(player);
            }
        } else if let Some(player) = self.waiting.take() {
            player.set_waiting(false);
        }
    }

    /// Where the next file can follow: the file ended on the TV and no other one is being opened here.
    fn ended_by(&self, left: &Left) -> Option<Ended> {
        let job = &self.link.as_ref()?.job;
        let ended = left.message == Some(Message::Ended);
        if !ended || !matches!(left.resume, Resume::Pause(_)) {
            return None;
        }
        Some(Ended {
            tv: self.tvs.id_of(&job.device.key)?,
            player: job.player.clone()?,
        })
    }

    /// The file ended on the TV: the player here is paused, but not by the user.
    fn pause_is_nobodys(&self, left: &Left) {
        if left.message == Some(Message::Ended)
            && let Some(link) = &self.link
            && let (Some(player), Some(load)) = (&link.job.player, link.loaded_at)
        {
            player.ended_elsewhere(load);
        }
    }

    /// The file that was cast goes on from here. Nothing happens to a file opened in its place.
    fn move_here(&self, resume: Resume) {
        if let Some(link) = &self.link
            && let (Some(player), Some(load)) = (&link.job.player, link.loaded_at)
            && let Some(position) = resume.position()
        {
            player.move_from_elsewhere(load, position);
        }
    }

    /// The position to save for the file is the TV's, whatever ends the app or the cast.
    fn save_position(&self) {
        if let Some(link) = &self.link
            && let (Some(player), Some(load)) = (&link.job.player, link.loaded_at)
            && let Some(position) = self.state.position_on_tv()
        {
            player.set_position_elsewhere(load, position);
        }
    }

    /// Carries out an action for the TV. Returns what to feed back when a worker could not start.
    fn tell_tv(&mut self, action: TvAction) -> Option<Input> {
        let link = self.link.as_mut()?;
        let id = link.job.id;
        let failed = |report| Some(Input::Report { id, report });
        let controller = controller_of(&link.job.slot);
        match (action, controller) {
            // `start` does it.
            (TvAction::Cast { .. }, _) => None,
            (TvAction::CastAgain { start_at }, _) => {
                log::info!("cast: tracks changed, casting again from {start_at:.1} s");
                link.job.start_at = start_at;
                if link.recasts.request(link.job.clone()) {
                    None
                } else {
                    failed(Report::Failed(Failure::Other))
                }
            }
            (TvAction::Stop { report }, _) => {
                link.job.cancel.store(true, Ordering::SeqCst);
                let sink = Arc::clone(&self.sink);
                let stopping = jobs::stop_in_background(
                    take_controller(&link.job.slot),
                    self.stops.ticket(&link.job.device.key),
                    move |closed| {
                        if report {
                            let position = closed.position;
                            let report = match closed.silent {
                                true => Report::Stopped { position },
                                false => Report::NotStopped,
                            };
                            sink(CastEvent::Session { id, report });
                        }
                    },
                );
                if report && !stopping {
                    failed(Report::NotStopped)
                } else {
                    None
                }
            }
            (_, None) => None,
            (TvAction::Play, Some(tv)) => {
                tv.play();
                None
            }
            (TvAction::Pause, Some(tv)) => {
                tv.pause();
                None
            }
            (TvAction::Seek(secs), Some(tv)) => {
                tv.seek(secs);
                None
            }
            (TvAction::Volume(volume), Some(tv)) => {
                tv.set_volume(volume);
                None
            }
        }
    }
}

fn here_of(action: Action) -> Option<Here> {
    match action {
        Action::Here(action) => Some(action),
        Action::Tv(_) => None,
    }
}
