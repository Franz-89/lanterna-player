//! Split recordings played by real libmpv.

use std::path::Path;

use crate::common::mpv::run_mpv;
use crate::common::paths::{sample, sample_or_skip};
use crate::support::*;
use lanterna_core::engine::mpv::MpvLib;
use lanterna_core::media::address::display_name;
use lanterna_core::{ProjectionKind, ResumeRules, ResumeStore, SeekPrecision, ThumbnailGenerator};

const GOPRO: [&str; 2] = ["split/gopro/GX011234.MP4", "split/gopro/gx021234.mp4"];
const GOPRO_TAGGED: [&str; 2] = [
    "split/gopro-tagged/GX011234.MP4",
    "split/gopro-tagged/gx021234.mp4",
];
const DJI: [&str; 2] = [
    "split/dji/CAM_20990101000000_0001_D_001.OSV",
    "split/dji/CAM_20990101000000_0001_D_002.OSV",
];
const INSTA360: [&str; 2] = [
    "split/insta360/VID_20990101_000000_00_001.insv",
    "split/insta360/vid_20990101_000003_10_002.INSV",
];

#[test]
fn gopro_open_part_two_seek_across_boundary_and_resume_from_first_part() {
    if !GOPRO.iter().all(|n| sample_or_skip(n, true)) {
        return;
    }
    run_mpv(45, |dll| {
        let f = start(&dll, |cfg| {
            cfg.settings.remember_position = true;
            cfg.resume_rules = ResumeRules {
                min_duration: 0.0,
                min_position: 0.1,
                end_margin: 0.1,
                max_fraction: 0.99,
            };
        });
        f.player.set_paused(true).unwrap();
        let info = open_and_wait(&f, GOPRO[1]);
        let first = sample(GOPRO[0], true);
        assert_eq!(Path::new(&info.path), first);
        assert!((info.duration - 6.0).abs() < 0.05, "{info:?}");
        assert_eq!(info.title, None);
        assert_eq!(display_name(Path::new(&info.path)), "GX011234.MP4");
        assert!(info.chapters.is_empty(), "{:?}", info.chapters);
        wait_for(5, "start of the second GoPro part", || {
            (f.player.state().position - 2.0).abs() < 0.08
        });
        assert_eq!(
            f.player.state().path.as_deref().map(Path::new),
            Some(first.as_path())
        );
        assert_eq!(
            f.player.playlist().unwrap().items(),
            std::slice::from_ref(&first)
        );
        for position in [0.8, 3.0] {
            f.player
                .seek_absolute_with(position, SeekPrecision::Exact)
                .unwrap();
            wait_for(5, "seek across GoPro parts", || {
                (f.player.state().position - position).abs() < 0.08
            });
        }
        f.player.save_resume_now();
        let store = ResumeStore::load(f.data.path());
        assert_eq!(store.len(), 1);
        let reopened = open_and_wait(&f, GOPRO[0]);
        assert!((reopened.resume_position.unwrap() - 3.0).abs() < 0.08);
        let later_part = open_and_wait(&f, GOPRO[1]);
        assert!(later_part.resume_position.is_none());
        wait_for(5, "part selection overrides resume", || {
            (f.player.state().position - 2.0).abs() < 0.08
        });
        f.player.shutdown();
    });
}

#[test]
fn joined_recording_keeps_the_embedded_title_from_the_first_part() {
    if !GOPRO_TAGGED.iter().all(|n| sample_or_skip(n, true)) {
        return;
    }
    run_mpv(45, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, GOPRO_TAGGED[1]);
        assert_eq!(Path::new(&info.path), sample(GOPRO_TAGGED[0], true));
        assert_eq!(info.title.as_deref(), Some("Trail ride"));
    });
}

