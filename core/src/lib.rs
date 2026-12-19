//! Lanterna core: everything of the player that is not drawing.
//!
//! `unsafe` code is confined to the [`mpv`] module.

#![deny(unsafe_code)]

pub mod cast;
mod common;
mod engine;
pub mod error;
mod library;
mod media;
pub mod settings;
pub mod speech;
mod video360;

// Old public paths of the modules that now live in feature folders. Phase 2 of the review removes
// these re-exports and updates the apps to the new paths.
pub use engine::{mpv, player};
pub use library::{playlist, recent, recent_tracker, resume};
pub use media::{commands, formats, thumbnails, tracks};
pub use video360::{dji, horizon, insta360, look, projection, view360};

pub use common::{components, text, time_format};
#[cfg(feature = "https-download")]
pub use common::download;
use common::util;
pub use common::window_geometry;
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
