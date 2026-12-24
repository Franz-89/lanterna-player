#[test]
fn near_end_is_the_resume_limit() {
    let r = ResumeRules::default();
    assert!(!r.is_near_end(600.0, 3600.0));
    assert!(r.is_near_end(3575.0, 3600.0), "within 30 s of the end");
    assert!(r.is_near_end(3600.0, 3600.0));
    // 95 % of a 10 h file comes before the last 30 s.
    assert!(r.is_near_end(34200.0, 36000.0) && !r.is_near_end(34100.0, 36000.0));
    assert!(
        !r.is_near_end(100.0, 0.0) && !r.is_near_end(100.0, f64::NAN),
        "unknown duration"
    );
    // should_resume is the same limit seen from the other side.
    assert!(r.should_resume(3419.0, 3600.0) && !r.should_resume(3420.0, 3600.0));
}

use super::*;
use crate::common::util::file_key;

#[test]
fn rules_default_thresholds() {
    let r = ResumeRules::default();
    assert!(!r.should_resume(10.0, 3600.0));
    assert!(!r.should_resume(15.0, 3600.0));
    assert!(r.should_resume(15.5, 3600.0));
    assert!(r.should_resume(1000.0, 3600.0));
    assert!(!r.should_resume(3575.0, 3600.0)); // within 30 s of the end
    assert!(!r.should_resume(80.0, 100.0)); // 20 s left
    assert!(!r.should_resume(96.0, 100.0));
    assert!(!r.should_resume(20.0, 0.0));
    assert!(!r.should_resume(f64::NAN, 100.0));
}

#[test]
fn minimum_duration_is_inclusive_for_resume() {
    let r = ResumeRules {
        min_duration: AUDIO_MIN_RESUME_DURATION,
        ..ResumeRules::default()
    };
    assert_eq!(ResumeRules::default().min_duration, 0.0);
    assert!(!r.accepts_duration(1199.9));
    assert!(r.accepts_duration(1200.0));
    assert!(!r.should_resume(120.0, 1199.9));
    assert!(r.should_resume(120.0, 1200.0));
}

#[test]
fn ninety_five_percent_rule_binds_for_long_files() {
    let r = ResumeRules::default();
    // 10 h file: 95 % is 34200 s, which is more than 30 s before the end only until 35970.
    assert!(r.should_resume(34000.0, 36000.0));
    assert!(!r.should_resume(34300.0, 36000.0));
}

#[test]
fn roundtrip_and_clear() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = ResumeStore::load(dir.path());
    assert!(s.is_empty());
    s.set("a", 100.0, 3600.0);
    s.set("b", 5.0, 3600.0);
    s.save().unwrap();
    let mut s2 = ResumeStore::load(dir.path());
    assert_eq!(s2.len(), 2);
    let r = ResumeRules::default();
    assert_eq!(s2.resume_position("a", &r), Some(100.0));
    assert_eq!(s2.resume_position("b", &r), None);
    assert_eq!(s2.resume_position("zzz", &r), None);
    assert!(s2.clear("a"));
    assert!(!s2.clear("a"));
    s2.save().unwrap();
    assert_eq!(ResumeStore::load(dir.path()).len(), 1);
}

#[test]
fn legacy_entries_load_and_absent_preferences_stay_off_disk() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(RESUME_FILE);
    std::fs::write(
        &path,
        r#"{"entries":{"key":{"position":100.0,"duration":600.0,"updated_at":1}}}"#,
    )
    .unwrap();
    let store = ResumeStore::load(dir.path());
    assert_eq!(
        store.resume_position("key", &ResumeRules::default()),
        Some(100.0)
    );
    assert_eq!(
        store.get("key").unwrap().preferences(),
        FilePrefs::default()
    );
    store.save().unwrap();
    let disk: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(disk["entries"]["key"].as_object().unwrap().len(), 3);
}

#[test]
fn preferences_survive_short_files_position_updates_and_eof() {
    let dir = tempfile::tempdir().unwrap();
    let short = dir.path().join("short.mp3");
    let video = dir.path().join("video.mkv");
    for path in [&short, &video] {
        std::fs::write(path, b"x").unwrap();
    }
    let prefs = FilePrefs {
        sub_delay: Some(-0.2),
        audio_delay: Some(0.15),
        audio_track: Some(2),
        subtitle_track: Some(SubtitleTrackChoice::Off),
        rotation: Some(270),
        speed: Some(1.5),
    };
    let video_prefs = FilePrefs {
        subtitle_track: Some(SubtitleTrackChoice::Track(3)),
        ..prefs
    };
    let mut store = ResumeStore::load(dir.path());
    store.set_preferences(&short, prefs).unwrap();
    store.set_preferences(&video, video_prefs).unwrap();
    let key = file_key(&video).unwrap();
    store.set(&key, 100.0, 3600.0);
    assert_eq!(
        store.resume_position(&key, &ResumeRules::default()),
        Some(100.0)
    );
    store.set(&key, 3580.0, 3600.0);
    assert_eq!(store.resume_position(&key, &ResumeRules::default()), None);
    assert!(store.clear_position(&key));
    assert!(!store.clear_position(&key));
    store.save().unwrap();

    let mut store = ResumeStore::load(dir.path());
    assert_eq!(store.len(), 2);
    assert_eq!(store.preferences(&short), prefs);
    assert_eq!(store.preferences(&video), video_prefs);
    assert_eq!(store.resume_position(&key, &ResumeRules::default()), None);
    store.set_preferences(&video, FilePrefs::default()).unwrap();
    assert_eq!(store.len(), 1);
    assert!(store.get(&key).is_none());
}

