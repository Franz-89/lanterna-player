//! Spatial (MV-HEVC) video: a player that cannot show the second eye plays the base view, flat and
//! at the picture's own size, and the pair is not mistaken for a 360 or side-by-side video.
//!
//! The samples are not in the repository: point `LANTERNA_SAMPLES` at a folder holding
//! `multiview.mov` and `pico-mv-hevc.mp4` (Apple-style two-view HEVC clips); without them the test skips.

use crate::common::mpv::run_mpv;
use crate::common::paths::sample;
use crate::common::paths::sample_or_skip;
use crate::support::*;
use lanterna_core::engine::mpv::MpvLib;
use lanterna_core::{ProjectionKind, StereoLayout, ThumbnailGenerator};

#[test]
fn a_two_view_hevc_file_plays_its_base_view_flat_and_whole() {
    let files = [
        ("multiview.mov", (1920, 1080)),
        ("pico-mv-hevc.mp4", (2048, 1536)),
    ];
    if files.iter().any(|(name, _)| !sample_or_skip(name, true)) {
        return;
    }
    run_mpv(90, move |dll| {
        for (name, (width, height)) in files {
            let path = sample(name, true);
            assert_eq!(
                lanterna_core::video360::projection::detect(&path),
                None,
                "{name} is not 360 video"
            );
            let f = start(&dll, |_| {});
            f.player.open(&path).unwrap();
            wait_for(30, "loaded", || !f.rec.loaded.lock().unwrap().is_empty());
            let info = f.rec.loaded.lock().unwrap().last().unwrap().clone();
            // One view's size, not two views side by side or on top of each other.
            assert_eq!(
                (info.video_width, info.video_height),
                (width, height),
                "{name}"
            );
            assert_eq!(info.projection.kind, ProjectionKind::Flat, "{name}");
            assert_eq!(info.projection.stereo, StereoLayout::Mono, "{name}");
            assert!(f.rec.errors.lock().unwrap().is_empty(), "{name}");
            let thumbs = tempfile::tempdir().unwrap();
            let generator =
                ThumbnailGenerator::new(MpvLib::load(&dll).unwrap(), thumbs.path()).unwrap();
            let thumb = generator.thumbnail_at(&path, 0.0).unwrap();
            assert!(std::fs::metadata(thumb).unwrap().len() > 0, "{name}");
        }
    });
}
