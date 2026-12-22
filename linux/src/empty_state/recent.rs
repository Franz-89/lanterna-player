//! Recent files: the rules that decide what the start screen and the menu show, the tracking of
//! the playback progress of the open file, and the worker thread that keeps `recent.json`
//! (the thread is the core's); nothing here knows about GTK.

use std::path::{Path, PathBuf};

use lanterna_core::library::recent::{ContinuePolicy, continue_position};
use lanterna_core::RecentEntry;

pub use lanterna_core::library::recent::progress;

/// The name a recent file is listed under.
pub fn recent_name(path: &Path) -> String {
    lanterna_core::media::address::display_name(path)
}

/// Where "Continue watching" resumes the entry; `None` when it starts from the beginning.
pub fn resume_position(entry: &RecentEntry) -> Option<f64> {
    continue_position(entry, ContinuePolicy::default())
}

/// Key of a row's thumbnail: the file and the position it shows, so a moved entry gets a new image.
pub fn thumb_key(entry: &RecentEntry) -> (PathBuf, u64) {
    (
        entry.path.clone(),
        resume_position(entry).unwrap_or(0.0).to_bits(),
    )
}

/// The rows of "Continue watching": unfinished files, newest first.
pub fn continue_entries(entries: &[RecentEntry]) -> Vec<RecentEntry> {
    lanterna_core::library::recent::continue_entries(entries, ContinuePolicy::default())
}

pub use lanterna_core::library::recent_tracker::{Progress, RecentTracker as Tracker};

pub use lanterna_core::library::recent_worker::{Request, Worker, now};

#[cfg(test)]
mod tests;
