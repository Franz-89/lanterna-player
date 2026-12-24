use super::*;
use crate::Projection;
use crate::media::formats::MediaKind;
use std::time::Instant;

fn info(path: &str, duration: f64, resume: Option<f64>) -> MediaInfo {
    MediaInfo {
        path: path.into(),
        duration,
        title: None,
        kind: MediaKind::Video,
        artist: None,
        album: None,
        video_width: 1920,
        video_height: 1080,
        video_rotation: 0,
        tracks: Vec::new(),
        chapters: Vec::new(),
        resume_position: resume,
        projection: Projection::flat(),
        insta360_missing_twin: false,
        insta360_missing_lens: false,
        insta360_preview: false,
        image: None,
        model: None,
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
fn a_resumed_file_keeps_its_saved_position_until_playback_passes_it() {
    let t0 = Duration::ZERO;
    let mut t = RecentTracker::default();
    let loaded = t.loaded(&info("/m/a.mkv", 600.0, Some(300.0)), true, t0);
    assert_eq!(loaded.seek_to, None, "the core resumed it by itself");
    assert_eq!(loaded.current.as_ref().map(|p| p.position), Some(300.0));
    // Playback still at the start: nothing to save, the saved position stays.
    t.track(&state("/m/a.mkv", 0.5, 600.0), t0);
    assert_eq!(t.finish().map(|p| p.position), Some(300.0));
}

#[test]
fn a_continue_choice_seeks_only_when_the_core_did_not_resume() {
    let t0 = Duration::ZERO;
    let mut t = RecentTracker::default();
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
    let t0 = Duration::ZERO;
    let mut t = RecentTracker::default();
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
    let t0 = Duration::ZERO;
    let mut t = RecentTracker::default();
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
    let t0 = Duration::ZERO;
    let mut t = RecentTracker::default();
    t.loaded(&info("/m/a.mkv", 600.0, Some(300.0)), true, t0);
    t.user_seeked();
    t.track(&state("/m/a.mkv", 5.0, 600.0), t0);
    assert_eq!(t.finish().map(|p| p.position), Some(5.0));
}

#[test]
fn loading_an_image_finishes_the_previous_file_and_is_not_tracked() {
    let t0 = Duration::ZERO;
    let mut t = RecentTracker::default();
    t.loaded(&info("/m/a.mkv", 600.0, None), true, t0);
    t.track(&state("/m/a.mkv", 42.0, 600.0), t0);

    let mut photo = info("/m/photo.jpg", 0.0, None);
    photo.kind = MediaKind::Image;
    let loaded = t.loaded(&photo, true, t0);
    assert_eq!(loaded.previous.map(|p| p.position), Some(42.0));
    assert_eq!(loaded.current, None);
    assert_eq!(loaded.seek_to, None);
    assert_eq!(t.current(), None);
    assert_eq!(t.finish(), None);
}