#[test]
fn neutral_preferences_are_unset_and_leave_positions_intact() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = ResumeStore::load(dir.path());
    let neutral = FilePrefs {
        sub_delay: Some(-0.0),
        audio_delay: Some(0.0),
        rotation: Some(0),
        ..FilePrefs::default()
    };
    store.set_preferences_for_key(
        "key",
        FilePrefs {
            rotation: Some(90),
            ..FilePrefs::default()
        },
    );
    store.set_preferences_for_key("key", neutral);
    assert!(store.is_empty());
    store.set("key", 100.0, 1000.0);
    store.set_preferences_for_key("key", neutral);
    assert_eq!(store.preferences_for_key("key"), FilePrefs::default());
    assert_eq!(
        store.resume_position("key", &ResumeRules::default()),
        Some(100.0)
    );

    let old = r#"{"entries":{"key":{"position":0.0,"duration":0.0,"updated_at":1,"sub_delay":0.0,"rotation":0}}}"#;
    std::fs::write(dir.path().join(RESUME_FILE), old).unwrap();
    assert!(ResumeStore::load(dir.path()).is_empty());
}

#[test]
fn preference_flush_batches_updates_and_retries_failed_writes() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = ResumeStore::load(dir.path());
    let prefs = FilePrefs {
        audio_delay: Some(0.25),
        ..FilePrefs::default()
    };
    store.set_preferences_for_key(
        "key",
        FilePrefs {
            audio_delay: Some(0.125),
            ..prefs
        },
    );
    store.set_preferences_for_key("key", prefs);
    assert!(ResumeStore::load(dir.path()).is_empty());
    // The temporary file has a name of its own now; a directory in the place of the file fails the rename.
    let blocked_path = dir.path().join(RESUME_FILE);
    std::fs::create_dir(&blocked_path).unwrap();
    assert!(store.flush().is_err());
    std::fs::remove_dir(&blocked_path).unwrap();
    store.flush().unwrap();
    assert_eq!(
        ResumeStore::load(dir.path()).preferences_for_key("key"),
        prefs
    );
    assert!(!store.dirty);
}

#[test]
fn preference_only_entries_count_towards_the_limit() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = ResumeStore::load(dir.path());
    store.set_preferences_for_key(
        "old",
        FilePrefs {
            rotation: Some(90),
            ..FilePrefs::default()
        },
    );
    store.set_at("old", 0.0, 0.0, 1);
    for i in 0..MAX_ENTRIES {
        store.set_at(&format!("k{i}"), 100.0, 1000.0, 2);
    }
    assert_eq!(store.len(), MAX_ENTRIES);
    assert!(store.get("old").is_none());
    store.set_preferences_for_key(
        "new",
        FilePrefs {
            audio_track: Some(1),
            ..FilePrefs::default()
        },
    );
    assert_eq!(store.len(), MAX_ENTRIES);
    assert!(store.get("new").is_some());
    assert!(store.get("k0").is_none());
}

#[test]
fn keeps_at_most_1000_dropping_oldest() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = ResumeStore::load(dir.path());
    for i in 0..1005u64 {
        s.set_at(&format!("k{i}"), 100.0, 1000.0, 1000 + i);
    }
    assert_eq!(s.len(), MAX_ENTRIES);
    assert!(s.get("k0").is_none());
    assert!(s.get("k4").is_none());
    assert!(s.get("k5").is_some());
    assert!(s.get("k1004").is_some());
}

#[test]
fn corrupt_file_gives_empty_store() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(RESUME_FILE), "{ not json").unwrap();
    assert!(ResumeStore::load(dir.path()).is_empty());
}

#[test]
fn corrupt_file_is_kept_as_bad_before_it_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(RESUME_FILE), "{ not json").unwrap();
    let mut s = ResumeStore::load(dir.path());
    s.set("a", 100.0, 3600.0);
    s.save().unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("resume.json.bad")).unwrap(),
        "{ not json"
    );
}

#[test]
fn one_bad_entry_does_not_lose_the_others() {
    let dir = tempfile::tempdir().unwrap();
    let text = r#"{"entries":{"good":{"position":50.0,"duration":900.0,"updated_at":7},"bad":{"position":"x"}}}"#;
    std::fs::write(dir.path().join(RESUME_FILE), text).unwrap();
    let s = ResumeStore::load(dir.path());
    assert_eq!(s.len(), 1);
    assert_eq!(s.get("good").unwrap().position, 50.0);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("resume.json.bad")).unwrap(),
        text
    );
}

