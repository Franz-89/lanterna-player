//! DJI Osmo 360 `.osv` files: lens calibration and the camera's motion data.
//!
//! An `.osv` is an MP4 with one HEVC fisheye video track per lens, an audio track and, per lens,
//! a `djmd` data track (handler `meta`, name "CAM meta") whose samples are protobuf messages, one per
//! video frame (schema `dvtm_oq101.proto`; the format is documented by the MIT/Apache-2.0
//! `telemetry-parser` project by Adrian Eddy, `src/dji/`, which was used as a reference; this is an
//! independent implementation). Each sample is a `ProductMeta` with `ClipMeta` (1), `StreamMeta` (2)
//! and `FrameMeta` (3). Only the first sample carries the first two (about 6.7 KB, the later ones are
//! about 1 KB), so [`read_calibration`] reads one sample and [`read_motion`] one per frame.
//!
//! Nothing here can fail loudly: every reader returns `None` on garbage, truncated or oversized input,
//! and the amount read is bounded.
//!
//! # Lens calibration
//!
//! `PanoDewarpParams` holds 24 `DewarpParams` slots. Field `2n - 1` is the "slave" lens and `2n` the
//! "master" lens of pair `n`: (1,2) native refine, (3,4) native refine far, (5,6) lens guards, (7,8)
//! and (9,10) the waterproof housing above and under water, (11,12) native, then a ladder of
//! refine-far pairs up to (23,24). [`LensModel`] is one slot. The master lens is the front one (yaw
//! about 0), the slave looks backward (yaw about 180).
//!
//! Two schemas are known ([`Schema`]), chosen by the product name in `ClipMeta` (field 1, header
//! field 10), and only for an unknown name by the proto file name (header field 1):
//! - `dvtm_oq101` (product "Osmo 360" / "DJI Osmo360"): `PanoDewarpParams` is `StreamMeta` field 6,
//!   `extri_lens_mode` field 7, the IMU rate `ClipMeta` field 10. The master lens was recorded to
//!   video track 1, the slave to track 0.
//! - `wa530` / "Eagle 4" (products "Osmo 360 II", "Osmo 360 Air", "DJI Avata360"; the Osmo 360 II
//!   names its proto file "dvtm_OQ102.proto", which says nothing, so only the product name counts
//!   there): `PanoDewarpParams` is `StreamMeta` field 5, `extri_lens_mode` field 6, the IMU rate
//!   `ClipMeta` field 8 (a message holding the rate as field 1). The master lens is on video track
//!   0 (checked on a real Osmo 360 II clip: track 0 shows the road ahead) and the slave on track 1.
//!
//! Any other camera is not read. [`Calibration::lenses`] is always in track order.
//!
//! The model is `theta_d = theta * (1 + k1 theta^2 + ... + k5 theta^10)`, pixel = centre + `fx` *
//! `theta_d` * direction. `fy` (0.02% from `fx` on the sample) and the tangential terms (at most 2 px)
//! are not used. Checked on a real clip by matching the seam between the lenses: the gradient
//! mismatch in the overlap fell from 22.0 (nominal 200 degree lenses) to 14.1 with this calibration.
//!
//! # Motion data
//!
//! See [`read_motion`] for what the file stores and what it does not.

use std::fs::File;
use std::io::{Read, Seek};
use std::path::Path;

use crate::common::binary::bmff::{BoxHdr, Walk, children, find_moov, track_entry};
use crate::common::binary::bytes::be32;
use crate::common::binary::read_at;

/// Largest sample read (the first one is about 6.7 KB).
const MAX_SAMPLE: u64 = 1024 * 1024;
/// Samples (frames) read at most by [`read_motion`]: 11 hours at 25 fps.
const MAX_PACKETS: usize = 1 << 20;
/// `stsc` entries read at most.
const MAX_STSC: u64 = 65_536;
/// Slots in `PanoDewarpParams`.
const SLOTS: usize = 24;

mod calibration;
mod motion;
mod protobuf;
mod samples;

pub use calibration::*;
pub use motion::*;
use protobuf::*;
use samples::*;

#[cfg(test)]
mod tests;
