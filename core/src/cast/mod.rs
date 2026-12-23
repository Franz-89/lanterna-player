//! Casting compatibility table: decides, for a file and a target TV, whether the file is sent as it
//! is ([`CastMode::Direct`]), remuxed ([`CastMode::Remux`]) or converted ([`CastMode::Convert`]).
//!
//! Everything here is pure logic over plain data, so it can be tested without a TV or a GPU.

pub use crate::common::process::children;
pub mod controller;
pub mod device;
pub mod discovery;
pub mod hls;
pub mod http;
#[cfg(unix)]
pub mod interfaces;
pub mod jobs;
pub mod machine;
pub mod media;
pub mod plan;
pub mod session;
pub mod transcode;

pub use controller::{
    CastController, CastListener, CastSource, Closed, ControllerConfig, FfmpegObserver,
};
pub use device::{DeviceProfile, VideoCap};
pub use http::{CastServer, LiveSource, ServerConfig, SidecarSub, local_ip_towards};
pub use media::{
    AudioCodec, AudioStream, CastMedia, Container, Hdr, SubCodec, SubtitleStream, VideoCodec,
    VideoStream,
};
pub use plan::{
    AudioAction, CastError, CastMode, CastPlan, CastPrefs, EncoderCaps, HwEncoder, HwSupport,
    OutAudio, OutVideo, Quality, Reason, SubAction, VideoAction, decide,
};
pub use transcode::{FfmpegArgs, FfmpegSource, OpenInfo, Pipeline, estimate_len, video_bitrate};

pub mod dlna;

pub use dlna::{
    CastSession, Command as CastCommand, CommandKind as CastCommandKind, DidlClass, DidlItem,
    Discovered, DlnaError, PositionInfo, Renderer, RendererInfo, SessionListener, TransportState,
};