#[cfg(unix)]
#[test]
fn an_unreadable_file_is_not_overwritten() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(RESUME_FILE);
    let text = r#"{"entries":{"a":{"position":50.0,"duration":900.0,"updated_at":7}}}"#;
    std::fs::write(&path, text).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&path).is_ok() {
        return; // running as root: the file stays readable
    }
    let mut s = ResumeStore::load(dir.path());
    s.set("b", 10.0, 900.0);
    assert!(s.save().is_err());
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
}

#[test]
fn a_position_saved_and_removed_in_one_session_stays_removed() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = ResumeStore::load(dir.path());
    s.set("film", 100.0, 3600.0);
    s.save().unwrap();
    assert!(s.clear("film"));
    s.save().unwrap();
    assert!(ResumeStore::load(dir.path()).get("film").is_none());
}

#[test]
fn two_instances_keep_each_others_positions() {
    let dir = tempfile::tempdir().unwrap();
    let mut seed = ResumeStore::load(dir.path());
    seed.set_at("shared", 10.0, 900.0, 100);
    seed.set_at("gone", 10.0, 900.0, 100);
    seed.save().unwrap();
    let mut a = ResumeStore::load(dir.path());
    let mut b = ResumeStore::load(dir.path());
    a.set_at("a", 20.0, 900.0, 200);
    a.set_at("shared", 30.0, 900.0, 300);
    a.save().unwrap();
    b.set_at("b", 40.0, 900.0, 250);
    b.set_at("shared", 15.0, 900.0, 150);
    b.clear("gone");
    b.save().unwrap();
    let all = ResumeStore::load(dir.path());
    assert_eq!(all.get("a").unwrap().position, 20.0);
    assert_eq!(all.get("b").unwrap().position, 40.0);
    assert_eq!(all.get("shared").unwrap().position, 30.0, "newest wins");
    assert!(all.get("gone").is_none(), "a removal is not undone");
}

#[test]
fn file_key_changes_with_content_size() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("v.mkv");
    std::fs::write(&p, b"abc").unwrap();
    let k1 = crate::common::util::file_key(&p).unwrap();
    assert_eq!(k1, crate::common::util::file_key(&p).unwrap());
    std::fs::write(&p, b"abcdef").unwrap();
    assert_ne!(k1, crate::common::util::file_key(&p).unwrap());
    assert!(crate::common::util::file_key(&dir.path().join("missing.mkv")).is_err());
}

#[test]
fn a_log_colour_choice_is_remembered_per_file_and_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = ResumeStore::load(dir.path());
    s.set_log_colors("a", Some("slog3".into()));
    s.set_log_colors("b", Some("lut:C:\\looks\\day one.cube".into()));
    assert_eq!(s.log_colors("a").as_deref(), Some("slog3"));
    assert_eq!(s.log_colors("c"), None);
    s.save().unwrap();
    let s = ResumeStore::load(dir.path());
    assert_eq!(s.log_colors("a").as_deref(), Some("slog3"));
    assert_eq!(
        s.log_colors("b").as_deref(),
        Some("lut:C:\\looks\\day one.cube")
    );
    // Only the choice is stored: no position, so nothing resumes.
    assert_eq!(s.get("a").unwrap().duration, 0.0);
    assert_eq!(s.resume_position("a", &ResumeRules::default()), None);
}

#[test]
fn a_choice_alone_keeps_the_entry_and_forgetting_it_drops_the_entry() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = ResumeStore::load(dir.path());
    s.set_log_colors("a", Some("vlog".into()));
    // Other preferences and positions coming and going do not touch it.
    s.set_preferences_for_key(
        "a",
        FilePrefs {
            speed: Some(2.0),
            ..FilePrefs::default()
        },
    );
    s.set_preferences_for_key("a", FilePrefs::default());
    assert_eq!(s.log_colors("a").as_deref(), Some("vlog"));
    s.set("a", 100.0, 3600.0);
    s.clear_position("a");
    assert_eq!(s.log_colors("a").as_deref(), Some("vlog"));
    s.set_log_colors("a", None);
    assert!(s.get("a").is_none(), "nothing left to remember");
    // Forgetting where there is a position keeps the position.
    s.set("b", 100.0, 3600.0);
    s.set_log_colors("b", Some("dlog".into()));
    s.set_log_colors("b", None);
    assert_eq!(s.get("b").unwrap().position, 100.0);
    assert_eq!(s.log_colors("b"), None);
}

#[test]
fn an_unknown_choice_written_by_another_version_loads_as_text() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(RESUME_FILE),
        r#"{"entries":{"k":{"position":0.0,"duration":0.0,"updated_at":1,"log_colors":"future-log-9"}}}"#,
    )
    .unwrap();
    let s = ResumeStore::load(dir.path());
    assert_eq!(s.log_colors("k").as_deref(), Some("future-log-9"));
    assert!(crate::media::log_video::LogColors::from_id("future-log-9").is_none());
}
