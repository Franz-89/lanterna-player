//! Insta360 and DJI files: detection, merged opening, the slow-PC preview fallback.

use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crate::common::mpv::run_mpv;
use crate::common::paths::{sample, sample_or_skip};
use crate::support::*;
use lanterna_core::engine::mpv::MpvLib;
use lanterna_core::{
    EndReason, MediaInfo, ProjectionKind, ProjectionSource, Settings, SubtitleMode,
    ThumbnailGenerator, TrackKind,
};

#[test]
fn synthetic_insta360_samples_are_recognised_with_their_calibration() {
    use lanterna_core::video360::insta360::{self, Layout};
    let names = [
        "insta360/VID_20990101_000000_00_001.insv",
        "insta360/VID_20990101_000000_10_001.insv",
        "insta360/VID_20990101_000001_00_002.insv",
        "insta360/LRV_20990101_000000_11_001.insv",
        "insta360/VID_20990101_000002_00_003.insv",
    ];
    if !names.iter().all(|n| sample_or_skip(n, true)) {
        return;
    }
    let info = |i: usize| {
        insta360::inspect(&sample(names[i], true))
            .unwrap_or_else(|| panic!("{} not recognised", names[i]))
    };

    for i in [0, 1] {
        let a = info(i);
        assert_eq!(
            a.layout,
            Layout::PairOfFiles {
                primary: sample(names[0], true),
                twin: Some(sample(names[1], true))
            },
            "{}",
            names[i]
        );
        assert_eq!(a.video_tracks.len(), 1);
        let t = a
            .trailer
            .as_ref()
            .expect("the pair shares the trailer of the _00_ file");
        assert_eq!(t.model.as_deref(), Some("Insta360 Synthetic"));
        assert_eq!(t.version, 3);
        assert_eq!(t.fov_type, Some(3));
        assert_eq!(t.focus_sensor, Some(3));
        assert_eq!(t.expect_output_type, Some(0));
        let fg = t.file_group.as_ref().expect("file_group");
        assert_eq!(
            (fg.kind, fg.index, fg.identify.as_deref()),
            (6, 0, Some("SYNTHGRP001"))
        );
        let ov3 = t.offset_v3.as_ref().expect("offset_v3");
        assert_eq!((ov3.eq_width, ov3.eq_height), (1920, 960));
        assert!((ov3.lenses[0].xi - 1.7).abs() < 1e-6);
        let c = t.calibration.as_ref().expect("calibration");
        assert_eq!((c.eq_width, c.eq_height), (1920, 960));
        let (l0, l1) = (c.scaled(0, 960), c.scaled(1, 960));
        for l in [l0, l1] {
            assert_eq!(
                (l.cx, l.cy, l.radius, l.angles),
                (480.0, 480.0, 456.0, [0.0, 0.0, 90.0])
            );
        }
    }
    assert!(info(0).has_audio);

    let two = info(2);
    assert_eq!(two.layout, Layout::TwoTracks);
    assert_eq!(two.video_tracks.len(), 2);
    let two_trailer = two.trailer.as_ref().expect("two-tracks trailer");
    assert!(two_trailer.calibration.is_some());
    assert!(two_trailer.offset_v3.is_some());
    assert_eq!(
        two_trailer
            .file_group
            .as_ref()
            .map(|g| (g.kind, g.index, g.identify.as_deref())),
        Some((6, 0, None))
    );

    let lrv = info(3);
    assert_eq!(lrv.layout, Layout::SideBySide);
    assert_eq!(
        (lrv.video_tracks[0].width, lrv.video_tracks[0].height),
        (1920, 960)
    );
    let lrv_trailer = lrv.trailer.as_ref().expect("lrv trailer");
    assert_eq!(lrv_trailer.model.as_deref(), Some("Insta360 Synthetic"));
    assert_eq!(
        lrv_trailer
            .file_group
            .as_ref()
            .map(|g| (g.kind, g.index, g.identify.as_deref())),
        Some((6, 1, Some("SYNTHGRP001")))
    );

    let lonely = info(4);
    assert_eq!(
        lonely.layout,
        Layout::PairOfFiles {
            primary: sample(names[4], true),
            twin: None
        }
    );
    assert!(lonely.trailer.is_some());
}

