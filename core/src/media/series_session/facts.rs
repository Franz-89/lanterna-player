//! What the app tells the session, and what the session asks of the app.

use super::Notice;
use super::intro::IntroFile;
use crate::engine::player::Chapter;
use crate::library::playlist::Repeat;
use crate::media::skip::SkipShown;
use crate::media::sleep::SleepAction;
use crate::settings::SkipMode;
use std::path::Path;

/// What the app knows at the moment of a call. The playback state is the player's in this window, also
/// while a TV plays.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Facts {
    /// The app's monotonic clock, in milliseconds.
    pub now_ms: u64,
    pub position: f64,
    pub paused: bool,
    pub eof_reached: bool,
    /// The sound goes to a receiver undecoded: its volume cannot fade.
    pub passthrough: bool,
    /// A file is open.
    pub has_media: bool,
    /// Another file was asked for and is not open yet.
    pub loading: bool,
    /// The open file has series features (its profile).
    pub series_profile: bool,
    pub pip: bool,
    pub casting: bool,
    /// A panel is open or still fading out.
    pub overlay_open: bool,
    /// A modal question about the open file waits for its answer.
    pub question_open: bool,
    /// The file is the last one a step forward can reach.
    pub is_last: bool,
    /// A step forward reaches a file with the repeat mode as it is.
    pub can_step: bool,
    /// The files of the playlist were chosen together.
    pub selection: bool,
    pub repeat: Repeat,
    /// An A-B loop, or its first point, is set.
    pub ab_loop: bool,
    pub skip_mode: SkipMode,
    /// The setting "next episode automatically".
    pub auto_next: bool,
    pub sleep_action: SleepAction,
    /// The system lets the app suspend the computer, or shut it down.
    pub can_suspend: bool,
    pub can_shutdown: bool,
    /// A batch of file conversions runs or is about to: a shutdown of the sleep timer waits for it.
    pub converting: bool,
}

/// A file that just opened.
#[derive(Debug, Clone, Copy)]
pub struct OpenFile<'a, L> {
    pub load: L,
    pub path: &'a Path,
    /// The file has series features (its profile).
    pub series: bool,
    pub duration: f64,
    pub chapters: &'a [Chapter],
    /// See [`super::intro_file`].
    pub intro: Option<&'a IntroFile>,
}

/// The next-episode button while its countdown runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NextButton {
    /// What was left of the countdown at `now_ms`.
    pub remaining_ms: u64,
    /// The clock reading `remaining_ms` was taken at.
    pub now_ms: u64,
    /// The countdown moves; otherwise its fill stands still.
    pub running: bool,
    /// The label of the following episode.
    pub episode: String,
    /// The button was not on screen before: a screen reader hears of it.
    pub appeared: bool,
}

/// Something the app does now.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect<L> {
    /// Shows, changes or removes the skip button.
    Skip {
        shown: SkipShown,
        /// Whole seconds until the automatic skip.
        auto_in_secs: Option<u64>,
        /// The button was not on screen before: a screen reader hears of it.
        appeared: bool,
    },
    /// Shows, changes or removes the next-episode button.
    Next(Option<NextButton>),
    /// Seeks in this load; nothing happens when another file is open by then.
    Seek {
        load: L,
        target: f64,
    },
    /// Plays the file after this load, unless another file is open by then. `at_end`: this one ended.
    PlayNext {
        load: L,
        at_end: bool,
    },
    /// The question that held the end of the file on the TV was answered: the app does what it does when a
    /// cast file ends.
    CastNext,
    /// Asks the player for this fraction of the user's volume (1: the user's volume).
    FadeGain(f64),
    Pause,
    /// Closes the player.
    Close,
    /// Shows the question before suspend or shutdown. Its answer comes back with this `id`, through
    /// [`super::SeriesSession::power_answered`]; a dialog that cannot be shown answers `Cancelled`.
    AskPower {
        id: u64,
        action: SleepAction,
        seconds: u32,
    },
    /// The seconds left, for the text of the open question.
    PowerSeconds {
        action: SleepAction,
        seconds: u32,
    },
    /// Closes the question from the app: without a button pressed by then it reads as withdrawn
    /// (`sleep::read_power_answer`).
    ClosePower {
        id: u64,
    },
    /// Saves what a computer that goes down would lose, then suspends or shuts down. A failure is shown as
    /// [`Notice::PowerFailed`].
    RunPower(SleepAction),
    Notice(Notice),
}
