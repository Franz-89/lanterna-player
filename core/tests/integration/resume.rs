//! Position memory and resume.

use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::Duration;

use crate::common::http::{loopback_file_server, mpv_has_http};
use crate::common::mpv::run_mpv;
use crate::common::paths::sample;
use crate::support::*;
use lanterna_core::{EndReason, ResumeRules, ResumeStore};

#[test]
fn resume_is_written_and_applied_on_reopen() {
    run_mpv(120, |dll| {
        let data = tempfile::tempdir().unwrap();
        let make = |dll: &Path| start_player(resume_config(dll, data.path(), TEST_RESUME_RULES));

        let (p, rec) = make(&dll);
        p.open(&sample("h264-1080p.mp4", true)).unwrap();
        wait_for(20, "loaded", || !rec.loaded.lock().unwrap().is_empty());
        p.seek_absolute(20.0).unwrap();
        wait_for(10, "seek", || (p.state().position - 20.0).abs() < 1.5);
        wait_for(10, "resume.json written", || {
            let store = ResumeStore::load(data.path());
            store.len() == 1
                && std::fs::read_to_string(data.path().join("resume.json"))
                    .unwrap()
                    .contains("\"position\":")
        });
        p.set_paused(true).unwrap();
        p.shutdown();
        drop(p);

        let (p, rec) = make(&dll);
        p.open(&sample("h264-1080p.mp4", true)).unwrap();
        wait_for(20, "loaded again", || {
            !rec.loaded.lock().unwrap().is_empty()
        });
        wait_for(10, "resumed near 20s", || {
            let pos = p.state().position;
            (18.0..26.0).contains(&pos)
        });
        p.shutdown();
    });
}

#[test]
fn save_resume_now_writes_the_current_position_and_keeps_playing() {
    run_mpv(120, |dll| {
        let data = tempfile::tempdir().unwrap();
        let (p, rec) = start_player(resume_config(&dll, data.path(), TEST_RESUME_RULES));
        p.open(&sample("h264-1080p.mp4", true)).unwrap();
        wait_for(20, "loaded", || !rec.loaded.lock().unwrap().is_empty());
        p.seek_absolute(12.0).unwrap();
        wait_for(10, "seek", || (p.state().position - 12.0).abs() < 1.5);
        p.set_paused(true).unwrap();
        p.save_resume_now();
        let saved = ResumeStore::load(data.path());
        assert_eq!(saved.len(), 1);
        let text = std::fs::read_to_string(data.path().join("resume.json")).unwrap();
        let position: f64 = text
            .split("\"position\":")
            .nth(1)
            .unwrap()
            .split([',', '}'])
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!((10.0..14.0).contains(&position), "saved {position}");
        // Not stopped: the player still answers.
        p.set_paused(false).unwrap();
        wait_for(10, "playing again", || !p.state().paused);
        p.shutdown();
    });
}

#[test]
fn reaching_the_end_clears_the_resume_entry() {
    run_mpv(120, |dll| {
        let data = tempfile::tempdir().unwrap();
        let rules = ResumeRules {
            min_duration: 0.0,
            min_position: 2.0,
            end_margin: 1.0,
            max_fraction: 0.95,
        };
        let (p, rec) = start_player(resume_config(&dll, data.path(), rules));
        p.open(&sample("multi-audio-subs.mkv", true)).unwrap();
        wait_for(20, "loaded", || !rec.loaded.lock().unwrap().is_empty());
        p.seek_absolute(10.0).unwrap();
        wait_for(10, "entry stored", || {
            ResumeStore::load(data.path()).len() == 1
        });
        p.set_speed(4.0).unwrap();
        p.seek_absolute(18.0).unwrap();
        wait_for(30, "end of file", || {
            rec.eof.lock().unwrap().contains(&EndReason::Eof)
        });
        assert!(p.state().eof_reached);
        wait_for(10, "position cleared, speed retained", || {
            let store = ResumeStore::load(data.path());
            let path = sample("multi-audio-subs.mkv", true);
            store.preferences(&path).speed == Some(4.0)
                && std::fs::read_to_string(data.path().join("resume.json"))
                    .is_ok_and(|text| text.contains("\"duration\":0.0"))
        });
        p.shutdown();
    });
}

