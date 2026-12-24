//! Remux and Convert: a live MPEG-TS stream made by `ffmpeg`.
//!
//! * [`EncoderCaps::probe`] tests every hardware encoder once with a tiny encode.
//! * [`FfmpegArgs::build`] turns a [`CastPlan`] into an `ffmpeg` command line (pure, unit tested).
//! * [`estimate_len`] gives the `Content-Length` of the stream, which is not known in advance.
//! * [`FfmpegSource`] is the [`LiveSource`] the HTTP server calls on every request: it starts `ffmpeg` at the
//!   requested time and kills it when the TV closes the connection.
//!
//! Why the stream looks the way it does (decided with a trial on an LG webOS TV): MPEG-TS over HTTP with an
//! estimated length and `206` answers; the TV asks for a byte, the server maps it linearly to a time and
//! restarts `ffmpeg` there with `-ss <t> -i ... -copyts`, so the TV shows the right time. Timestamps are kept
//! (`-copyts`), so burnt-in subtitles, read at the same original times, stay in sync after a seek.
//!
//! ## HDR to SDR
//! This FFmpeg build has no `zscale`, `libplacebo` or `tonemap_opencl`. `vpp_amf` (AMD video processor)
//! converts the transfer curve and colors from PQ/BT.2020 to BT.709 (checked on a PQ ramp: blacks and mid
//! tones come out as they should), but it clips the highlights instead of rolling them off. It is used on AMD
//! (`Reason::HdrToneMapClipped`). With any other encoder the frames are only re-tagged BT.709 and look flat
//! (`Reason::HdrToneMapFlat`).
//!
//! ## Linux
//! The same command lines run with the system `ffmpeg` (or the Flatpak's `/app/bin/ffmpeg`). Decoding and
//! the GPU pipeline follow the encoder instead of D3D11 (`Host`): VA-API keeps the frames on the GPU
//! (`scale_vaapi`, and `tonemap_vaapi` for HDR to SDR where the driver has it, Intel; elsewhere the safe
//! pipeline takes over with the flat conversion), and the software encoders (`libx264`, `libopenh264`,
//! H.264 only) decode on the CPU and take `yuv420p`. Auto quality stops at 720p with a software encoder.

use std::collections::HashSet;
use std::ffi::OsString;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use super::http::LiveSource;
use super::media::{AudioCodec, CastMedia, Hdr, SubtitleStream, VideoCodec};
use super::plan::{
    AudioAction, CastError, CastPlan, EncoderCaps, HwEncoder, HwSupport, OutAudio, OutVideo,
    SubAction, VideoAction,
};
use crate::common::process::run_capture;

/// MIME type of a live video stream (MPEG-TS).
pub const MIME_VIDEO: &str = "video/mpeg";
/// MIME type of a live audio stream (AAC in ADTS).
pub const MIME_AUDIO: &str = "audio/vnd.dlna.adts";

/// Longest a probe encode may take.
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
/// Output AAC bitrate (stereo).
const AAC_BPS: u64 = 192_000;
/// Output AC-3 bitrate (5.1).
const AC3_BPS: u64 = 448_000;
/// HEVC needs this share of the H.264 bitrate for the same quality.
const HEVC_FACTOR: f64 = 0.6;
/// Share of the estimate added to the stream length for the MPEG-TS packaging of a copied video.
const REMUX_MARGIN: f64 = 1.08;
/// Margin of the estimate of a converted stream. A hardware encoder in CBR overshoots its target by a few
/// percent (measured: 8 Mb/s AMF gave 8.4 Mb/s of video plus 3 % of TS packaging on a 30 s clip), and a
/// stream longer than its `Content-Length` loses its end on the TV.
const CONVERT_MARGIN: f64 = 1.15;
/// Duration assumed when the file does not tell (3 hours).
const UNKNOWN_DURATION: f64 = 3.0 * 3600.0;
/// Bytes per second assumed for a copied video of unknown size (25 Mb/s).
const UNKNOWN_COPY_BYTES_PER_SEC: f64 = 25_000_000.0 / 8.0;

mod args;
mod estimate;
mod probe;
mod source;

pub use args::*;
pub use estimate::*;
pub(crate) use probe::parse_encoder_list;
use probe::*;
pub use source::*;

#[cfg(test)]
mod tests;
