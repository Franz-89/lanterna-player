//! Chapter navigation shared with the other apps: which chapter a time is in, where a chapter jump
//! goes and which title is worth showing.

use lanterna_core as lc;

/// The chapter containing `secs` (the last one starting at or before it), or `None` before the first.
#[uniffi::export]
pub fn chapter_index_at(starts: Vec<f64>, secs: f64) -> Option<u32> {
    lc::media::chapters::index_at(&starts, secs).map(|i| i as u32)
}

/// The chapter playing at `position` (a hair early counts as inside; the first one before it starts), or
/// `None` when there are no chapters.
#[uniffi::export]
pub fn chapter_playing_at(starts: Vec<f64>, position: f64) -> Option<u32> {
    lc::media::chapters::playing_at(&starts, position).map(|i| i as u32)
}

/// The chapter a next or previous jump goes to, or `None` when there is none. Going back more than
/// 3 s into a chapter restarts it instead of going to the previous one.
#[uniffi::export]
pub fn chapter_step_target(starts: Vec<f64>, position: f64, forward: bool) -> Option<u32> {
    lc::media::chapters::step_target(&starts, position, forward).map(|i| i as u32)
}

/// The chapter title as it should be shown (trimmed), or `None` when it says nothing and the apps show
/// "Chapter N" instead.
#[uniffi::export]
pub fn chapter_shown_title(title: String) -> Option<String> {
    lc::media::chapters::shown_title(&title).map(str::to_owned)
}