#[test]
fn a_dji_osv_sample_is_detected_as_dual_fisheye_with_nominal_lenses_and_no_level() {
    if !sample_or_skip(OSV_SAMPLE, true) {
        return;
    }
    let p = lanterna_core::video360::projection::detect(&sample(OSV_SAMPLE, true))
        .expect("osv detected");
    assert_eq!(
        (p.kind, p.source),
        (ProjectionKind::DualFisheye, ProjectionSource::Metadata)
    );
    assert!(p.is_360());
    let d = p.lenses.expect("lens geometry");
    assert_eq!(d.level, None);
    assert_eq!(
        d,
        lanterna_core::video360::projection::DualFisheye::nominal(200.0)
    );
}

#[test]
fn synthetic_insta360_samples_are_detected_as_dual_fisheye_with_their_lens_geometry() {
    let names = [
        "insta360/VID_20990101_000000_00_001.insv",
        "insta360/VID_20990101_000000_10_001.insv",
        "insta360/VID_20990101_000001_00_002.insv",
        "insta360/LRV_20990101_000000_11_001.insv",
        "insta360/VID_20990101_000002_00_003.insv",
    ];
    if !names.iter().all(|n| sample_or_skip(n, true)) {
        return;
    }
    for n in names {
        let p = lanterna_core::video360::projection::detect(&sample(n, true))
            .unwrap_or_else(|| panic!("{n} not detected"));
        assert_eq!(
            (p.kind, p.source, p.yaw, p.pitch, p.roll),
            (
                ProjectionKind::DualFisheye,
                ProjectionSource::Metadata,
                0.0,
                0.0,
                0.0
            ),
            "{n}"
        );
        assert!(p.is_360(), "{n}");
        let l = p.lenses.expect("lens geometry").lenses;
        // The calibration of the samples: circles centred in their halves, radius 456/960 at 95 degrees.
        for (i, lens) in l.iter().enumerate() {
            assert!(
                (lens.u - [0.25, 0.75][i]).abs() < 1e-9 && (lens.v - 0.5).abs() < 1e-9,
                "{n} lens {i}: {lens:?}"
            );
            assert!(
                (lens.radius - 0.475).abs() < 1e-9 && lens.half_fov == 95.0,
                "{n} lens {i}: {lens:?}"
            );
            assert_eq!(
                (lens.yaw, lens.pitch, lens.roll),
                ([0.0, 180.0][i], 0.0, 0.0),
                "{n} lens {i}"
            );
        }
    }
}

// --- Insta360 files: both lenses merged ------------------------------------------------------------

const INSTA_PAIR: &str = "insta360/VID_20990101_000000_00_001.insv";
const INSTA_PAIR_SECOND: &str = "insta360/VID_20990101_000000_10_001.insv";
const INSTA_TWO_TRACKS: &str = "insta360/VID_20990101_000001_00_002.insv";
const INSTA_LRV: &str = "insta360/LRV_20990101_000000_11_001.insv";
const INSTA_LONE: &str = "insta360/VID_20990101_000002_00_003.insv";
/// A DJI Osmo 360 style file: two video tracks, no Insta360 trailer.
const OSV_SAMPLE: &str = "insta360/CAM_20990101000000_0001_D.OSV";

fn insta_samples_present() -> bool {
    [
        INSTA_PAIR,
        INSTA_PAIR_SECOND,
        INSTA_TWO_TRACKS,
        INSTA_LRV,
        INSTA_LONE,
    ]
    .iter()
    .all(|n| sample_or_skip(n, true))
}

/// Waits for the first frame and returns the size mpv really plays.
fn played_size(f: &Fixture) -> (i64, i64) {
    wait_for(20, "first frame", || {
        f.player.mpv_property("video-params/w").is_ok()
    });
    let n = |k: &str| f.player.mpv_property(k).unwrap().parse::<i64>().unwrap();
    (n("video-params/w"), n("video-params/h"))
}

