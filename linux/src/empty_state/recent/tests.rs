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