/// Pressing play on the last frame of a finished file starts it again from the beginning.
#[test]
fn resuming_at_the_end_plays_again_from_the_start() {
    run_mpv(120, |dll| {
        let f = start(&dll, |_| {});
        open_and_wait(&f, "multi-audio-subs.mkv");
        f.player.set_speed(4.0).unwrap();
        f.player.seek_absolute(18.0).unwrap();
        wait_for(30, "end of file", || {
            f.rec.eof.lock().unwrap().contains(&EndReason::Eof)
        });
        wait_for(10, "paused at the end", || {
            let st = f.player.state();
            st.eof_reached && st.paused
        });
        f.player.set_speed(1.0).unwrap();
        f.player.toggle_pause().unwrap();
        wait_for(10, "playing from the start", || {
            let st = f.player.state();
            !st.paused && !st.eof_reached && st.position < 5.0
        });
        // The same through `set_paused(false)`, which media keys use.
        f.player.seek_absolute(19.5).unwrap();
        wait_for(30, "end of file again", || f.player.state().eof_reached);
        f.player.set_paused(false).unwrap();
        wait_for(10, "playing from the start again", || {
            let st = f.player.state();
            !st.paused && !st.eof_reached && st.position < 5.0
        });
        f.player.shutdown();
    });
}

#[test]
fn resume_uses_start_option_without_a_seek() {
    run_mpv(120, |dll| {
        let data = tempfile::tempdir().unwrap();
        let config = |dll: &Path| resume_config(dll, data.path(), TEST_RESUME_RULES);
        let (p, rec) = start_player(config(&dll));
        p.open(&sample("h264-1080p.mp4", true)).unwrap();
        wait_for(20, "loaded", || !rec.loaded.lock().unwrap().is_empty());
        p.seek_absolute(20.0).unwrap();
        wait_for(10, "seek", || (p.state().position - 20.0).abs() < 1.5);
        p.set_paused(true).unwrap();
        p.shutdown();
        drop(p);

        let (p, rec) = start_player(config(&dll));
        p.open(&sample("h264-1080p.mp4", true)).unwrap();
        wait_for(20, "loaded", || !rec.loaded.lock().unwrap().is_empty());
        let info = rec.loaded.lock().unwrap()[0].clone();
        let r = info.resume_position.expect("resume position");
        assert!((r - 20.0).abs() < 2.5, "{r}");
        // The position is known at load time, before any time-pos update.
        assert!(
            (p.state().position - r).abs() < 3.0,
            "state {}",
            p.state().position
        );
        // `start=` gives one playback start; a post-load seek would add a second restart.
        wait_for(10, "restart", || rec.restarts.load(Ordering::SeqCst) >= 1);
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(
            rec.restarts.load(Ordering::SeqCst),
            1,
            "a seek happened after loading"
        );
        wait_for(10, "playing from the resume point", || {
            p.state().position > r - 1.0
        });
        // The stored position survived the start-up (the guard protected it).
        assert!(ResumeStore::load(data.path()).len() == 1);
        p.shutdown();

        // With remember_position off the file starts from the beginning.
        let mut cfg = config(&dll);
        cfg.settings.remember_position = false;
        let (p, rec) = start_player(cfg);
        p.open(&sample("h264-1080p.mp4", true)).unwrap();
        wait_for(20, "loaded", || !rec.loaded.lock().unwrap().is_empty());
        assert_eq!(rec.loaded.lock().unwrap()[0].resume_position, None);
        p.shutdown();
    });
}

#[test]
fn remembered_speed_carries_in_playlist_and_restores_on_direct_open() {
    run_mpv(90, |dll| {
        let f = start(&dll, |cfg| cfg.settings.remember_position = false);
        let source = sample("h264-1080p.mp4", true);
        let make = |name| {
            let path = f.data.path().join(name);
            std::fs::copy(&source, &path).unwrap();
            path
        };
        let a = make("a.mp4");
        let b = make("b.mp4");
        let c = make("c.mp4");
        let player = &f.player;
        let wait_loaded_at = |path: &Path, speed| {
            let expected = path.to_str().unwrap();
            wait_for(20, "file loaded at expected speed", || {
                let state = player.state();
                state.path.as_deref() == Some(expected)
                    && state.speed == speed
                    && f.rec
                        .loaded
                        .lock()
                        .unwrap()
                        .last()
                        .is_some_and(|info| info.path == expected)
            });
        };
        player.open_files([&a, &b]).unwrap();
        wait_loaded_at(&a, 1.0);
        player.set_speed(1.5).unwrap();
        assert!(player.next_in_folder().unwrap());
        wait_loaded_at(&b, 1.5);
        player.set_speed(0.75).unwrap();
        player.open(&c).unwrap();
        wait_loaded_at(&c, 1.0);
        player.open(&b).unwrap();
        wait_loaded_at(&b, 0.75);
        assert!(player.previous_in_folder().unwrap());
        wait_loaded_at(&a, 0.75);
        player.shutdown();

        let (reopened, rec) = start_player(resume_config(&dll, f.data.path(), TEST_RESUME_RULES));
        reopened.open(&a).unwrap();
        wait_for(20, "reopened at saved speed", || {
            !rec.loaded.lock().unwrap().is_empty() && reopened.state().speed == 1.5
        });
        reopened.shutdown();
    });
}

