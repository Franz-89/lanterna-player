//! Insta360 `.insv` / `.lrv` files: trailer metadata, lens calibration and lens layout.
//!
//! An `.insv` is an ordinary MP4 followed by a proprietary trailer. This module reads the little that
//! is needed to show the file as a 360-degree panorama: the camera model, the per-lens calibration
//! string and how the two lenses are stored (two files, two tracks, or both circles side by side).
//!
//! Trailer layout (the format is documented by the MIT/Apache-2.0 `telemetry-parser` project by
//! Adrian Eddy, `src/insta360/`, which was used as a reference; this is an independent
//! implementation):
//!
//! ```text
//! ... records ... | 32 bytes padding | u32 LE trailer length | u32 LE version | 32-byte ASCII magic
//! ```
//!
//! The trailer length covers the whole trailer including these 72 footer bytes. Each record is
//! followed (not preceded) by a 6-byte descriptor `format u8, id u8, size u32 LE`, so the records are
//! walked backwards from the footer. Record id 1 is the metadata, a protobuf message
//! (format 1) with string fields 1 = serial number, 2 = camera type ("Insta360 X3"),
//! 3 = firmware, 5 = text calibration (see [`parse_calibration`]), 26 = file group info
//! (`type`, `index`, `identify`), 27 = `window_crop_info`, 47 = `fov_type`, 54 = `offset_v3` unified-camera-model
//! calibration (see [`parse_offset_v3`]), 57 = `focus_sensor`, 58 = `expect_output_type`;
//! record id 3 holds the motion sensor.
//!
//! Nothing here can fail loudly: every reader returns `None` on garbage, truncated or oversized
//! input, and the amount read is bounded (a trailer read takes at most 8 MiB: a 1 MiB metadata record plus two 3 MiB scan windows).
//!
//! [`read_up`] also reads the start of the motion sensor record (id 3) to find which way is up when
//! the recording started; it is separate from [`inspect`] because it reads more (about 1 MiB at
//! most) and only the projection detection, off the UI thread, needs it. [`read_motion`] reads the
//! whole record, gyroscope included, for the continuous levelling ([`crate::video360::horizon`]).

use std::fs::File;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use crate::common::binary::bmff::{BoxHdr, Walk, children, find_moov, track_entry};
use crate::common::binary::read_at;

/// Magic closing every Insta360 trailer.
const MAGIC: &[u8; 32] = b"8db42d694ccc418790edff439fe026bf";
/// Padding (32) + length (4) + version (4) + magic (32).
const FOOTER_LEN: u64 = 72;
/// Largest trailer accepted.
const MAX_TRAILER: u64 = 256 * 1024 * 1024;
/// Largest metadata record read.
const MAX_METADATA: u64 = 1024 * 1024;
/// Records walked at most (one per record type).
const MAX_RECORDS: usize = 256;
/// Bytes read from each end of the trailer by the fallback scan.
const SCAN_WINDOW: u64 = 3 * 1024 * 1024;
/// Record id of the metadata protobuf.
const RECORD_METADATA: u8 = 1;

/// Per-lens calibration: the lens circle (radius and centre, pixels) and three angles (degrees).
///
/// In the string the radius comes FIRST, then the centre: `radius_cx_cy_a1_a2_a3`. This was established
/// on the real files: the centres of the more detailed lens model that the same trailers carry (the
/// `2_<xi>_<fx>_<fy>_<cx>_<cy>_...` variant) equal the second and third numbers, and lens 1's second
/// number is offset by the lens side (`eq_height`): the sensor space holds the two lens images side by
/// side, lens 1 on the right. See [`crate::video360::projection::DualFisheye::from_calibration`] for the angles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LensCalibration {
    pub radius: f64,
    pub cx: f64,
    pub cy: f64,
    pub angles: [f64; 3],
}

/// The calibration string of a clip.
#[derive(Debug, Clone, PartialEq)]
pub struct Calibration {
    /// Raw sensor-space values as written in the file.
    pub lenses: [LensCalibration; 2],
    pub eq_width: u32,
    pub eq_height: u32,
}

/// Per-lens unified camera model (Mei) calibration from `offset_v3` (metadata field 54).
///
/// Each lens carries 19 underscore-separated fields in the string:
/// `xi_fx_fy_cx_cy_a1_a2_a3_tx_ty_tz_k1_k2_k3_p1_p2_eqW_eqH_id`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OffsetV3Lens {
    /// Unified camera model mirror parameter (`xi`).
    pub xi: f64,
    pub fx: f64,
    pub fy: f64,
    pub cx: f64,
    pub cy: f64,
    pub angles: [f64; 3],
    pub translation: [f64; 3],
    /// Radial distortion `[k1, k2, k3]`.
    pub k: [f64; 3],
    /// Tangential distortion `[p1, p2]`.
    pub p: [f64; 2],
}

