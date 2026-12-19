//! One translation on its own thread: read the subtitles to translate, make sure the local engine
//! and model are installed, then translate from the playback position onwards, ten lines at a time,
//! into a second cache entry that the window shows as a track. Like the generation it never touches
//! mpv; it only sends [`TranslateEvent`]s.

mod backend;
mod config;
mod run;
mod session;
mod text;

pub use config::*;
pub use text::*;



use super::{TOutcome, install};
































#[cfg(test)]
mod tests;