#[test]
fn explicit_playlist_keeps_one_row_and_starts_at_the_selected_part() {
    if !GOPRO.iter().all(|n| sample_or_skip(n, true)) {
        return;
    }
    run_mpv(45, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("other.mp4");
        let [first, second] = GOPRO.map(|n| sample(n, true));
        std::fs::copy(&first, &other).unwrap();
        let f = start(&dll, |_| {});
        f.player.set_paused(true).unwrap();
        f.player.open_files([&second, &other, &first]).unwrap();
        wait_for(5, "explicit playlist starts at the selected part", || {
            (f.player.state().position - 2.0).abs() < 0.08
        });
        let list = f.player.playlist().unwrap();
        assert_eq!(list.items(), [first.clone(), other.clone()]);
        assert_eq!(list.current(), Some(first.as_path()));

        f.player
            .set_selection(&[other.clone(), second, first.clone()])
            .unwrap();
        let list = f.player.playlist().unwrap();
        assert_eq!(list.items(), [other, first.clone()]);
        assert_eq!(list.current(), Some(first.as_path()));
    });
}

#[test]
fn split_thumbnails_decode_the_later_part_with_its_camera_filter() {
    for (names, height) in [(GOPRO, 192), (INSTA360, 180), (DJI, 180)] {
        if !names.iter().all(|n| sample_or_skip(n, true)) {
            continue;
        }
        run_mpv(45, move |dll| {
            let cache = tempfile::tempdir().unwrap();
            let generator =
                ThumbnailGenerator::new(MpvLib::load(&dll).unwrap(), cache.path()).unwrap();
            let first = sample(names[0], true);
            let early = generator.thumbnail_at(&first, 0.0).unwrap();
            let later = generator.thumbnail_at(&first, 5.5).unwrap();
            assert_ne!(early, later);
            assert_eq!(generator.thumbnail_at(&first, 5.9).unwrap(), later);
            let early = std::fs::read(early).unwrap();
            let later = std::fs::read(later).unwrap();
            assert_eq!(jpeg_height(&early), height);
            assert_eq!(jpeg_height(&later), height);
            if names == GOPRO {
                assert_ne!(early, later);
            }
        });
    }
}

fn jpeg_height(jpeg: &[u8]) -> u16 {
    // The image VO writes baseline JPEGs with dimensions in the SOF0 segment.
    let start = jpeg.windows(2).position(|m| m == [0xff, 0xc0]).unwrap();
    u16::from_be_bytes(jpeg[start + 5..start + 7].try_into().unwrap())
}

#[test]
fn dji_and_insta360_split_recordings_keep_the_merged_picture() {
    for names in [DJI, INSTA360] {
        if !names.iter().all(|n| sample_or_skip(n, true)) {
            continue;
        }
        run_mpv(45, move |dll| {
            let f = start(&dll, |cfg| cfg.settings.hardware_decoding = false);
            f.player.set_paused(true).unwrap();
            let info = open_and_wait(&f, names[1]);
            assert_eq!(Path::new(&info.path), sample(names[0], true));
            assert_eq!(info.projection.kind, ProjectionKind::DualFisheye);
            assert_eq!(info.video_width, info.video_height * 2);
            assert!(!info.insta360_missing_twin && !info.insta360_missing_lens);
            assert!((info.duration - 6.0).abs() < 0.14, "{info:?}");
            assert!(info.chapters.is_empty());
            wait_for(8, "start of the second fisheye part", || {
                (f.player.state().position - 3.0).abs() < 0.14
            });
            wait_for(8, "actual output from both lenses", || {
                f.player
                    .mpv_property("video-out-params/w")
                    .is_ok_and(|width| width.parse() == Ok(info.video_width))
            });
            for position in [1.0, 4.0] {
                f.player
                    .seek_absolute_with(position, SeekPrecision::Exact)
                    .unwrap();
                wait_for(8, "seek across fisheye parts", || {
                    (f.player.state().position - position).abs() < 0.14
                });
            }
            assert!(f.rec.errors.lock().unwrap().is_empty());
            f.player.shutdown();
        });
    }
}
