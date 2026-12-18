//! Lanterna core: everything of the player that is not drawing.
//!
//! `unsafe` code is confined to the [`mpv`] module.

#![deny(unsafe_code)]

pub mod cast;
pub mod dji;
pub mod error;
pub mod formats;
pub mod horizon;
pub mod insta360;
mod insta360_open;
mod insta360_speed;
pub mod mpv;
pub mod player;
pub mod playlist;
pub mod projection;
pub mod recent;
pub mod resume;
pub mod settings;
pub mod speech;
pub mod thumbnails;
pub mod tracks;
pub mod view360;
mod util;

pub use cast::{CastSession, DlnaError, Renderer, RendererInfo, SessionListener, TransportState};
pub use cast::{CastController, CastListener, CastSource, ControllerConfig};
pub use cast::{CastServer, LiveSource, ServerConfig, SidecarSub, local_ip_towards};
pub use cast::{CastError, CastMedia, CastMode, CastPlan, CastPrefs, DeviceProfile, EncoderCaps, decide as decide_cast};
pub use error::{CoreError, Result};
pub use formats::MediaKind;
pub use player::{
    Chapter, EndReason, MediaInfo, PlaybackState, Player, PlayerConfig, PlayerListener, RenderHost, SeekPrecision,
};
pub use playlist::{FolderPlaylist, Repeat};
pub use projection::{DualFisheye, FisheyeLens, Projection, ProjectionKind, ProjectionOverride, ProjectionSource, StereoLayout};
pub use recent::{RecentEntry, RecentList, same_recent_file};
pub use resume::{FilePrefs, ResumeRules, ResumeStore, SubtitleTrackChoice};
pub use settings::{Dirs, Settings, SubtitleMode, SubtitleSize, WindowGeometry, default_dirs, os_language};
pub use thumbnails::ThumbnailGenerator;
pub use tracks::{Track, TrackChoice, TrackKind, TrackPrefs, choose_tracks};
pub use view360::{FOV_DEFAULT, FOV_MAX, FOV_MIN, PITCH_LIMIT, ViewState};
