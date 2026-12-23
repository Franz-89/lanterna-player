//! The logic of the photo editor that needs no toolkit: the room of the picture, the frame pieces, keys, the
//! queue of requests and the questions of the histogram.

use std::sync::mpsc;
use std::time::Duration;

use lanterna_core::image::edit::Adjustments;
use lanterna_core::input::{Key, Mods};
use lanterna_core::panels::photo_edit::{
    EditIcon, EditKey, EditRequest, Page, PartId, PictureCursor,
};
use lanterna_core::{MediaKind, MediaProfile, theme};

use super::geometry::*;
use super::histogram;
use super::icons::{BAR_ICON, symbol};
use super::input::is_double;
use super::open::to_say;
use super::requests::Queue;
use crate::controls::layout::Rect;
use crate::draw::icons::Icon;

#[test]
fn the_picture_gets_the_room_the_panel_leaves() {
    let panel = theme::SETTINGS_W + 2.0 * theme::SETTINGS_INSET;
    assert_eq!(picture_width(1280.0), (1280.0 - panel).round());
    assert_eq!(
        picture_margin(1280.0),
        (1280.0 - picture_width(1280.0)) as i32
    );
    assert!(picture_margin(1280.0) > 0);
}

#[test]
fn a_narrow_window_keeps_the_whole_width_for_the_picture() {
    let narrow =
        600.0_f32.min(theme::SETTINGS_W + 2.0 * theme::SETTINGS_INSET + PICTURE_MIN_W - 1.0);
    assert_eq!(picture_width(narrow), narrow);
    assert_eq!(picture_margin(narrow), 0);
}

#[test]
fn editing_turns_off_what_changes_the_picture() {
    let profile = MediaProfile::for_kind(MediaKind::Image);
    let editing = profile_while_editing(profile);
    assert!(!editing.rotate && !editing.slideshow && !editing.view360);
    assert!(!editing.fill_screen && !editing.aspect && !editing.cast);
    // The rest is as it was.
    assert_eq!(editing.screenshot, profile.screenshot);
    assert_eq!(editing.edit, profile.edit);
    assert_eq!(profile_while_editing(editing), editing);
}

#[test]
fn a_save_or_the_question_holds_the_editor() {
    assert!(still_leaving(None, true));
    assert!(still_leaving(Some(Page::Close), false));
    assert!(!still_leaving(None, false));
}

#[test]
fn keys_of_the_keyboard_map_to_keys_of_the_panel() {
    assert_eq!(
        edit_key_of(Some(Key::Left), false, false),
        Some(EditKey::Left)
    );
    assert_eq!(
        edit_key_of(Some(Key::Tab), false, true),
        Some(EditKey::Tab { backwards: true })
    );
    assert_eq!(edit_key_of(None, true, false), Some(EditKey::Delete));
    assert_eq!(
        edit_key_of(Some(Key::Enter), false, false),
        Some(EditKey::Enter)
    );
    assert_eq!(edit_key_of(None, false, false), None);
}

#[test]
fn alt_belongs_to_the_crop_frame_and_ctrl_to_the_app() {
    let none = Mods::default();
    let alt = Mods { alt: true, ..none };
    let primary = Mods {
        primary: true,
        ..none
    };
    assert!(takes_key(EditKey::Left, none, false));
    assert!(!takes_key(EditKey::Left, primary, false));
    assert!(takes_key(EditKey::Left, alt, true));
    assert!(!takes_key(EditKey::Left, alt, false));
    assert!(!takes_key(EditKey::Enter, alt, true));
    assert!(is_arrow(EditKey::Down) && !is_arrow(EditKey::Enter));
}

#[test]
fn the_tip_stays_inside_the_panel_and_flips_below_at_the_top() {
    let inset = theme::SETTINGS_INSET;
    let low = tip_rect(Rect::new(100.0, 200.0, 40.0, 30.0), 80.0);
    assert!(low.bottom() <= 200.0);
    assert_eq!(low.h, TIP_H);
    let top = tip_rect(Rect::new(100.0, 0.0, 40.0, 30.0), 80.0);
    assert!(top.y >= 30.0);
    let edge = tip_rect(Rect::new(0.0, 200.0, 20.0, 30.0), 120.0);
    assert!(edge.x >= inset);
    let right = tip_rect(
        Rect::new(theme::SETTINGS_W - 20.0, 200.0, 20.0, 30.0),
        120.0,
    );
    assert!(right.right() <= theme::SETTINGS_W - inset + 0.001);
}