fn assert_merged_and_playing(f: &Fixture, info: &MediaInfo) {
    assert_eq!(played_size(f), (1920, 960));
    assert_eq!((info.video_width, info.video_height), (1920, 960));
    assert_eq!(info.projection.kind, ProjectionKind::DualFisheye);
    assert!(!info.insta360_missing_twin);
    wait_for(10, "playback advances", || f.player.state().position > 0.3);
    // The graph holds only the video: the audio is a normal selected track of the file, so the
    // active track is known (menus check it, the delay applies) and audio reaches the output.
    if info.tracks.iter().any(|t| t.kind == TrackKind::Audio) {
        assert_eq!(f.player.mpv_property("aid").unwrap(), "1");
        wait_for(10, "audio output parameters", || {
            f.player
                .mpv_property("audio-params/channel-count")
                .is_ok_and(|c| c != "0")
        });
        wait_for(10, "the listener knows the audio track", || {
            f.player.state().audio_track == Some(1)
        });
    }
    f.player.seek_absolute(1.0).unwrap();
    wait_for(10, "seek lands", || {
        (f.player.state().position - 1.0).abs() < 0.5 && f.rec.restarts.load(Ordering::SeqCst) > 1
    });
    wait_for(10, "playback goes on after the seek", || {
        f.player.state().position > 1.3
    });
    assert!(
        f.rec.errors.lock().unwrap().is_empty(),
        "{:?}",
        f.rec.errors.lock().unwrap()
    );
}

/// Starts a player, opens the sample, checks it plays merged and seeks, then hands the player to `test`.
/// Skips the test when the synthetic samples are missing.
fn run_merged_sample(
    secs: u64,
    name: &'static str,
    test: impl FnOnce(Fixture, MediaInfo) + Send + 'static,
) {
    if !insta_samples_present() {
        return;
    }
    run_mpv(secs, move |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, name);
        assert_merged_and_playing(&f, &info);
        test(f, info);
    });
}

#[test]
fn an_insta360_pair_opens_with_both_lenses_merged_audio_and_seeking() {
    run_merged_sample(60, INSTA_PAIR, |f, info| {
        assert!(
            info.tracks.iter().any(|t| t.kind == TrackKind::Audio),
            "{:?}",
            info.tracks
        );
        assert_eq!(
            f.player.mpv_property("lavfi-complex").unwrap(),
            "[vid1][vid2]hstack[vo]"
        );
        assert_eq!(
            f.player.mpv_property("hwdec").unwrap(),
            "d3d12va-copy,auto-copy-safe"
        );
        assert_eq!(
            f.player.mpv_property("current-tracks/audio/id").unwrap(),
            "1"
        );
        f.player.shutdown();
    });
}

#[test]
fn opening_the_second_file_of_a_pair_plays_the_first_with_the_same_identity() {
    run_merged_sample(60, INSTA_PAIR_SECOND, |f, info| {
        assert_eq!(
            Path::new(&info.path),
            sample(INSTA_PAIR, true),
            "mpv plays the _00_ file"
        );
        // The playlist holds the pair once, as the _00_ file.
        let list = f.player.playlist().expect("playlist");
        assert_eq!(list.current(), Some(sample(INSTA_PAIR, true).as_path()));
        assert!(!list.items().contains(&sample(INSTA_PAIR_SECOND, true)));
        f.player.shutdown();
    });
}

#[test]
fn a_file_with_two_video_tracks_opens_merged() {
    run_merged_sample(60, INSTA_TWO_TRACKS, |f, _| {
        assert_eq!(
            f.player.mpv_property("external-files").unwrap_or_default(),
            ""
        );
        f.player.shutdown();
    });
}

#[test]
fn a_dji_osv_file_opens_merged_with_audio_and_seeking() {
    if !sample_or_skip(OSV_SAMPLE, true) {
        return;
    }
    run_mpv(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, OSV_SAMPLE);
        assert_merged_and_playing(&f, &info);
        assert!(
            info.tracks.iter().any(|t| t.kind == TrackKind::Audio),
            "{:?}",
            info.tracks
        );
        assert_eq!(
            f.player.mpv_property("lavfi-complex").unwrap(),
            "[vid1][vid2]hstack[vo]"
        );
        assert_eq!(
            f.player.mpv_property("hwdec").unwrap(),
            "d3d12va-copy,auto-copy-safe"
        );
        assert_eq!(info.projection.lenses.map(|d| d.level), Some(None));
        f.player.shutdown();
    });
}

#[test]
fn an_insta360_preview_opens_without_a_filter_graph() {
    run_merged_sample(60, INSTA_LRV, |f, _| {
        assert_eq!(
            f.player.mpv_property("lavfi-complex").unwrap_or_default(),
            ""
        );
        assert_eq!(f.player.mpv_property("hwdec").unwrap(), "auto-safe");
        f.player.shutdown();
    });
}

