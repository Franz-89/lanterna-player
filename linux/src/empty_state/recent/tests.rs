use super::*;

fn entry(path: &str, position: f64, duration: f64) -> RecentEntry {
    RecentEntry {
        path: PathBuf::from(path),
        position,
        duration,
        opened_at: 1,
    }
}

#[test]
fn rows_use_file_names() {
    assert_eq!(
        recent_name(&entry("Media/Films/A & B.mkv", 15.0, 60.0).path),
        "A & B.mkv"
    );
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
fn an_address_is_stored_as_it_is_and_a_relative_file_becomes_absolute() {
    let address = PathBuf::from("https://user:pw@example.com/v/a.mp4?t=1");
    assert_eq!(absolute_media_path(address.clone()), address);
    assert!(absolute_media_path(PathBuf::from("clip.mkv")).is_absolute());
}

#[test]
fn a_row_for_an_address_is_named_by_its_last_segment_without_user_info_or_query() {
    let e = entry("https://user:pw@example.com/v/a.mp4?t=1#x", 5.0, 60.0);
    assert_eq!(recent_name(&e.path), "a.mp4");
}
