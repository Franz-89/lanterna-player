//! Lanterna core: everything of the player that is not drawing.
//!
//! `unsafe` code is denied by default: the few modules that call a C or graphics API allow it
//! themselves.

#![deny(unsafe_code)]

pub mod cast;
pub mod common;
pub mod controls;
pub mod convert;
pub mod engine;
pub mod error;
pub mod gl_pass;
pub mod image;
pub mod input;
pub mod library;
pub mod media;
pub mod menu;
pub mod model3d;
pub mod panels;
pub mod settings;
pub mod speech;
pub mod subtitles;
pub mod theme;
pub mod transcript;
pub mod video360;

/// The named mutex of a Windows session that a command of the command line holds while it works.
pub const CLI_WORKING_MUTEX: &str = r"Local\Lanterna.Cli";

pub use cast::{CastController, CastListener, CastSource, ControllerConfig};
pub use cast::{
    CastError, CastMedia, CastMode, CastPlan, CastPrefs, DeviceProfile, EncoderCaps,
    decide as decide_cast,
};
pub use cast::{CastServer, LiveSource, ServerConfig, SidecarSub, local_ip_towards};
pub use cast::{CastSession, DlnaError, Renderer, RendererInfo, SessionListener, TransportState};
pub use engine::player::{
    Chapter, DeviceStep, DeviceWatch, EditEnd, EditSave, EditStart, EditState, EndReason,
    HostSubtitleLine, HostSubtitles, ImageDetails, MediaInfo, ModelDetails, ModelView,
    ModelViewState, PlaybackState, Player, PlayerConfig, PlayerListener, RenderHost, SeekPrecision,
    Still, VOLUME_MAX, VOLUME_NORMAL, VolumeChange, mute_locked, step_volume,
    subtitle_pos_for_inset, volume_change, volume_limit, volume_locked, volume_unmutes,
};
pub use error::{CoreError, OpenFailure, Result};
pub use image::{HdrScreen, ImageFormat, ImageViewState, InfoField, InfoRow, InfoValue};
pub use library::playlist::{AbLoop, FolderPlaylist, Repeat};
pub use library::recent::{RecentEntry, RecentList, same_recent_file};
pub use library::resume::{FilePrefs, ResumeRules, ResumeStore, SubtitleTrackChoice};
pub use media::formats::MediaKind;
pub use media::profile::MediaProfile;
pub use media::thumbnails::ThumbnailGenerator;
pub use media::tracks::{Track, TrackChoice, TrackKind, TrackPrefs, choose_tracks};
pub use settings::{
    Dirs, Settings, SkipMode, SubtitleMode, SubtitleSize, WindowGeometry, default_dirs, os_language,
};
pub use video360::gopro::EacLayout;
pub use video360::projection::{
    DualFisheye, FisheyeLens, Projection, ProjectionKind, ProjectionOverride, ProjectionSource,
    StereoLayout,
};
pub use video360::view360::{FOV_DEFAULT, FOV_MAX, FOV_MIN, PITCH_LIMIT, ViewState};