#[test]
fn a_pair_with_a_missing_file_plays_one_lens_and_says_so() {
    if !insta_samples_present() {
        return;
    }
    run_mpv(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, INSTA_LONE);
        assert_eq!(
            played_size(&f),
            (1920, 960),
            "the lens image is padded to the width of two"
        );
        assert!(info.insta360_missing_twin);
        assert_eq!(info.projection.kind, ProjectionKind::DualFisheye);
        wait_for(10, "playback advances", || f.player.state().position > 0.3);
        f.player.shutdown();
    });
}

#[test]
fn files_opened_after_an_insta360_one_get_no_leftover_options() {
    if !insta_samples_present() {
        return;
    }
    run_mpv(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, INSTA_PAIR);
        assert_eq!(played_size(&f), (1920, 960));
        let info2 = open_and_wait(&f, "h264-1080p.mp4");
        assert_eq!((info2.video_width, info2.video_height), (1920, 1080));
        assert!(!info2.insta360_missing_twin);
        assert_eq!(info2.projection.kind, ProjectionKind::Flat);
        wait_for(10, "first frame of the normal file", || {
            f.player
                .mpv_property("video-params/h")
                .is_ok_and(|h| h == "1080")
        });
        assert_eq!(
            f.player.mpv_property("lavfi-complex").unwrap_or_default(),
            ""
        );
        assert_eq!(
            f.player.mpv_property("external-files").unwrap_or_default(),
            ""
        );
        assert_eq!(f.player.mpv_property("hwdec").unwrap(), "auto-safe");
        assert!(info.tracks.iter().any(|t| t.kind == TrackKind::Audio));
        assert!(info2.tracks.iter().all(|t| !t.external));
        f.player.shutdown();
    });
}

#[test]
fn the_hardware_decoding_setting_picks_the_copy_variant_or_software_for_merged_files() {
    if !insta_samples_present() {
        return;
    }
    run_mpv(60, |dll| {
        let f = start(&dll, |c| c.settings.hardware_decoding = false);
        open_and_wait(&f, INSTA_PAIR);
        assert_eq!(played_size(&f), (1920, 960));
        assert_eq!(f.player.mpv_property("hwdec").unwrap(), "no");
        let _ = open_and_wait(&f, "h264-1080p.mp4");
        assert_eq!(f.player.mpv_property("hwdec").unwrap(), "no");
        f.player.shutdown();
    });
}

#[test]
fn paths_with_option_separators_still_merge() {
    if !insta_samples_present() {
        return;
    }
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let odd = dir.path().join("a,b;[c]=d %5%");
        std::fs::create_dir(&odd).unwrap();
        let first = odd.join("VID_20990101_000000_00_001.insv");
        std::fs::copy(sample(INSTA_PAIR, true), &first).unwrap();
        std::fs::copy(
            sample(INSTA_PAIR_SECOND, true),
            odd.join("VID_20990101_000000_10_001.insv"),
        )
        .unwrap();
        let f = start(&dll, |_| {});
        f.player.open(&first).unwrap();
        wait_for(20, "file loaded", || {
            !f.rec.loaded.lock().unwrap().is_empty()
        });
        assert_eq!(played_size(&f), (1920, 960));
        f.player.shutdown();
    });
}

#[test]
fn a_merged_file_plays_its_own_audio_track_as_the_selected_one() {
    if !insta_samples_present() {
        return;
    }
    run_mpv(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, INSTA_PAIR);
        assert_eq!(played_size(&f), (1920, 960));
        // The audio of the other file is not offered; the file's own audio is the selected track.
        assert!(
            info.tracks
                .iter()
                .all(|t| !(t.external && t.kind == TrackKind::Audio)),
            "{:?}",
            info.tracks
        );
        let at = f.player.state().position;
        wait_for(10, "playback goes on", || {
            f.player.state().position > at + 0.3
        });
        assert_eq!(
            f.player.mpv_property("current-tracks/audio/id").unwrap(),
            "1"
        );
        assert_eq!(f.player.mpv_property("aid").unwrap(), "1");
        assert!(f.rec.errors.lock().unwrap().is_empty());
        f.player.shutdown();
    });
}

#[test]
fn deciding_how_to_open_an_insta360_file_takes_well_under_a_frame() {
    if !insta_samples_present() {
        return;
    }
    let path = sample(INSTA_PAIR, true);
    let t = Instant::now();
    for _ in 0..20 {
        assert!(lanterna_core::video360::insta360::inspect(&path).is_some());
    }
    let each = t.elapsed() / 20;
    eprintln!("insta360::inspect of a pair: {each:?}");
    assert!(each < Duration::from_millis(50), "{each:?}");
}

