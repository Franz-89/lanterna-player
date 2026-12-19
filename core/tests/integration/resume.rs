//! Position memory and resume.

use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use lanterna_core::{
    EndReason, Player, PlayerConfig, ResumeRules, ResumeStore,
};
use crate::common::mpv::run_mpv;
use crate::common::paths::sample;
use crate::support::*;

#[test]
fn resume_is_written_and_applied_on_reopen() {
    run_mpv(120, |dll| {
        let data = tempfile::tempdir().unwrap();
        let rules = ResumeRules { min_duration: 0.0, min_position: 5.0, end_margin: 3.0, max_fraction: 0.95 };
        let make = |dll: &Path| {
            let mut cfg = PlayerConfig::new(dll.to_path_buf(), data.path().to_path_buf());
            cfg.resume_rules = rules;
            let rec = Arc::new(Recorder::default());
            (Player::new(cfg, rec.clone()).unwrap(), rec)
        };

        let (p, rec) = make(&dll);
        p.open(&sample("h264-1080p.mp4", true)).unwrap();
        wait_for(20, "loaded", || !rec.loaded.lock().unwrap().is_empty());
        p.seek_absolute(20.0).unwrap();
        wait_for(10, "seek", || (p.state().position - 20.0).abs() < 1.5);
        wait_for(10, "resume.json written", || {
            let store = ResumeStore::load(data.path());
            store.len() == 1 && std::fs::read_to_string(data.path().join("resume.json")).unwrap().contains("\"position\":")
        });
        p.set_paused(true).unwrap();
        p.shutdown();
        drop(p);

        let (p, rec) = make(&dll);
        p.open(&sample("h264-1080p.mp4", true)).unwrap();
        wait_for(20, "loaded again", || !rec.loaded.lock().unwrap().is_empty());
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
        let mut cfg = PlayerConfig::new(dll.to_path_buf(), data.path().to_path_buf());
        cfg.resume_rules = ResumeRules { min_duration: 0.0, min_position: 5.0, end_margin: 3.0, max_fraction: 0.95 };
        let rec = Arc::new(Recorder::default());
        let p = Player::new(cfg, rec.clone()).unwrap();
        p.open(&sample("h264-1080p.mp4", true)).unwrap();
        wait_for(20, "loaded", || !rec.loaded.lock().unwrap().is_empty());
        p.seek_absolute(12.0).unwrap();
        wait_for(10, "seek", || (p.state().position - 12.0).abs() < 1.5);
        p.set_paused(true).unwrap();
        p.save_resume_now();
        let saved = ResumeStore::load(data.path());
        assert_eq!(saved.len(), 1);
        let text = std::fs::read_to_string(data.path().join("resume.json")).unwrap();
        let position: f64 = text.split("\"position\":").nth(1).unwrap().split([',', '}']).next().unwrap().parse().unwrap();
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
        let mut cfg = PlayerConfig::new(dll.clone(), data.path().to_path_buf());
        cfg.resume_rules = ResumeRules { min_duration: 0.0, min_position: 2.0, end_margin: 1.0, max_fraction: 0.95 };
        let rec = Arc::new(Recorder::default());
        let p = Player::new(cfg, rec.clone()).unwrap();
        p.open(&sample("multi-audio-subs.mkv", true)).unwrap();
        wait_for(20, "loaded", || !rec.loaded.lock().unwrap().is_empty());
        p.seek_absolute(10.0).unwrap();
        wait_for(10, "entry stored", || ResumeStore::load(data.path()).len() == 1);
        p.set_speed(4.0).unwrap();
        p.seek_absolute(18.0).unwrap();
        wait_for(30, "end of file", || rec.eof.lock().unwrap().contains(&EndReason::Eof));
        assert!(p.state().eof_reached);
        wait_for(10, "entry cleared", || ResumeStore::load(data.path()).is_empty());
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
        wait_for(30, "end of file", || f.rec.eof.lock().unwrap().contains(&EndReason::Eof));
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
        let config = |dll: &Path| {
            let mut cfg = PlayerConfig::new(dll.to_path_buf(), data.path().to_path_buf());
            cfg.resume_rules = ResumeRules { min_duration: 0.0, min_position: 5.0, end_margin: 3.0, max_fraction: 0.95 };
            cfg
        };
        let rec = Arc::new(Recorder::default());
        let p = Player::new(config(&dll), rec.clone()).unwrap();
        p.open(&sample("h264-1080p.mp4", true)).unwrap();
        wait_for(20, "loaded", || !rec.loaded.lock().unwrap().is_empty());
        p.seek_absolute(20.0).unwrap();
        wait_for(10, "seek", || (p.state().position - 20.0).abs() < 1.5);
        p.set_paused(true).unwrap();
        p.shutdown();
        drop(p);

        let rec = Arc::new(Recorder::default());
        let p = Player::new(config(&dll), rec.clone()).unwrap();
        p.open(&sample("h264-1080p.mp4", true)).unwrap();
        wait_for(20, "loaded", || !rec.loaded.lock().unwrap().is_empty());
        let info = rec.loaded.lock().unwrap()[0].clone();
        let r = info.resume_position.expect("resume position");
        assert!((r - 20.0).abs() < 2.5, "{r}");
        // The position is known at load time, before any time-pos update.
        assert!((p.state().position - r).abs() < 3.0, "state {}", p.state().position);
        // `start=` gives one playback start; a post-load seek would add a second restart.
        wait_for(10, "restart", || rec.restarts.load(Ordering::SeqCst) >= 1);
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(rec.restarts.load(Ordering::SeqCst), 1, "a seek happened after loading");
        wait_for(10, "playing from the resume point", || p.state().position > r - 1.0);
        // The stored position survived the start-up (the guard protected it).
        assert!(ResumeStore::load(data.path()).len() == 1);
        p.shutdown();

        // With remember_position off the file starts from the beginning.
        let rec = Arc::new(Recorder::default());
        let mut cfg = config(&dll);
        cfg.settings.remember_position = false;
        let p = Player::new(cfg, rec.clone()).unwrap();
        p.open(&sample("h264-1080p.mp4", true)).unwrap();
        wait_for(20, "loaded", || !rec.loaded.lock().unwrap().is_empty());
        assert_eq!(rec.loaded.lock().unwrap()[0].resume_position, None);
        p.shutdown();
    });
}
