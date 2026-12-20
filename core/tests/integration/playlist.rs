//! Folder navigation and explicit playlists.

use std::path::PathBuf;

use crate::common::mpv::run_mpv;
use crate::common::paths::{sample, sample_or_skip};
use crate::support::*;

/// Copies the sample under each episode name into a fresh folder (kept alive by the returned guard).
fn copy_episode_samples<const N: usize>(names: [&str; N]) -> (tempfile::TempDir, [PathBuf; N]) {
    let dir = tempfile::tempdir().unwrap();
    let paths = names.map(|name| dir.path().join(name));
    for path in &paths {
        std::fs::copy(sample("multi-audio-subs.mkv", true), path).unwrap();
    }
    (dir, paths)
}

#[test]
fn folder_navigation_walks_natural_order() {
    run_mpv(120, |dll| {
        let (_dir, [ep2, _ep10]) = copy_episode_samples(["ep2.mkv", "ep10.mkv"]);
        let f = start(&dll, |_| {});
        f.player.open(&ep2).unwrap();
        wait_for(20, "ep2 loaded", || f.rec.loaded.lock().unwrap().len() == 1);
        assert!(!f.player.previous_in_folder().unwrap());
        assert!(f.player.next_in_folder().unwrap());
        wait_for(20, "ep10 loaded", || {
            f.rec.loaded.lock().unwrap().len() == 2
        });
        assert!(f.rec.loaded.lock().unwrap()[1].path.ends_with("ep10.mkv"));
        assert!(!f.player.next_in_folder().unwrap());
        assert!(f.player.previous_in_folder().unwrap());
        wait_for(20, "back to ep2", || {
            f.rec.loaded.lock().unwrap().len() == 3
        });
        f.player.shutdown();
    });
}

#[test]
fn explicit_playlist_replaces_folder_order_and_can_repeat() {
    run_mpv(90, |dll| {
        let (_dir, paths) = copy_episode_samples(["ep1.mkv", "ep2.mkv", "ep10.mkv"]);
        let f = start(&dll, |_| {});
        f.player.set_repeat(lanterna_core::Repeat::Folder).unwrap();
        f.player.open_files([&paths[2], &paths[0]]).unwrap();
        wait_for(20, "ep10 loaded", || {
            f.rec.loaded.lock().unwrap().len() == 1
        });
        assert!(f.rec.loaded.lock().unwrap()[0].path.ends_with("ep10.mkv"));
        assert_eq!(f.player.folder_position(), Some((0, 2)));
        assert!(f.player.next_in_folder().unwrap());
        wait_for(20, "ep1 loaded", || f.rec.loaded.lock().unwrap().len() == 2);
        assert!(f.rec.loaded.lock().unwrap()[1].path.ends_with("ep1.mkv"));
        assert!(f.player.next_in_folder().unwrap());
        wait_for(20, "ep10 loaded again", || {
            f.rec.loaded.lock().unwrap().len() == 3
        });
        assert!(f.rec.loaded.lock().unwrap()[2].path.ends_with("ep10.mkv"));
        f.player.shutdown();
    });
}

#[test]
fn playlist_jump_keeps_playback_order_and_ignores_a_stale_row() {
    run_mpv(60, |dll| {
        let (_dir, paths) = copy_episode_samples(["ep1.mkv", "ep2.mkv", "ep10.mkv"]);
        let f = start(&dll, |_| {});
        f.player
            .open_files([&paths[2], &paths[0], &paths[1]])
            .unwrap();
        wait_for(20, "first playlist file loaded", || {
            f.rec.loaded.lock().unwrap().len() == 1
        });
        assert!(!f.player.play_playlist_item(2, &paths[0]).unwrap());
        assert!(f.player.play_playlist_item(2, &paths[1]).unwrap());
        wait_for(20, "selected playlist file loaded", || {
            f.rec.loaded.lock().unwrap().len() == 2
        });
        assert!(f.rec.loaded.lock().unwrap()[1].path.ends_with("ep2.mkv"));
        let list = f.player.playlist().unwrap();
        assert_eq!(list.index(), 2);
        assert_eq!(
            list.items(),
            [paths[2].clone(), paths[0].clone(), paths[1].clone()]
        );
        f.player.set_shuffle(true).unwrap();
        let shuffled = f.player.playlist().unwrap();
        assert_eq!(shuffled.index(), 0);
        assert_eq!(shuffled.current(), Some(paths[1].as_path()));
    });
}

const EPISODE_1: &str = "series/Some Show - S01E01 - Pilot.mkv";
const EPISODE_2: &str = "series/Some Show - S01E02 - Second.mkv";
const EPISODE_10: &str = "series/Some Show - S01E10 - Tenth.mkv";

#[test]
fn episode_samples_open_in_season_order_with_their_skippable_chapters() {
    if ![EPISODE_1, EPISODE_2, EPISODE_10]
        .iter()
        .all(|name| sample_or_skip(name, true))
    {
        return;
    }
    run_mpv(120, |dll| {
        let f = start(&dll, |_| {});
        f.player.open(&sample(EPISODE_1, true)).unwrap();
        wait_for(20, "episode 1 loaded", || {
            f.rec.loaded.lock().unwrap().len() == 1
        });
        let info = f.rec.loaded.lock().unwrap()[0].clone();
        let segments = lanterna_core::media::chapters::skip_segments(&info.chapters, info.duration);
        let kinds: Vec<_> = segments.iter().map(|s| s.kind).collect();
        assert_eq!(
            kinds,
            [
                lanterna_core::media::chapters::ChapterKind::Recap,
                lanterna_core::media::chapters::ChapterKind::Intro,
                lanterna_core::media::chapters::ChapterKind::Credits,
            ]
        );
        assert!(f.player.next_in_folder().unwrap());
        wait_for(20, "episode 2 loaded", || {
            f.rec.loaded.lock().unwrap().len() == 2
        });
        let second = f.rec.loaded.lock().unwrap()[1].clone();
        assert!(second.path.ends_with("S01E02 - Second.mkv"));
        assert!(
            lanterna_core::media::chapters::skip_segments(&second.chapters, second.duration)
                .is_empty()
        );
        assert!(f.player.next_in_folder().unwrap());
        wait_for(20, "episode 10 loaded", || {
            f.rec.loaded.lock().unwrap().len() == 3
        });
        assert!(
            f.rec.loaded.lock().unwrap()[2]
                .path
                .ends_with("S01E10 - Tenth.mkv")
        );
        f.player.shutdown();
    });
}
