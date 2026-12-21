use super::*;

fn track(id: i64, kind: TrackKind) -> Track {
    Track {
        id,
        kind,
        title: None,
        lang: None,
        codec: None,
        default: false,
        forced: false,
        external: false,
        albumart: false,
        image: false,
    }
}

#[test]
fn a_track_id_from_another_file_is_not_listed() {
    let tracks = [track(1, TrackKind::Audio), track(2, TrackKind::Subtitle)];
    assert!(track_listed(&tracks, TrackKind::Audio, 1));
    assert!(track_listed(&tracks, TrackKind::Subtitle, 2));
    assert!(!track_listed(&tracks, TrackKind::Audio, 99));
    // Same id, other kind.
    assert!(!track_listed(&tracks, TrackKind::Subtitle, 1));
    assert!(!track_listed(&[], TrackKind::Audio, 1));
}
