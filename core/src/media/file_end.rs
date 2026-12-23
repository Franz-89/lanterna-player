//! What the end of a file means for the playlist: the sleep timer, the next episode of a series and
//! the files that were chosen together have a say. Pure rule;
//! the apps start the file.

use crate::library::playlist::Repeat;

/// What the end of a file means for the playlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileEnd {
    /// The next file was started.
    Advanced,
    /// Playback stays at the end: the timer ran out or the next episode was cancelled.
    Stop,
    /// The next file is due, but a question about this one is on screen: ask again, with
    /// [`FileEndFacts::held`], once it is answered.
    Wait,
    /// Nothing follows: the file stays at its end.
    Continue,
}

/// What the apps know at the end of a file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FileEndFacts {
    /// The sleep timer ran out and its pause is on its way or lasts.
    pub sleep_stopped: bool,
    /// A panel is open while the countdown runs or was due.
    pub overlay_held: bool,
    /// The countdown was still running when the file ended.
    pub next_finished_at_end: bool,
    /// The user cancelled the next episode.
    pub next_cancelled: bool,
    /// The sleep timer lets the playlist play through to its last file.
    pub sleep_plays_through: bool,
    /// The file is the last one a step forward can reach.
    pub is_last: bool,
    /// The window is picture-in-picture.
    pub in_pip: bool,
    /// The countdown would have been allowed in the normal window (see `autoplay_eligible`).
    pub autoplay_eligible: bool,
    /// The next episode was already started for this file.
    pub next_started: bool,
    /// The playlist is a selection (`FolderPlaylist::is_selection`).
    pub selection: bool,
    pub repeat: Repeat,
    /// A step forward reaches a file with the repeat mode as it is (`playlist::can_step`).
    pub can_step: bool,
    /// A modal question about the open file waits for its answer (the consent to a download or a
    /// translation, the deletion of the models: `speech::Controller::asks`). A panel is no question.
    pub question_open: bool,
    /// This end was held by a question ([`FileEnd::Wait`]).
    pub held: bool,
}

/// The order of the checks matters: a stopped sleep timer or an open panel stop everything, then a
/// cancelled next episode, unless its countdown ran out. When the next file is due it starts, or waits
/// for the answer to an open question, which would lose its file.
pub fn decide_file_end(f: FileEndFacts) -> FileEnd {
    if f.sleep_stopped || f.overlay_held {
        return FileEnd::Stop;
    }
    if f.next_cancelled && !f.next_finished_at_end {
        return FileEnd::Stop;
    }
    match (next_is_due(f), f.question_open) {
        (true, false) => FileEnd::Advanced,
        (true, true) => FileEnd::Wait,
        (false, _) => FileEnd::Continue,
    }
}

/// The next file is due when a countdown ran out; at the real end of an episode where no countdown shows
/// (picture-in-picture, an open question) but was allowed; when the sleep timer "end of playlist" plays
/// on to the last file; when the folder repeats; and after each file of a selection but the last. A
/// file that repeats never gives way to the next of its selection.
fn next_is_due(f: FileEndFacts) -> bool {
    let no_countdown = f.in_pip || f.question_open;
    f.held
        || f.next_finished_at_end
        || (no_countdown && f.autoplay_eligible && !f.next_started)
        || (f.sleep_plays_through && !f.is_last)
        || (f.repeat == Repeat::Folder && f.can_step)
        || (f.selection && f.repeat == Repeat::Off && !f.is_last && !f.next_started)
}

/// The same when the file ended on a TV. No countdown shows while casting and a single file ends
/// there as it always does, so only a selection goes on; the app then casts its next file to that TV.
/// `sleep_stopped` is also true when the timer waits for this end (`SleepTimer::waits_for_end`).
pub fn decide_tv_end(f: FileEndFacts) -> FileEnd {
    if !f.selection {
        return FileEnd::Continue;
    }
    decide_file_end(FileEndFacts {
        overlay_held: false,
        next_finished_at_end: false,
        sleep_plays_through: false,
        autoplay_eligible: false,
        ..f
    })
}

/// Whether an open panel keeps the next episode from starting at the end of a file: `next_due` when
/// its countdown runs or was due. The countdown cannot be cancelled behind the panel, so the file
/// stays; the next file of a selection starts with or without a countdown.
pub fn overlay_holds_next(overlay_open: bool, next_due: bool, selection: bool) -> bool {
    overlay_open && next_due && !selection
}

/// An end of file that waits for the answer to a question ([`FileEnd::Wait`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeldEnd {
    /// The file ended in the window.
    Here,
    /// The file ended on the TV; the player waits here, paused near its end.
    OnTv,
}

/// What a beat of the clock does with a held end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeldEndPlan {
    /// The question is still open.
    Keep,
    /// The user went on in another way (played the file again, started a cast): nothing follows.
    Forget,
    /// Answered: decide again, with [`FileEndFacts::held`].
    Decide,
}

/// `at_end`: the file is still open and at its end here. A new load forgets the held end by itself.
pub fn held_end_plan(
    held: HeldEnd,
    question_open: bool,
    at_end: bool,
    paused: bool,
    casting: bool,
) -> HeldEndPlan {
    let stays = match held {
        HeldEnd::Here => at_end,
        HeldEnd::OnTv => paused,
    };
    if casting || !stays {
        HeldEndPlan::Forget
    } else if question_open {
        HeldEndPlan::Keep
    } else {
        HeldEndPlan::Decide
    }
}

#[cfg(test)]
mod tests;