#[test]
fn changing_hardware_decoding_while_a_merged_file_plays_reaches_the_next_file() {
    if !insta_samples_present() {
        return;
    }
    run_mpv(60, |dll| {
        let f = start(&dll, |_| {});
        open_and_wait(&f, INSTA_PAIR);
        assert_eq!(played_size(&f), (1920, 960));
        let s = Settings {
            audio_languages: vec!["en".into()],
            subtitle_languages: vec!["it".into()],
            hardware_decoding: false,
            ..Settings::default()
        };
        f.player.update_settings(s).unwrap();
        open_and_wait(&f, "h264-1080p.mp4");
        assert_eq!(f.player.mpv_property("hwdec").unwrap(), "no");
        f.player.shutdown();
    });
}

// --- Insta360 files: seek-bar thumbnails --------------------------------------------------------------

/// (width, height) from the first start-of-frame marker of a JPEG.
pub(crate) fn jpeg_size(bytes: &[u8]) -> (u32, u32) {
    let mut i = 2;
    while i + 9 < bytes.len() {
        assert_eq!(bytes[i], 0xFF, "not a JPEG marker at {i}");
        let marker = bytes[i + 1];
        let len = usize::from(u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]));
        if (0xC0..=0xCF).contains(&marker) && ![0xC4, 0xC8, 0xCC].contains(&marker) {
            let h = u32::from(u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]));
            let w = u32::from(u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]));
            return (w, h);
        }
        i += 2 + len;
    }
    panic!("no frame header");
}

#[test]
fn insta360_thumbnails_show_a_cropped_16_9_picture_instead_of_the_raw_circles() {
    if !insta_samples_present() {
        return;
    }
    run_mpv(120, |dll| {
        let lib = MpvLib::load(&dll).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let generator = ThumbnailGenerator::new(lib, cache.path()).unwrap();
        for name in [INSTA_PAIR, INSTA_PAIR_SECOND, INSTA_TWO_TRACKS, INSTA_LRV] {
            let thumb = generator.thumbnail_at(&sample(name, true), 0.0).unwrap();
            assert_eq!(
                jpeg_size(&std::fs::read(&thumb).unwrap()),
                (320, 180),
                "{name}"
            );
        }
        // A plain video keeps its own shape.
        let plain = generator
            .thumbnail_at(&sample("h264-1080p.mp4", true), 0.0)
            .unwrap();
        assert_eq!(jpeg_size(&std::fs::read(&plain).unwrap()), (320, 180));
    });
}

#[test]
fn a_pair_whose_second_file_is_unreadable_plays_one_lens_with_the_matching_geometry() {
    if !insta_samples_present() {
        return;
    }
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("VID_20990101_000000_00_001.insv");
        std::fs::copy(sample(INSTA_PAIR, true), &first).unwrap();
        std::fs::write(
            dir.path().join("VID_20990101_000000_10_001.insv"),
            b"not an mp4",
        )
        .unwrap();
        let f = start(&dll, |_| {});
        f.player.open(&first).unwrap();
        wait_for(20, "file loaded", || {
            !f.rec.loaded.lock().unwrap().is_empty()
        });
        let info = f.rec.loaded.lock().unwrap()[0].clone();
        assert_eq!(played_size(&f), (1920, 960));
        assert!(info.insta360_missing_twin);
        assert_eq!(info.projection.kind, ProjectionKind::DualFisheye);
        f.player.shutdown();
    });
}

