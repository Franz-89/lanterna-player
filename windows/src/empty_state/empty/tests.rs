use super::*;
use lanterna_core::library::recent::CONTINUE_LIMIT;

/// Open file, and Convert in a build that shows it.
fn buttons_shown() -> usize {
    1 + usize::from(lanterna_core::convert::available())
}

#[test]
fn recent_rows_use_file_names_and_valid_progress() {
    let mut entry = RecentEntry {
        path: PathBuf::from("Media/Films/A & B.mkv"),
        position: 15.0,
        duration: 60.0,
        opened_at: 1,
    };
    assert_eq!(recent_name(&entry.path), "A & B.mkv");
    assert_eq!(resume_position(&entry), Some(15.0));
    entry.position = 61.0;
    assert_eq!(resume_position(&entry), None);
    entry.position = f64::NAN;
    let client = (683.0, 330.0);
    let mut rows = widgets();
    let entries = vec![entry; CONTINUE_LIMIT];
    let fit = visible_rows(client, entries.len());
    assert_eq!(fit, 2);
    layout_recent(&mut rows, &entries, client);
    let top = buttons_shown();
    assert_eq!(rows.len(), top + fit);
    assert!(rows.iter().all(Widget::is_interactive));
    assert_eq!(rows[0].id, WidgetId::OpenFile);
    if top == 2 {
        assert_eq!(rows[1].id, WidgetId::Convert);
        assert_eq!(rows[0].rect.y, rows[1].rect.y);
        assert!(rows[0].rect.right() < rows[1].rect.x);
    }
    let (_, h) = size(client, fit);
    assert!(h <= client.1 - 16.0);
    // Visual order is Tab order: the buttons, then the rows from top to bottom, none overlapping.
    for pair in rows[top - 1..].windows(2) {
        assert!(pair[0].rect.y + pair[0].rect.h <= pair[1].rect.y);
    }
    assert!(rows.last().is_some_and(|r| r.rect.y + r.rect.h <= h));
}

#[test]
fn thumbnail_key_follows_the_position_shown() {
    let mut entry = RecentEntry {
        path: PathBuf::from("a.mkv"),
        position: 100.0,
        duration: 3600.0,
        opened_at: 1,
    };
    let first = thumb_key(&entry);
    entry.position = 900.0;
    assert_ne!(first, thumb_key(&entry));
    assert_eq!(first.0, thumb_key(&entry).0);
}

#[test]
fn lantern_stays_above_the_rows_and_rows_shrink_with_the_window() {
    let entry = RecentEntry {
        path: PathBuf::from("a.mkv"),
        position: 15.0,
        duration: 60.0,
        opened_at: 1,
    };
    let entries = vec![entry; CONTINUE_LIMIT];
    let mut last = 0;
    for height in (200..900).step_by(20) {
        let client = (683.0, height as f32);
        let fit = visible_rows(client, entries.len());
        assert!(fit >= last && fit <= CONTINUE_LIMIT);
        last = fit;
        let (_, h) = size(client, fit);
        if fit == 0 {
            // Not even one row under the small lantern: the plain start screen with the big lantern.
            assert_eq!(h, theme::EMPTY_H);
            continue;
        }
        assert!(h <= client.1 - 16.0);
        let mut widgets = widgets();
        layout_recent(&mut widgets, &entries, client);
        assert_eq!(widgets.len(), buttons_shown() + fit);
        // The lantern sits at the top of the block; everything else starts below its slot.
        assert!(widgets.iter().all(|w| w.rect.y >= lantern_slot()));
        assert!(widgets.last().is_some_and(|w| w.rect.y + w.rect.h <= h));
    }
    assert_eq!(visible_rows((683.0, 900.0), 5), 5);
    assert!(visible_rows((683.0, 300.0), 5) < visible_rows((683.0, 600.0), 5));
    let y = lantern_offset_y(100.0, theme::LANTERN_TOP, theme::LANTERN_COMPACT);
    let c = theme::LANTERN_SIZE / 2.0;
    assert!((y + c + (theme::LANTERN_TOP - c) * theme::LANTERN_COMPACT - 100.0).abs() < 1e-3);
}
