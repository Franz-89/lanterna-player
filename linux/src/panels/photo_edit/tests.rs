//! What of the photo editor is the app's own: cursor names, icons, the double click and what is read aloud.

use std::time::Duration;

use lanterna_core::panels::photo_edit::{EditIcon, PartId, PictureCursor};

use super::geometry::cursor_name;
use super::icons::{BAR_ICON, symbol};
use super::input::is_double;
use super::open::to_say;
use crate::draw::icons::Icon;

#[test]
fn every_picture_cursor_has_a_name_of_the_theme() {
    let names = [
        (PictureCursor::Move, "move"),
        (PictureCursor::ResizeX, "ew-resize"),
        (PictureCursor::ResizeY, "ns-resize"),
        (PictureCursor::ResizeFalling, "nwse-resize"),
        (PictureCursor::ResizeRising, "nesw-resize"),
        (PictureCursor::Pick, "crosshair"),
    ];
    for (cursor, name) in names {
        assert_eq!(cursor_name(cursor), name);
    }
}

#[test]
fn the_icons_are_the_ones_core_names() {
    assert_eq!(BAR_ICON, Icon::Edit);
    assert_eq!(symbol(EditIcon::Curves), Icon::ShowChart);
    assert_eq!(symbol(EditIcon::Crop), Icon::Crop);
    assert_eq!(symbol(EditIcon::Undo), Icon::Undo);
    assert_eq!(symbol(EditIcon::Redo), Icon::Redo);
}

#[test]
fn a_double_click_is_two_close_presses_close_in_time() {
    let within = Duration::from_millis(400);
    let at = |dx: f32, ms: u64| Some((10.0 + dx, 10.0, Duration::from_millis(ms)));
    assert!(is_double(at(0.0, 100), 10.0, 10.0, within));
    assert!(is_double(at(5.0, 399), 10.0, 10.0, within));
    assert!(!is_double(at(0.0, 401), 10.0, 10.0, within));
    assert!(!is_double(at(20.0, 100), 10.0, 10.0, within));
    assert!(!is_double(None, 10.0, 10.0, within));
}

#[test]
fn only_new_or_changed_texts_are_read_aloud() {
    let before = vec![
        (PartId::Title, "Edit".to_owned()),
        (PartId::Message, "a".to_owned()),
    ];
    let after = vec![
        (PartId::Title, "Edit".to_owned()),
        (PartId::Message, "b".to_owned()),
        (PartId::PageText, "new".to_owned()),
    ];
    assert_eq!(
        to_say(&before, &after),
        vec!["b".to_owned(), "new".to_owned()]
    );
    assert!(to_say(&after, &after).is_empty());
}