#[test]
fn a_slow_pc_switches_to_the_lrv_next_to_the_file_and_keeps_the_original_identity() {
    run_merged_sample(60, INSTA_PAIR, |f, info| {
        assert!(!info.insta360_preview);
        f.player.set_view(40.0, 10.0, 80.0).unwrap();
        let view = f.player.view();
        f.player.seek_absolute(1.0).unwrap();
        wait_for(10, "seek lands", || {
            (f.player.state().position - 1.0).abs() < 0.5
        });
        f.player.simulate_slow_playback();
        wait_for(20, "preview loaded", || {
            f.rec.loaded.lock().unwrap().len() == 2
        });
        let preview = f.rec.loaded.lock().unwrap()[1].clone();
        assert!(preview.insta360_preview && !preview.insta360_missing_twin);
        assert_eq!(preview.path, info.path, "identity of the original");
        assert_eq!(preview.projection.kind, ProjectionKind::DualFisheye);
        assert_eq!(
            (preview.video_width, preview.video_height),
            (info.video_width, info.video_height)
        );
        assert_eq!(preview.resume_position, None);
        wait_for(20, "first frame of the preview", || {
            f.player.mpv_property("video-params/w").is_ok()
        });
        assert!(
            f.player.mpv_property("path").unwrap().contains("LRV_"),
            "the preview file is the one playing"
        );
        assert_eq!(
            f.player.mpv_property("lavfi-complex").unwrap_or_default(),
            ""
        );
        assert_eq!(f.player.state().path.as_deref(), Some(info.path.as_str()));
        assert_eq!(f.player.view(), view, "same view direction");
        wait_for(10, "playback goes on from the same position", || {
            f.player.state().position > 0.8
        });
        assert_eq!(f.rec.slow_notices.load(Ordering::SeqCst), 0);
        assert!(
            f.rec.errors.lock().unwrap().is_empty(),
            "{:?}",
            f.rec.errors.lock().unwrap()
        );
        // Checked once: another forced decision on the preview does nothing.
        f.player.simulate_slow_playback();
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(f.rec.loaded.lock().unwrap().len(), 2);
        f.player.shutdown();
    });
}

/// The three files of the pair sample and its preview, copied into a fresh folder.
fn insta_folder_with_preview() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for n in [INSTA_PAIR, INSTA_PAIR_SECOND, INSTA_LRV] {
        std::fs::copy(
            sample(n, true),
            dir.path().join(Path::new(n).file_name().unwrap()),
        )
        .unwrap();
    }
    dir
}

#[test]
fn a_preview_that_cannot_load_falls_back_to_the_original_at_the_same_position_and_says_so_once() {
    if !insta_samples_present() {
        return;
    }
    run_mpv(60, |dll| {
        let dir = insta_folder_with_preview();
        let f = start(&dll, |_| {});
        f.player
            .open(&dir.path().join("VID_20990101_000000_00_001.insv"))
            .unwrap();
        wait_for(20, "file loaded", || {
            !f.rec.loaded.lock().unwrap().is_empty()
        });
        let info = f.rec.loaded.lock().unwrap()[0].clone();
        assert_merged_and_playing(&f, &info);
        // Paused at a known place, so "the same position" can be checked exactly.
        f.player.set_paused(true).unwrap();
        f.player.seek_absolute(1.0).unwrap();
        wait_for(10, "paused at one second", || {
            (f.player.state().position - 1.0).abs() < 0.05
        });
        let restarts = f.rec.restarts.load(Ordering::SeqCst);
        // The preview was found when the file was opened; it is gone when it is needed.
        std::fs::remove_file(dir.path().join("LRV_20990101_000000_11_001.insv")).unwrap();
        f.player.simulate_slow_playback();
        wait_for(20, "the original loaded again", || {
            f.rec.loaded.lock().unwrap().len() == 2
        });
        let again = f.rec.loaded.lock().unwrap()[1].clone();
        assert!(!again.insta360_preview);
        assert_eq!(again.path, info.path);
        assert_eq!(again.resume_position, None);
        wait_for(10, "the slow-playback notice", || {
            f.rec.slow_notices.load(Ordering::SeqCst) == 1
        });
        assert_eq!(played_size(&f), (1920, 960), "the merged original plays");
        wait_for(10, "first frame of the original again", || {
            f.rec.restarts.load(Ordering::SeqCst) > restarts
        });
        let position = f.player.state().position;
        assert!(
            (position - 1.0).abs() < 0.1,
            "the original starts again at {position}, not at one second"
        );
        let errors = f.rec.errors.lock().unwrap().clone();
        assert!(errors.is_empty(), "{errors:?}");
        assert!(!f.rec.eof.lock().unwrap().contains(&EndReason::Error));
        // Neither a second preview attempt nor a second notice, whoever asks.
        f.player.simulate_slow_playback();
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(f.rec.loaded.lock().unwrap().len(), 2);
        assert_eq!(f.rec.slow_notices.load(Ordering::SeqCst), 1);
        f.player.shutdown();
    });
}

