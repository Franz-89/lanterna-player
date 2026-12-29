//! 360 degree video: projection types and detection of spherical metadata in the container.
//!
//! mpv (0.42, checked) exposes only the stereo layout (`video-params/stereo-in`) and nothing about
//! the projection or the pose, so the container is parsed here, reading only what is needed:
//!
//! - MP4/MOV: Spherical Video V2 (`st3d`, `sv3d` > `svhd`/`proj` > `prhd` + `equi`/`cbmp`/`mshp`) in
//!   the video sample entry, and Google's V1 (`uuid` box with a `GSpherical` XMP packet in the `trak`).
//!   Boxes are walked by header with seeks, so a `moov` at the end of a large file costs a handful
//!   of small reads, not a scan.
//! - Matroska/WebM: `Video` > `StereoMode` and `Projection` (type, private data, pose), found through
//!   the first `Tracks` element (or the `SeekHead` when the clusters come first).
//! - Insta360 `.insv` / `.lrv`: always a dual fisheye ([`ProjectionKind::DualFisheye`]), the lens
//!   geometry built from the calibration in the trailer ([`crate::video360::insta360`], [`DualFisheye`]).
//! - GoPro MAX `.360`: an equi-angular cubemap in two video tracks ([`ProjectionKind::Eac`], found
//!   by content: [`crate::video360::gopro`]).
//!
//! Every read is bounded and every length is checked: truncated or garbage files give `None`, never
//! a panic. [`detect`] is the entry point; files with other extensions are skipped without opening.

use std::fs::File;
use std::io::{Read, Seek};
use std::path::Path;

use crate::video360::{alignment, dji, gopro, insta360};

mod detection;
mod fisheye;
pub(crate) mod matroska;
mod mp4;
mod picture;
mod types;
mod xmp;

pub use crate::video360::alignment::{level_rotation, level_track, motion_in_view};
pub use detection::*;
use matroska::*;
pub(crate) use mp4::*;
pub use types::*;

#[cfg(test)]
pub(crate) mod picture_tests;
#[cfg(test)]
mod tests;
