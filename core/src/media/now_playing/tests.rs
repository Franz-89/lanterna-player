use super::*;
use crate::media::formats::MediaKind;

fn facts(profile: MediaProfile) -> Facts {
    Facts {
        has_media: true,
        profile,
        paused: false,
        ended: false,
        position: 10.0,
        duration: 100.0,
        speed: 1.0,
        can_previous: true,
        can_next: true,
    }
}

fn video() -> Facts {
    facts(MediaProfile::for_kind(MediaKind::Video))
}

fn picture() -> Facts {
    facts(MediaProfile::for_kind(MediaKind::Image))
}

#[test]
fn no_file_is_stopped_with_nothing_enabled() {
    let mut f = video();
    f.has_media = false;
    let c = f.controls();
    assert_eq!(c.status, Status::Stopped);
    assert!(!c.can_play && !c.can_seek && !c.can_previous && !c.can_next);
}

#[test]
fn a_playing_video_offers_everything() {
    let c = video().controls();
    assert_eq!(c.status, Status::Playing);
    assert!(c.can_play && c.can_seek && c.can_previous && c.can_next);
}

#[test]
fn paused_and_ended_read_paused() {
    let mut f = video();
    f.paused = true;
    assert_eq!(f.controls().status, Status::Paused);
    f.paused = false;
    f.ended = true;
    assert_eq!(f.controls().status, Status::Paused);
}

#[test]
fn a_picture_is_paused_and_cannot_play_or_seek() {
    let c = picture().controls();
    assert_eq!(c.status, Status::Paused);
    assert!(!c.can_play && !c.can_seek);
    assert!(c.can_next);
}

#[test]
fn the_neighbours_are_what_the_app_says() {
    let mut f = video();
    f.can_previous = false;
    let c = f.controls();
    assert!(!c.can_previous && c.can_next);
}

#[test]
fn the_first_send_is_due_then_normal_progress_is_not() {
    let t0 = Instant::now();
    let mut t = Timeline::default();
    assert!(t.due(t0, &video()));
    let mut f = video();
    f.position = 12.0;
    assert!(!t.due(t0 + Duration::from_secs(2), &f));
}

#[test]
fn a_jump_is_due() {
    let t0 = Instant::now();
    let mut t = Timeline::default();
    t.due(t0, &video());
    let mut f = video();
    f.position = 60.0;
    assert!(t.due(t0 + Duration::from_secs(2), &f));
}

#[test]
fn pausing_and_a_speed_change_are_due() {
    let t0 = Instant::now();
    let mut t = Timeline::default();
    t.due(t0, &video());
    let mut f = video();
    f.paused = true;
    f.position = 12.0;
    assert!(t.due(t0 + Duration::from_secs(2), &f));
    f.speed = 2.0;
    assert!(t.due(t0 + Duration::from_secs(2), &f));
}

#[test]
fn a_heartbeat_follows_while_playing_but_not_while_paused() {
    let t0 = Instant::now();
    let mut t = Timeline::default();
    t.due(t0, &video());
    let mut f = video();
    f.position = 16.0;
    assert!(t.due(t0 + Duration::from_secs(6), &f));
    let mut paused = video();
    paused.paused = true;
    let mut t = Timeline::default();
    t.due(t0, &paused);
    assert!(!t.due(t0 + Duration::from_secs(60), &paused));
}

#[test]
fn the_length_becoming_known_is_due() {
    let t0 = Instant::now();
    let mut f = video();
    f.duration = 0.0;
    let mut t = Timeline::default();
    assert!(t.due(t0, &f));
    assert!(!t.due(t0, &f));
    f.duration = 50.0;
    assert!(t.due(t0, &f));
    assert!(!t.due(t0, &f));
}

#[test]
fn a_file_without_a_timeline_is_sent_once() {
    let t0 = Instant::now();
    let mut t = Timeline::default();
    assert!(t.due(t0, &picture()));
    assert!(!t.due(t0 + Duration::from_secs(60), &picture()));
}

#[test]
fn nothing_is_sent_without_a_file() {
    let mut f = video();
    f.has_media = false;
    let mut t = Timeline::default();
    assert!(!t.due(Instant::now(), &f));
    assert!(!t.is_sent());
}

#[test]
fn reset_makes_the_next_send_due() {
    let t0 = Instant::now();
    let mut t = Timeline::default();
    t.due(t0, &video());
    assert!(t.is_sent());
    t.reset();
    assert!(!t.is_sent());
    assert!(t.due(t0, &video()));
}

#[test]
fn a_recorded_send_is_not_read_as_a_jump() {
    let t0 = Instant::now();
    let mut t = Timeline::default();
    t.due(t0, &video());
    let mut f = video();
    f.position = 80.0;
    t.record(t0 + Duration::from_secs(1), &f);
    f.position = 81.0;
    assert!(!t.due(t0 + Duration::from_secs(2), &f));
}

#[test]
fn tags_are_trimmed_and_empty_means_none() {
    assert_eq!(clean_tag(Some("  Name ")), Some("Name".to_owned()));
    assert_eq!(clean_tag(Some("   ")), None);
    assert_eq!(clean_tag(None), None);
}

#[test]
fn the_title_falls_back_to_the_name() {
    let path = Path::new("a").join("b.mp4");
    assert_eq!(title(Some("Name"), &path), "Name");
    assert_eq!(title(Some(""), &path), "b.mp4");
    assert_eq!(title(None, &path), "b.mp4");
}

fn request(
    profile: &MediaProfile,
    duration: f64,
    size: bool,
    address: bool,
    allowed: bool,
) -> Option<ArtRequest> {
    art_request(profile, duration, size, address, allowed)
}

#[test]
fn a_video_gets_a_frame_at_ten_percent() {
    let p = MediaProfile::for_kind(MediaKind::Video);
    assert_eq!(
        request(&p, 200.0, true, false, false),
        Some(ArtRequest::Frame { secs: 20.0 })
    );
    assert_eq!(request(&p, 0.0, true, false, false), None);
    assert_eq!(request(&p, f64::NAN, true, false, false), None);
    assert_eq!(request(&p, 200.0, false, false, false), None);
}

#[test]
fn music_uses_its_cover_a_still_picture_has_none_and_an_animation_a_frame() {
    let a = MediaProfile::for_kind(MediaKind::Audio);
    assert_eq!(
        request(&a, 200.0, false, false, false),
        Some(ArtRequest::Cover)
    );
    let i = MediaProfile::for_kind(MediaKind::Image);
    assert_eq!(request(&i, 0.0, true, false, false), None);
    assert_eq!(
        request(&i, 4.0, true, false, false),
        Some(ArtRequest::Frame { secs: 0.4 })
    );
}

#[test]
fn a_3d_model_gets_its_still_at_zero() {
    let m = MediaProfile::for_kind(MediaKind::Model);
    assert_eq!(
        request(&m, 0.0, false, false, false),
        Some(ArtRequest::Frame { secs: 0.0 })
    );
}

#[test]
fn an_address_gets_a_frame_only_when_previews_are_allowed() {
    let v = MediaProfile::for_kind(MediaKind::Video);
    assert_eq!(request(&v, 200.0, true, true, false), None);
    assert_eq!(
        request(&v, 200.0, true, true, true),
        Some(ArtRequest::Frame { secs: 20.0 })
    );
    let a = MediaProfile::for_kind(MediaKind::Audio);
    assert_eq!(request(&a, 200.0, false, true, true), None);
}
