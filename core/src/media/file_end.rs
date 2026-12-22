//! What the end of a file means for the playlist, when the series features have a say. Pure rule;
//! the apps start the file.

/// What the end of a file means for the playlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileEnd {
    /// The next file was started.
    Advanced,
    /// Playback stays at the end: the timer ran out or the next episode was cancelled.
    Stop,
    /// Nothing from this feature; the usual end-of-file rules apply.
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
}

/// The order of the checks matters: a stopped sleep timer or an open panel stop everything; a
/// countdown that ran out starts the next file; a cancelled next episode stops; in
/// picture-in-picture, where no countdown shows, the next episode starts at the real end when
/// the countdown would have been allowed; the sleep timer "end of playlist" plays on to the last
/// file.
pub fn decide_file_end(f: FileEndFacts) -> FileEnd {
    if f.sleep_stopped || f.overlay_held {
        return FileEnd::Stop;
    }
    if f.next_finished_at_end {
        return FileEnd::Advanced;
    }
    if f.next_cancelled {
        return FileEnd::Stop;
    }
    if f.in_pip && f.autoplay_eligible && !f.next_started {
        return FileEnd::Advanced;
    }
    if f.sleep_plays_through && !f.is_last {
        return FileEnd::Advanced;
    }
    FileEnd::Continue
}

#[cfg(test)]
mod tests;