#[test]
fn a_frame_on_the_border_is_drawn_inside_it() {
    let size = (400.0, 300.0);
    let whole = whole_at_the_border(Rect::new(0.0, 0.0, 400.0, 300.0), size, 6.0);
    assert_eq!(
        (whole.x, whole.y, whole.right(), whole.bottom()),
        (6.0, 6.0, 394.0, 294.0)
    );
    let inner = Rect::new(50.0, 40.0, 100.0, 80.0);
    let same = whole_at_the_border(inner, size, 6.0);
    assert_eq!((same.x, same.y, same.w, same.h), (50.0, 40.0, 100.0, 80.0));
}

#[test]
fn what_is_outside_the_frame_covers_the_rest_without_overlap() {
    let size = (400.0, 300.0);
    let r = Rect::new(100.0, 50.0, 200.0, 100.0);
    let parts = outside(size, r);
    let area: f32 = parts.iter().map(|p| p.w * p.h).sum();
    assert_eq!(area, 400.0 * 300.0 - 200.0 * 100.0);
    // A frame that sticks out of the surface leaves nothing negative.
    for p in outside(size, Rect::new(-50.0, -20.0, 600.0, 500.0)) {
        assert!(p.w >= 0.0 && p.h >= 0.0);
    }
}

#[test]
fn the_handles_are_four_corners_of_two_arms_and_four_edge_marks() {
    let arms = handle_arms(Rect::new(10.0, 10.0, 200.0, 100.0), 2.0);
    assert_eq!(arms.len(), 12);
    // A small frame shortens its arms to a third of its side.
    let small = handle_arms(Rect::new(0.0, 0.0, 30.0, 30.0), 2.0);
    for ((x1, y1), (x2, y2)) in small {
        assert!((x2 - x1).abs() <= 10.0 + 1.0 && (y2 - y1).abs() <= 10.0 + 1.0);
    }
}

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
fn the_icons_are_the_stand_ins_of_the_windows_app() {
    assert_eq!(BAR_ICON, Icon::GraphicEq);
    assert_eq!(symbol(EditIcon::Curves), Icon::GraphicEq);
    assert_eq!(symbol(EditIcon::Crop), Icon::Fullscreen);
    assert_eq!(symbol(EditIcon::Undo), Icon::ChevronLeft);
    assert_eq!(symbol(EditIcon::Redo), Icon::ChevronRight);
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

fn set(value: f32) -> EditRequest {
    EditRequest::Set(Adjustments {
        exposure: value,
        ..Adjustments::default()
    })
}

#[test]
fn changes_that_pile_up_become_one_and_the_rest_keeps_its_order() {
    let queue = Queue::default();
    let (first, schedule) = queue.push(vec![set(1.0), set(2.0), set(3.0)]);
    assert!(schedule);
    let (second, again) = queue.push(vec![set(4.0)]);
    // A job is already on its way.
    assert!(!again);
    assert_eq!((first, second), (1, 2));
    let (requests, sent) = queue.take();
    assert_eq!(sent, 2);
    assert_eq!(requests.len(), 1);
    assert!(matches!(&requests[0], EditRequest::Set(a) if a.exposure == 4.0));
    // After the take the next push asks for a job again.
    assert!(queue.push(vec![set(5.0)]).1);
}

#[test]
fn a_request_between_two_changes_keeps_them_apart() {
    let queue = Queue::default();
    queue.push(vec![set(1.0), EditRequest::Undo, set(2.0)]);
    let (requests, _) = queue.take();
    assert_eq!(requests.len(), 3);
    assert!(matches!(requests[1], EditRequest::Undo));
}

#[test]
fn questions_of_the_histogram_that_pile_up_count_once() {
    let (tx, rx) = mpsc::channel();
    tx.send(()).unwrap();
    tx.send(()).unwrap();
    tx.send(()).unwrap();
    assert!(histogram::wait(&rx));
    assert!(rx.try_recv().is_err());
    drop(tx);
    assert!(!histogram::wait(&rx));
}
