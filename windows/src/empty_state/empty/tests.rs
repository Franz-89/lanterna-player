use super::*;

#[test]
fn recent_rows_use_file_names_and_valid_progress() {
    let mut entry = RecentEntry { path: PathBuf::from("Media/Films/A & B.mkv"), position: 15.0, duration: 60.0, opened_at: 1 };
    assert_eq!(recent_name(&entry.path), "A & B.mkv");
    assert_eq!(progress(&entry), 0.25);
    assert_eq!(resume_position(&entry), Some(15.0));
    entry.position = 61.0;
    assert_eq!(progress(&entry), 1.0);
    assert_eq!(resume_position(&entry), None);
    entry.position = f64::NAN;
    assert_eq!(progress(&entry), 0.0);
    let client = (683.0, 330.0);
    let mut rows = widgets();
    let entries = vec![entry; CONTINUE_LIMIT];
    let fit = visible_rows(client, entries.len());
    assert_eq!(fit, 3);
    layout_recent(&mut rows, &entries, client);
    assert_eq!(rows.len(), 1 + fit);
    assert!(rows.iter().all(Widget::is_interactive));
    assert_eq!(rows[0].id, WidgetId::OpenFile);
    let (_, h) = size(client, fit);
    assert!(h <= client.1 - 16.0);
    // Visual order is Tab order: the button, then the rows from top to bottom, none overlapping.
    for pair in rows.windows(2) {
        assert!(pair[0].rect.y + pair[0].rect.h <= pair[1].rect.y);
    }
    assert!(rows.last().is_some_and(|r| r.rect.y + r.rect.h <= h));
    assert_eq!(visible_rows((683.0, 120.0), 5), 0);
}

#[test]
fn thumbnail_key_follows_the_position_shown() {
    let mut entry = RecentEntry { path: PathBuf::from("a.mkv"), position: 100.0, duration: 3600.0, opened_at: 1 };
    let first = thumb_key(&entry);
    entry.position = 900.0;
    assert_ne!(first, thumb_key(&entry));
    assert_eq!(first.0, thumb_key(&entry).0);
}

#[test]
fn finished_files_are_not_continued() {
    let mut entry = RecentEntry { path: PathBuf::from("a.mkv"), position: 600.0, duration: 3600.0, opened_at: 1 };
    assert!(!is_finished(&entry));
    entry.position = 3580.0;
    assert!(is_finished(&entry));
    assert_eq!(resume_position(&entry), None);
    entry.position = 3500.0;
    entry.duration = 3700.0;
    assert!(!is_finished(&entry));
    entry.position = 0.0;
    assert!(!is_finished(&entry));
}
