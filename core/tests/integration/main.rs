//! Integration tests against the real libmpv. Skipped (with a message) when the DLL is missing.
//! Every test runs under a timeout and tests are serialised so timing stays predictable. The tests live in
//! feature files that share the helpers of `support` and of `tests/common`; they build as one test target.

#[path = "../common/mod.rs"]
mod common;

mod gopro_max;
mod image;
mod insta360;
mod motion;
mod panorama;
mod passthrough;
mod phone_remote;
mod playback;
mod playlist;
mod projection;
mod render;
mod resume;
mod spatial;
mod split;
#[cfg(target_os = "macos")]
mod still;
mod support;
mod tracks_and_settings;
