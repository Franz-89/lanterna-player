use super::*;

fn entry(path: &str, position: f64, duration: f64) -> RecentEntry {
    RecentEntry {
        path: PathBuf::from(path),
        position,
        duration,
        opened_at: 1,
    }
}

fn info(path: &str, duration: f64, resume: Option<f64>) -> MediaInfo {
    MediaInfo {
        path: path.into(),
        duration,
        title: None,
        kind: lanterna_core::MediaKind::Video,
        artist: None,
        album: None,
        video_width: 1920,
        video_height: 1080,
        video_rotation: 0,
        tracks: Vec::new(),
        chapters: Vec::new(),
        resume_position: resume,
        projection: lanterna_core::Projection::flat(),
        insta360_missing_twin: false,
        insta360_missing_lens: false,
        insta360_preview: false,
        loaded_at: Instant::now(),
    }
}

fn state(path: &str, position: f64, duration: f64) -> PlaybackState {
    PlaybackState {
        path: Some(path.into()),
        position,
        duration,
        ..PlaybackState::default()
    }
}

#[test]
fn rows_use_file_names_and_valid_progress() {
    let mut e = entry("Media/Films/A & B.mkv", 15.0, 60.0);
    assert_eq!(recent_name(&e.path), "A & B.mkv");
    assert_eq!(progress(&e), 0.25);
    assert_eq!(resume_position(&e), Some(15.0));
    e.position = 61.0;
    assert_eq!(progress(&e), 1.0);
    assert_eq!(resume_position(&e), None);
    e.position = f64::NAN;
    assert_eq!(progress(&e), 0.0);
}

#[test]
fn finished_files_are_not_continued() {
    let mut e = entry("a.mkv", 600.0, 3600.0);
    assert!(!is_finished(&e));
    e.position = 3580.0;
    assert!(is_finished(&e));
    assert_eq!(resume_position(&e), None);
    e.position = 3500.0;
    e.duration = 3700.0;
    assert!(!is_finished(&e));
    e.position = 0.0;
    assert!(!is_finished(&e));
}

#[test]
fn continue_watching_skips_finished_files_and_stops_at_five() {
    let mut list: Vec<RecentEntry> = (0..8)
        .map(|i| entry(&format!("{i}.mkv"), 10.0, 100.0))
        .collect();
    list[1].position = 99.0;
    let names: Vec<String> = continue_entries(&list)
        .iter()
        .map(|e| recent_name(&e.path))
        .collect();
    assert_eq!(names, ["0.mkv", "2.mkv", "3.mkv", "4.mkv", "5.mkv"]);
}

#[test]
fn thumbnail_key_follows_the_position_shown() {
    let mut e = entry("a.mkv", 100.0, 3600.0);
    let first = thumb_key(&e);
    e.position = 900.0;
    assert_ne!(first, thumb_key(&e));
    assert_eq!(first.0, thumb_key(&e).0);
}

#[test]
fn a_resumed_file_keeps_its_saved_position_until_playback_passes_it() {
    let t0 = Instant::now();
    let mut t = Tracker::default();
    let loaded = t.loaded(&info("/m/a.mkv", 600.0, Some(300.0)), true, t0);
    assert_eq!(loaded.seek_to, None, "the core resumed it by itself");
    assert_eq!(loaded.current.as_ref().map(|p| p.position), Some(300.0));
    // Playback still at the start: nothing to save, the saved position stays.
    t.track(&state("/m/a.mkv", 0.5, 600.0), t0);
    assert_eq!(t.finish().map(|p| p.position), Some(300.0));
}

#[test]
fn a_continue_choice_seeks_only_when_the_core_did_not_resume() {
    let t0 = Instant::now();
    let mut t = Tracker::default();
    t.continue_from(PathBuf::from("/m/a.mkv"), Some(120.0));
    let loaded = t.loaded(&info("/m/a.mkv", 600.0, None), true, t0);
    assert_eq!(loaded.seek_to, Some(120.0));
    assert_eq!(loaded.current.map(|p| p.position), Some(120.0));
    // The choice is used once, and not for another file.
    t.continue_from(PathBuf::from("/m/a.mkv"), Some(120.0));
    let other = t.loaded(&info("/m/b.mkv", 600.0, None), true, t0);
    assert_eq!(other.seek_to, None);
    assert_eq!(other.previous.map(|p| p.position), Some(120.0));
    t.continue_from(PathBuf::from("/m/c.mkv"), Some(700.0));
    assert_eq!(
        t.loaded(&info("/m/c.mkv", 600.0, None), true, t0).seek_to,
        None,
        "a position past the end is not applied"
    );
}

#[test]
fn progress_is_saved_every_thirty_seconds_while_playing() {
    let t0 = Instant::now();
    let mut t = Tracker::default();
    t.loaded(&info("/m/a.mkv", 600.0, None), true, t0);
    let at = |s: u64| t0 + Duration::from_secs(s);
    assert_eq!(t.track(&state("/m/a.mkv", 10.0, 600.0), at(10)), None);
    let due = t.track(&state("/m/a.mkv", 31.0, 600.0), at(31));
    assert_eq!(due.map(|p| p.position), Some(31.0));
    assert_eq!(t.track(&state("/m/a.mkv", 40.0, 600.0), at(40)), None);
    let mut paused = state("/m/a.mkv", 70.0, 600.0);
    paused.paused = true;
    assert_eq!(
        t.track(&paused, at(70)),
        None,
        "nothing is saved while paused"
    );
    // A state of another file is not this file's progress.
    assert_eq!(t.track(&state("/m/z.mkv", 90.0, 600.0), at(90)), None);
}

#[test]
fn reaching_the_end_counts_as_finished_and_nothing_is_tracked_when_off() {
    let t0 = Instant::now();
    let mut t = Tracker::default();
    t.loaded(&info("/m/a.mkv", 600.0, None), true, t0);
    let mut end = state("/m/a.mkv", 599.0, 600.0);
    end.eof_reached = true;
    t.track(&end, t0);
    assert_eq!(t.finish().map(|p| p.position), Some(600.0));
    let off = t.loaded(&info("/m/a.mkv", 600.0, None), false, t0);
    assert_eq!(off.current, None);
    assert_eq!(t.finish(), None);
}

#[test]
fn a_seek_makes_the_position_real_progress() {
    let t0 = Instant::now();
    let mut t = Tracker::default();
    t.loaded(&info("/m/a.mkv", 600.0, Some(300.0)), true, t0);
    t.user_seeked();
    t.track(&state("/m/a.mkv", 5.0, 600.0), t0);
    assert_eq!(t.finish().map(|p| p.position), Some(5.0));
}
