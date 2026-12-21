use super::*;
use lanterna_core::MediaKind;

fn flags(kind: MediaKind, paused: bool, eof: bool, slideshow: bool) -> Option<Flags> {
    wanted_flags(keep_awake(
        true,
        MediaProfile::for_kind(kind),
        paused,
        eof,
        slideshow,
    ))
}

#[test]
fn video_holds_idle_and_suspend() {
    assert_eq!(
        flags(MediaKind::Video, false, false, false),
        Some(Flags::IDLE | Flags::SUSPEND)
    );
}

#[test]
fn audio_only_holds_suspend_only() {
    assert_eq!(
        flags(MediaKind::Audio, false, false, false),
        Some(Flags::SUSPEND)
    );
}

#[test]
fn paused_ended_or_empty_holds_nothing() {
    assert_eq!(flags(MediaKind::Video, true, false, false), None);
    assert_eq!(flags(MediaKind::Video, false, true, false), None);
    assert_eq!(
        wanted_flags(keep_awake(
            false,
            MediaProfile::for_kind(MediaKind::Video),
            false,
            false,
            false
        )),
        None
    );
}

#[test]
fn a_still_picture_lets_the_screen_and_the_pc_sleep() {
    assert_eq!(flags(MediaKind::Image, true, false, false), None);
    assert_eq!(flags(MediaKind::Image, false, false, false), None);
}

#[test]
fn a_running_slideshow_holds_idle_and_suspend() {
    assert_eq!(
        flags(MediaKind::Image, true, false, true),
        Some(Flags::IDLE | Flags::SUSPEND)
    );
}