/// The `offset_v3` calibration string of a clip (metadata field 54).
#[derive(Debug, Clone, PartialEq)]
pub struct OffsetV3Calibration {
    pub lenses: [OffsetV3Lens; 2],
    pub eq_width: u32,
    pub eq_height: u32,
}

/// Grouping metadata for split or paired recordings (`file_group_info`, metadata field 26).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileGroupInfo {
    pub kind: u32,
    pub index: u32,
    /// Group / first-part identifier when the camera sets one (`None` on single-part clips).
    pub identify: Option<String>,
}

/// Sensor window dimensions in pixels (`window_crop_info`, metadata field 27).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowCrop {
    pub source_width: u32,
    pub source_height: u32,
    pub cropped_width: u32,
    pub cropped_height: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrailerInfo {
    pub model: Option<String>,
    pub calibration: Option<Calibration>,
    /// Detailed per-lens distortion calibration (`offset_v3`, metadata field 54), when present.
    pub offset_v3: Option<OffsetV3Calibration>,
    /// Multi-part / paired recording grouping (`file_group_info`, metadata field 26).
    pub file_group: Option<FileGroupInfo>,
    /// Full and cropped sensor dimensions (`window_crop_info`, metadata field 27).
    pub window_crop: Option<WindowCrop>,
    /// Lens field-of-view mode (`fov_type`, metadata field 47).
    pub fov_type: Option<u32>,
    /// Active sensor selection (`focusSensor`, metadata field 57: 1 = front, 2 = rear, 3 = all).
    pub focus_sensor: Option<u32>,
    /// Recording / stitch output mode (`expectOutputType`, metadata field 58: 0 = default,
    /// 1 = insta_pano, 2 = multi_camera, 3 = one_take).
    pub expect_output_type: Option<u32>,
    pub version: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Layout {
    /// Two files, one lens each. `twin` is the other file of the pair (exists on disk), or `None` if missing.
    ///
    /// `primary` is always the `_00_` file when it exists. When the user opened the `_10_` file and its
    /// `_00_` partner is missing, `primary` is the opened file and `twin` is `None`.
    PairOfFiles {
        primary: PathBuf,
        twin: Option<PathBuf>,
    },
    /// One file with two video tracks (one lens each).
    TwoTracks,
    /// One video track holding both circles side by side (LRV preview).
    SideBySide,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VideoTrack {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InsvInfo {
    pub layout: Layout,
    /// Read from the primary (`_00_`) file.
    pub trailer: Option<TrailerInfo>,
    /// Of the opened file, in file order, excluding cover/thumbnail tracks (mjpeg/png sample entries).
    pub video_tracks: Vec<VideoTrack>,
    /// The opened file (or the primary, for a pair) has an audio (`soun`) track.
    pub has_audio: bool,
}

impl Calibration {
    /// The calibration of `lens` (0 or 1) for an encoded video whose lens image is `video_side` pixels
    /// square: [`Calibration::in_own_image`] scaled by `video_side / eq_height`. Angles are not
    /// scaled. A `lens` above 1 is treated as 1.
    pub fn scaled(&self, lens: usize, video_side: u32) -> LensCalibration {
        let l = self.in_own_image(lens);
        let s = f64::from(video_side) / f64::from(self.eq_height);
        LensCalibration {
            radius: l.radius * s,
            cx: l.cx * s,
            cy: l.cy * s,
            angles: l.angles,
        }
    }

    /// The calibration of `lens` (0 or 1; above 1 is treated as 1) in the coordinates of the lens's
    /// own `eq_height` square video image. In the sensor space the lens images sit side by side,
    /// each `eq_width / 2` wide: usually square, but 8000 x 6000 on the X4, whose video keeps the
    /// centred square. So lens 1's `cx` loses one lens width and, when the images are wider than
    /// high, both lose half the surplus width. The one place that knows about those offsets.
    pub fn in_own_image(&self, lens: usize) -> LensCalibration {
        let lens = lens.min(1);
        let l = self.lenses[lens];
        let (width, side) = (f64::from(self.eq_width) / 2.0, f64::from(self.eq_height));
        let shift = if width > side {
            lens as f64 * width + (width - side) / 2.0
        } else {
            lens as f64 * side
        };
        LensCalibration {
            cx: l.cx - shift,
            ..l
        }
    }
}

mod motion;
mod naming;
pub(crate) mod open;
pub(crate) mod speed;
mod tracks;
mod trailer;

pub use motion::*;
pub use naming::*;
pub use tracks::*;
pub use trailer::*;

#[cfg(test)]
pub(crate) mod tests;
