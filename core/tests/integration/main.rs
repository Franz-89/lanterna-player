//! Integration tests against the real libmpv. Skipped (with a message) when the DLL is missing.
//! Every test runs under a timeout and tests are serialised so timing stays predictable. The tests live in
//! feature files that share the helpers of `support` and of `tests/common`; they build as one test target.

#[path = "../common/mod.rs"]
mod common;
#[path = "../common/heif.rs"]
mod heif_files;
#[allow(dead_code)]
#[path = "../common/icc.rs"]
mod icc;
// The builder is shared with the unit tests, which use more of it than this target.
#[allow(dead_code)]
#[path = "../common/ultra_hdr.rs"]
mod ultra_hdr;

mod blend;
mod edit;
mod gopro_max;
mod hdr;
mod heif;
mod image;
mod insta360;
mod model;
mod motion;
mod orientation;
mod panorama;
mod passthrough;
mod phone_remote;
mod playback;
mod playlist;
mod projection;
mod render;
mod resume;
mod rotation;
mod rotation_seek;
mod spatial;
mod split;
#[cfg(target_os = "macos")]
mod still;
mod support;
mod tracks_and_settings;