#[test]
fn a_slow_verdict_about_a_file_that_was_replaced_is_dropped() {
    run_merged_sample(60, INSTA_PAIR, |f, _| {
        let old = f.player.file_generation();
        let next = open_and_wait(&f, INSTA_TWO_TRACKS);
        assert_merged_and_playing(&f, &next);
        // The late verdict is about the pair, which has a preview: it must neither switch the two-track
        // file to it nor give a notice.
        f.player.simulate_slow_playback_of(old);
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(f.rec.loaded.lock().unwrap().len(), 2, "no preview switch");
        assert_eq!(f.rec.slow_notices.load(Ordering::SeqCst), 0);
        assert_ne!(
            f.player.mpv_property("lavfi-complex").unwrap_or_default(),
            ""
        );
        f.player.shutdown();
    });
}

#[test]
fn casting_describes_the_original_while_the_preview_plays() {
    run_merged_sample(60, INSTA_PAIR, |f, _| {
        let original = f.player.cast_media().unwrap();
        f.player.simulate_slow_playback();
        wait_for(20, "preview loaded", || {
            f.rec.loaded.lock().unwrap().len() == 2
        });
        wait_for(20, "first frame of the preview", || {
            f.player
                .mpv_property("path")
                .is_ok_and(|p| p.contains("LRV_"))
        });
        assert_eq!(f.player.cast_media().unwrap(), original);
        // A subtitle added on the preview is cast with the id the preview gives it.
        f.player
            .add_subtitle_file(&sample("subs.ass", true))
            .unwrap();
        wait_for(10, "external subtitle selected", || {
            f.player.state().subtitle_track.is_some()
        });
        let sid = f.player.state().subtitle_track.unwrap();
        let media = f.player.cast_media().unwrap();
        assert_eq!(media.video, original.video, "still the original");
        let sub = media
            .subtitles
            .iter()
            .find(|s| s.id == sid)
            .expect("the added subtitle");
        assert!(
            sub.external
                && sub
                    .external_path
                    .as_deref()
                    .is_some_and(|p| p.ends_with("subs.ass")),
            "{sub:?}"
        );
        f.player.shutdown();
    });
}

#[test]
fn the_speed_watch_looks_again_when_playback_resumes_after_the_end() {
    run_merged_sample(60, INSTA_TWO_TRACKS, |f, _| {
        wait_for(10, "watching", || f.player.speed_watch_running());
        wait_for(20, "the end of the file", || {
            !f.rec.eof.lock().unwrap().is_empty()
        });
        wait_for(5, "the watch rests at the end", || {
            !f.player.speed_watch_running()
        });
        f.player.seek_absolute(0.5).unwrap();
        wait_for(10, "watching again after the seek back", || {
            f.player.speed_watch_running()
        });
        // A second end (mpv pauses at the end of a file) and a second seek back: the same again.
        f.player.set_paused(false).unwrap();
        wait_for(20, "the watch rests at the second end", || {
            !f.player.speed_watch_running()
        });
        f.player.seek_absolute(0.5).unwrap();
        wait_for(10, "watching again after the second seek back", || {
            f.player.speed_watch_running()
        });
        f.player.shutdown();
    });
}

#[test]
fn opening_the_second_file_of_a_pair_whose_first_file_is_unusable_makes_it_the_playlist_entry() {
    if !insta_samples_present() {
        return;
    }
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("VID_20990101_000000_00_001.insv"),
            b"not an mp4",
        )
        .unwrap();
        let second = dir.path().join("VID_20990101_000000_10_001.insv");
        std::fs::copy(sample(INSTA_PAIR_SECOND, true), &second).unwrap();
        let f = start(&dll, |_| {});
        f.player.open(&second).unwrap();
        wait_for(20, "file loaded", || {
            !f.rec.loaded.lock().unwrap().is_empty()
        });
        let info = f.rec.loaded.lock().unwrap()[0].clone();
        assert_eq!(Path::new(&info.path), second, "the file that plays");
        let list = f.player.playlist().expect("playlist");
        assert_eq!(
            list.current(),
            Some(second.as_path()),
            "the entry is the file that plays"
        );
        f.player.shutdown();
    });
}

