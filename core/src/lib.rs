//! Lanterna core: everything of the player that is not drawing.
//!
//! `unsafe` code is confined to the [`mpv`] module.

#![deny(unsafe_code)]

pub mod error;
pub mod mpv;
pub mod player;
pub mod playlist;
pub mod resume;
pub mod settings;
pub mod thumbnails;
pub mod tracks;
mod util;

pub use error::{CoreError, Result};
pub use player::{
    Chapter, EndReason, MediaInfo, PlaybackState, Player, PlayerConfig, PlayerListener, RenderHost, SeekPrecision,
};
pub use playlist::FolderPlaylist;
pub use resume::{ResumeRules, ResumeStore};
pub use settings::{Dirs, Settings, SubtitleMode, WindowGeometry, default_dirs, os_language};
pub use thumbnails::ThumbnailGenerator;
pub use tracks::{Track, TrackChoice, TrackKind, TrackPrefs, choose_tracks};
