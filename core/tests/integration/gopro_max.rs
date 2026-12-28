//! GoPro MAX `.360` files: detection, the merged two-track picture, audio, joined chapters,
//! thumbnails. The samples are synthetic (tools/make-max-sample.py): the equirectangular test cube
//! converted into the two cubemap tracks, so N (red) is the front face.

use std::path::Path;

use crate::common::mpv::run_mpv;
use crate::common::paths::{sample, sample_or_skip};
use crate::insta360::jpeg_size;
use crate::support::*;
use lanterna_core::engine::mpv::MpvLib;
use lanterna_core::video360::gopro;
use lanterna_core::{
    EacLayout, ProjectionKind, ProjectionOverride, ProjectionSource, SeekPrecision, StereoLayout,
    ThumbnailGenerator, TrackKind,
};

const PART1: &str = "gopro-max/GS010001.360";
const PART2: &str = "gopro-max/GS020001.360";

#[test]
fn a_synthetic_max_file_is_detected_by_content_and_other_files_are_not() {
    if !sample_or_skip(PART1, true) {
        return;
    }
    let info = gopro::inspect(&sample(PART1, true)).expect("a MAX file");
    assert_eq!(info.layout.height, 1344);
    assert_eq!(info.stereo_audio(), Some(1));
    let p = lanterna_core::video360::projection::detect(&sample(PART1, true)).expect("detected");
    assert_eq!(
        (p.kind, p.source, p.yaw, p.pitch, p.roll),
        (
            ProjectionKind::Eac,
            ProjectionSource::Metadata,
            0.0,
            0.0,
            0.0
        )
    );
    assert!(p.is_360() && !p.is_unsupported());
    // A normal MP4, a two-track Insta360/DJI file and the same file under another name are not MAX files.
    for other in [
        "h264-1080p.mp4",
        "insta360/CAM_20990101000000_0001_D.OSV",
        "insta360/VID_20990101_000001_00_002.insv",
    ] {
        if sample_or_skip(other, true) {
            assert!(gopro::inspect(&sample(other, true)).is_none(), "{other}");
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let renamed = dir.path().join("clip.mp4");
    std::fs::copy(sample(PART1, true), &renamed).unwrap();
    assert!(gopro::inspect(&renamed).is_none());
    assert_ne!(
        lanterna_core::video360::projection::detect(&renamed).map(|p| p.kind),
        Some(ProjectionKind::Eac)
    );
}

fn assert_merged_picture(f: &Fixture) {
    wait_for(20, "first frame", || {
        f.player.mpv_property("video-out-params/w").is_ok()
    });
    let n = |k: &str| f.player.mpv_property(k).unwrap().parse::<i64>().unwrap();
    assert_eq!(
        (n("video-out-params/w"), n("video-out-params/h")),
        (8192, 1344)
    );
}

#[test]
fn a_max_file_plays_as_one_picture_with_the_stereo_audio() {
    if !sample_or_skip(PART1, true) {
        return;
    }
    run_mpv(60, |dll| {
        let f = start(&dll, |cfg| cfg.settings.hardware_decoding = false);
        f.player.set_paused(true).unwrap();
        // On its own: a copy with no chapter next to it.
        let dir = tempfile::tempdir().unwrap();
        let lone = dir.path().join("GS010001.360");
        std::fs::copy(sample(PART1, true), &lone).unwrap();
        f.player.open(&lone).unwrap();
        wait_for(20, "file loaded", || {
            !f.rec.loaded.lock().unwrap().is_empty()
        });
        let info = f.rec.loaded.lock().unwrap().last().unwrap().clone();
        assert_eq!(info.projection.kind, ProjectionKind::Eac);
        assert_eq!((info.video_width, info.video_height), (5248, 2624));
        assert!((info.duration - 6.0).abs() < 0.3, "{info:?}");
        assert_merged_picture(&f);
        f.player.set_paused(false).unwrap();
        wait_for(20, "audio output", || {
            f.player.mpv_property("audio-params/channel-count").is_ok()
        });
        // The stereo AAC track, not the four-channel one.
        assert_eq!(
            f.player.mpv_property("audio-params/channel-count").unwrap(),
            "2"
        );
        // The graph holds only the video, so audio tracks stay selectable like any file's, and
        // the stereo AAC track is the default.
        let graph = f.player.mpv_property("lavfi-complex").unwrap();
        assert!(!graph.contains("aid"), "{graph}");
        assert_eq!(f.player.mpv_property("aid").unwrap(), "1");
        wait_for(10, "the listener knows the audio track", || {
            f.player.state().audio_track == Some(1)
        });
        let info = f.rec.loaded.lock().unwrap().last().unwrap().clone();
        assert_eq!(
            info.tracks
                .iter()
                .filter(|t| t.kind == TrackKind::Audio)
                .count(),
            2
        );
        f.player.select_audio(2).unwrap();
        wait_for(10, "the second audio track chosen", || {
            f.player.mpv_property("aid").is_ok_and(|a| a == "2")
        });
        assert!(f.rec.errors.lock().unwrap().is_empty());
        f.player.shutdown();
    });
}

#[test]
fn joined_max_chapters_still_combine_both_tracks() {
    if !sample_or_skip(PART1, true) || !sample_or_skip(PART2, true) {
        return;
    }
    run_mpv(60, |dll| {
        let f = start(&dll, |cfg| cfg.settings.hardware_decoding = false);
        f.player.set_paused(true).unwrap();
        // Opening the second chapter starts the recording at its offset.
        let info = open_and_wait(&f, PART2);
        assert_eq!(Path::new(&info.path), sample(PART1, true));
        assert_eq!(info.projection.kind, ProjectionKind::Eac);
        assert_eq!((info.video_width, info.video_height), (5248, 2624));
        assert!((info.duration - 10.0).abs() < 0.4, "{info:?}");
        assert_merged_picture(&f);
        wait_for(8, "start of the second chapter", || {
            (f.player.state().position - 6.0).abs() < 0.4
        });
        for position in [2.0, 8.0] {
            f.player
                .seek_absolute_with(position, SeekPrecision::Exact)
                .unwrap();
            wait_for(8, "seek across chapters", || {
                (f.player.state().position - position).abs() < 0.6
            });
            wait_for(8, "both tracks after the seek", || {
                f.player
                    .mpv_property("video-out-params/w")
                    .is_ok_and(|w| w == "8192")
            });
        }
        assert!(f.rec.errors.lock().unwrap().is_empty());
        f.player.shutdown();
    });
}

#[test]
fn max_thumbnails_show_the_front_face_of_each_chapter() {
    if !sample_or_skip(PART1, true) || !sample_or_skip(PART2, true) {
        return;
    }
    run_mpv(90, |dll| {
        let lib = MpvLib::load(&dll).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let generator = ThumbnailGenerator::new(lib, cache.path()).unwrap();
        // 1 s is in chapter one, 8 s in chapter two (it starts at 6 s, past the first 5 s bucket).
        let first = generator.thumbnail_at(&sample(PART2, true), 1.0).unwrap();
        let second = generator.thumbnail_at(&sample(PART2, true), 8.0).unwrap();
        assert_ne!(first, second);
        for thumb in [&first, &second] {
            assert_eq!(jpeg_size(&std::fs::read(thumb).unwrap()), (320, 180));
            assert!(thumb.to_string_lossy().contains("-maxv1"), "{thumb:?}");
        }
        // Different moments of the test footage: different pictures.
        assert_ne!(
            std::fs::read(&first).unwrap(),
            std::fs::read(&second).unwrap()
        );
    });
}

#[test]
fn a_player_goes_from_max_to_an_ordinary_video_and_back() {
    if !sample_or_skip(PART1, true) || !sample_or_skip("h264-1080p.mp4", true) {
        return;
    }
    run_mpv(90, |dll| {
        let f = start(&dll, |cfg| cfg.settings.hardware_decoding = false);
        f.player.set_paused(true).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let lone = dir.path().join("GS010001.360");
        std::fs::copy(sample(PART1, true), &lone).unwrap();
        let open = |p: &Path| {
            let before = f.rec.loaded.lock().unwrap().len();
            f.player.open(p).unwrap();
            wait_for(20, "file loaded", || {
                f.rec.loaded.lock().unwrap().len() > before
            });
            f.rec.loaded.lock().unwrap().last().unwrap().clone()
        };
        for round in 0..2 {
            let max = open(&lone);
            assert_eq!(max.projection.kind, ProjectionKind::Eac, "round {round}");
            assert_eq!((max.video_width, max.video_height), (5248, 2624));
            assert!(
                f.player
                    .mpv_property("lavfi-complex")
                    .unwrap()
                    .contains("hstack")
            );
            assert!(
                f.player
                    .mpv_property("glsl-shader-opts")
                    .unwrap()
                    .contains("eq_mode=2")
            );
            let plain = open(&sample("h264-1080p.mp4", true));
            assert_eq!(plain.projection.kind, ProjectionKind::Flat, "round {round}");
            assert_eq!((plain.video_width, plain.video_height), (1920, 1080));
            assert_eq!(f.player.mpv_property("lavfi-complex").unwrap(), "");
            assert!(
                !f.player
                    .mpv_property("glsl-shaders")
                    .unwrap()
                    .contains("equirect")
            );
        }
        f.player.shutdown();
    });
}

#[test]
fn a_host_that_projects_the_picture_itself_gets_eac_without_shader() {
    if !sample_or_skip(PART1, true) {
        return;
    }
    run_mpv(60, |dll| {
        let f = start(&dll, |cfg| {
            cfg.render_api = true;
            cfg.settings.hardware_decoding = false;
            // Headless test: no GL context is attached, so give mpv a null sink while keeping
            // `render_api = true` in core.
            cfg.mpv_options.push(("vo".into(), "null".into()));
            cfg.mpv_options.push(("ao".into(), "null".into()));
        });
        f.player.set_paused(true).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let lone = dir.path().join("GS010001.360");
        std::fs::copy(sample(PART1, true), &lone).unwrap();
        f.player.open(&lone).unwrap();
        wait_for(20, "file loaded", || {
            !f.rec.loaded.lock().unwrap().is_empty()
        });
        let info = f.rec.loaded.lock().unwrap().last().unwrap().clone();
        assert_eq!(info.projection.kind, ProjectionKind::Eac);
        assert_eq!(info.projection.eac, Some(EacLayout::max_5k()));
        assert_eq!((info.video_width, info.video_height), (5248, 2624));
        assert!(
            f.player
                .mpv_property("lavfi-complex")
                .unwrap()
                .contains("hstack")
        );
        assert_eq!(f.player.mpv_property("glsl-shaders").unwrap(), "");
        assert_eq!(f.player.mpv_property("keepaspect").unwrap(), "no");
        assert_eq!(f.player.mpv_property("aid").unwrap(), "1");
        // Choosing "On" keeps EAC; "Off" switches to flat and restores keepaspect.
        f.player
            .set_projection(Some(ProjectionOverride::Equirectangular {
                stereo: StereoLayout::Mono,
            }))
            .unwrap();
        assert_eq!(f.player.projection().kind, ProjectionKind::Eac);
        f.player
            .set_projection(Some(ProjectionOverride::Flat))
            .unwrap();
        assert_eq!(f.player.projection().kind, ProjectionKind::Flat);
        assert_eq!(f.player.mpv_property("keepaspect").unwrap(), "yes");
        f.player.set_projection(None).unwrap();
        assert_eq!(f.player.projection().kind, ProjectionKind::Eac);
        assert_eq!(f.player.mpv_property("keepaspect").unwrap(), "no");
        f.player.shutdown();
    });
}
