//! Media files: which formats the player opens, their audio and subtitle tracks, thumbnails.

pub mod address;
pub mod avchd;
pub mod chapters;
pub mod commands;
pub mod encoders;
pub mod file_end;
pub mod formats;
pub mod intro;
pub mod log_video;
pub mod next_episode;
pub mod now_playing;
pub mod profile;
pub mod prompts;
pub mod series_session;
pub mod skip;
pub mod sleep;
pub(crate) mod split;
pub mod thumbnails;
pub mod tracks;
pub mod volume_fade;