#[test]
fn http_address_resumes_and_preserves_its_library_identity() {
    run_mpv(90, |dll| {
        if !mpv_has_http(&dll) {
            return;
        }
        let server = loopback_file_server();
        let served_url = server.set_file(sample("h264-1080p.mp4", true), "video/mp4", None);
        let target = served_url.strip_prefix("http://").unwrap();
        let url = format!("http://test:password@{target}?token=test#fragment");
        let data = tempfile::tempdir().unwrap();
        let config = || resume_config(&dll, data.path(), TEST_RESUME_RULES);
        let (player, rec) = start_player(config());
        player.open_address(&url).unwrap();
        wait_for(20, "HTTP file loaded", || {
            !rec.loaded.lock().unwrap().is_empty()
        });
        assert_eq!(rec.loaded.lock().unwrap()[0].path, url);
        assert_eq!(
            player.statistics().unwrap().unwrap().source_label(),
            served_url
        );
        assert!(player.state().address_seekable);
        assert!(player.state().address_preview);
        assert!(player.playlist().is_none());
        player.set_speed(1.75).unwrap();
        player.seek_absolute(12.0).unwrap();
        wait_for(10, "HTTP seek", || {
            (player.state().position - 12.0).abs() < 1.0
        });
        player.shutdown();

        let store = ResumeStore::load(data.path());
        assert_eq!(store.get(&url).unwrap().speed, Some(1.75));
        let (player, rec) = start_player(config());
        player.open_address(&url).unwrap();
        wait_for(20, "HTTP file reopened", || {
            !rec.loaded.lock().unwrap().is_empty()
        });
        assert!((10.0..14.0).contains(&rec.loaded.lock().unwrap()[0].resume_position.unwrap()));
        assert_eq!(player.state().speed, 1.75);
        assert!(
            player
                .open_address("rtsp://localhost/live")
                .unwrap_err()
                .is_open_refused()
        );
        assert_eq!(player.state().path.as_deref(), Some(url.as_str()));
        let (base, _) = served_url.rsplit_once('/').unwrap();
        player.open_address(&format!("{base}/missing")).unwrap();
        wait_for(15, "network-specific error", || {
            rec.errors
                .lock()
                .unwrap()
                .iter()
                .any(|err| err.starts_with("cannot play network address"))
        });
        player.shutdown();
    });
}

#[test]
fn the_position_of_a_tv_is_saved_while_the_player_waits() {
    run_mpv(120, |dll| {
        let data = tempfile::tempdir().unwrap();
        let (p, rec) = start_player(resume_config(&dll, data.path(), TEST_RESUME_RULES));
        p.open(&sample("h264-1080p.mp4", true)).unwrap();
        wait_for(20, "loaded", || !rec.loaded.lock().unwrap().is_empty());
        p.set_paused(true).unwrap();
        wait_for(10, "paused", || p.state().paused);
        let load = p.loaded_at().expect("a file is loaded");
        let saved = || {
            p.save_resume_now();
            let text = std::fs::read_to_string(data.path().join("resume.json")).unwrap();
            let after = text.split("\"position\":").nth(1).unwrap();
            let number = after.split([',', '}']).next().unwrap();
            number.trim().parse::<f64>().unwrap()
        };
        p.set_position_elsewhere(load, 17.0);
        assert_eq!(saved(), 17.0);
        // Another load is not touched.
        p.set_position_elsewhere(load - Duration::from_secs(1), 3.0);
        assert_eq!(saved(), 17.0);
        // The playback goes on here: its own position counts again.
        p.seek_absolute(9.0).unwrap();
        wait_for(10, "seek", || (p.state().position - 9.0).abs() < 1.5);
        assert!((saved() - 9.0).abs() < 1.5);
        // The TV is done: the file goes to its position, which is the one saved even before it is there.
        p.move_from_elsewhere(load, 21.0);
        assert_eq!(saved(), 21.0);
        wait_for(10, "the position of the TV", || {
            (p.state().position - 21.0).abs() < 0.5
        });
        p.set_paused(false).unwrap();
        wait_for(10, "playing on", || saved() > 21.2);
        // While it plays here nothing else counts.
        p.set_position_elsewhere(load, 3.0);
        assert!(saved() > 21.0);
        p.set_paused(true).unwrap();
        wait_for(10, "paused again", || p.state().paused);
        // Closing while a TV plays keeps the position of the TV.
        p.set_position_elsewhere(load, 14.0);
        p.shutdown();
        let text = std::fs::read_to_string(data.path().join("resume.json")).unwrap();
        assert!(text.contains("14.0"), "{text}");
    });
}