#[test]
fn selecting_a_playlist_entry_keeps_the_entry_equal_to_the_file_that_plays() {
    if !insta_samples_present() {
        return;
    }
    run_mpv(60, |dll| {
        // A pair opened from its `_10_` file while its `_00_` file is unusable: the entry names `_10_`.
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("VID_20990101_000000_00_001.insv");
        std::fs::write(&first, b"not an mp4").unwrap();
        let second = dir.path().join("VID_20990101_000000_10_001.insv");
        std::fs::copy(sample(INSTA_PAIR_SECOND, true), &second).unwrap();
        let other = dir.path().join("VID_20990101_000001_00_002.insv");
        std::fs::copy(sample(INSTA_TWO_TRACKS, true), &other).unwrap();
        let f = start(&dll, |_| {});
        f.player.open(&second).unwrap();
        wait_for(20, "file loaded", || {
            !f.rec.loaded.lock().unwrap().is_empty()
        });
        let rows = f.player.playlist().expect("playlist").items().to_vec();
        let row_of = |p: &Path| rows.iter().position(|r| r == p).expect("the row");
        assert!(f.player.play_playlist_item(row_of(&other), &other).unwrap());
        wait_for(20, "other file loaded", || {
            f.rec.loaded.lock().unwrap().len() == 2
        });
        // The `_00_` file can be used now: selecting the `_10_` row plays it, and the entry says so.
        std::fs::copy(sample(INSTA_PAIR, true), &first).unwrap();
        assert!(
            f.player
                .play_playlist_item(row_of(&second), &second)
                .unwrap()
        );
        wait_for(20, "the pair loaded again", || {
            f.rec.loaded.lock().unwrap().len() == 3
        });
        let info = f.rec.loaded.lock().unwrap()[2].clone();
        let list = f.player.playlist().expect("playlist");
        assert_eq!(Path::new(&info.path), first, "the file that plays");
        assert_eq!(
            list.current(),
            Some(first.as_path()),
            "the entry is the file that plays"
        );
        f.player.shutdown();
    });
}

#[test]
fn the_preview_keeps_the_a_b_loop_and_the_added_subtitles() {
    if !insta_samples_present() {
        return;
    }
    run_mpv(60, |dll| {
        let f = start(&dll, |c| c.settings.subtitle_mode = SubtitleMode::Off);
        let info = open_and_wait(&f, INSTA_PAIR);
        wait_for(10, "first frame", || {
            f.rec.restarts.load(Ordering::SeqCst) != 0
        });
        assert!(f.player.set_ab_loop(&info.path, Some((0.5, 2.5))).unwrap());
        f.player
            .add_subtitle_file(&sample("subs.ass", true))
            .unwrap();
        wait_for(10, "external subtitle selected", || {
            f.player.state().subtitle_track.is_some()
        });
        f.player.simulate_slow_playback();
        wait_for(20, "preview loaded", || {
            f.rec.loaded.lock().unwrap().len() == 2
        });
        assert!(f.rec.loaded.lock().unwrap()[1].insta360_preview);
        let prop = |name| f.player.mpv_property(name).unwrap_or_default();
        wait_for(10, "subtitle file added again", || {
            prop("track-list").contains("subs.ass")
        });
        assert!(prop("path").contains("LRV_"));
        assert_eq!(prop("ab-loop-a").parse::<f64>().ok(), Some(0.5));
        assert_eq!(prop("ab-loop-b").parse::<f64>().ok(), Some(2.5));
        wait_for(10, "the subtitle is selected again", || {
            f.player.state().subtitle_track.is_some()
        });
        f.player.shutdown();
    });
}

#[test]
fn a_slow_pc_without_an_lrv_keeps_playing_the_full_file_and_says_so() {
    run_merged_sample(60, INSTA_TWO_TRACKS, |f, _| {
        f.player.simulate_slow_playback();
        wait_for(10, "notice", || {
            f.rec.slow_notices.load(Ordering::SeqCst) == 1
        });
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(f.rec.loaded.lock().unwrap().len(), 1, "no reload");
        assert_ne!(
            f.player.mpv_property("lavfi-complex").unwrap_or_default(),
            ""
        );
        f.player.shutdown();
    });
}

#[test]
fn files_that_are_not_merged_are_never_judged_slow() {
    run_merged_sample(60, INSTA_LRV, |f, _| {
        f.player.simulate_slow_playback();
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(f.rec.slow_notices.load(Ordering::SeqCst), 0);
        assert_eq!(f.rec.loaded.lock().unwrap().len(), 1);
        f.player.shutdown();
    });
}
