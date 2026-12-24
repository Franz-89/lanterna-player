use super::*;
use lanterna_core::{ImageDetails, ImageFormat, MediaKind};

#[test]
fn the_panel_is_offered_for_every_picture_and_for_nothing_else() {
    assert!(offered(true, MediaProfile::for_kind(MediaKind::Image)));
    let animation = MediaProfile::for_parts(
        MediaKind::Image,
        15.0,
        Some(&ImageDetails {
            format: Some(ImageFormat::Gif),
            animated: true,
            frame_count: Some(150),
            loop_count: Some(0),
            converted: false,
            motion: false,
            hdr: false,
        }),
    );
    assert!(offered(true, animation));
    for kind in [MediaKind::Video, MediaKind::Audio] {
        assert!(
            !offered(true, MediaProfile::for_kind(kind)),
            "{kind:?} is not a picture"
        );
    }
    assert!(!offered(false, MediaProfile::for_kind(MediaKind::Image)));
    assert!(!offered(false, MediaProfile::default()));
}

#[test]
fn a_read_of_a_replaced_load_or_of_a_closed_panel_is_dropped() {
    let open = Arc::new(AtomicBool::new(true));
    let other = Arc::new(AtomicBool::new(true));
    assert!(is_current(Some(&open), &open, Some("a.jpg"), "a.jpg"));
    // The next picture is on screen already.
    assert!(!is_current(Some(&open), &open, Some("b.jpg"), "a.jpg"));
    // The panel was closed, or closed and opened again, since the read started.
    assert!(!is_current(None, &open, Some("a.jpg"), "a.jpg"));
    assert!(!is_current(Some(&other), &open, Some("a.jpg"), "a.jpg"));
    // Nothing is open any more.
    assert!(!is_current(Some(&open), &open, None, "a.jpg"));
}
