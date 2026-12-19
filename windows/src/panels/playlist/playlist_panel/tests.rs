use super::*;

fn paths(len: usize) -> Vec<PathBuf> {
    (0..len)
        .map(|i| PathBuf::from(format!("folder/file {i}.mp4")))
        .collect()
}

#[test]
fn clips_rows_to_the_list_and_hits_the_visible_part() {
    let width = PlaylistPanel::width_for(290.0);
    let mut p = PlaylistPanel::new(
        width,
        theme::SETTINGS_HEADER_H + 12.0 + ROW_H * 2.5,
        paths(8),
        0,
    );
    assert!(p.close_rect().right() <= width);
    assert_eq!(p.names()[0], "file 0.mp4");
    let list = p.list_rect();
    let x = list.center().0;
    assert_eq!(p.hit(x, list.y - 1.0), None);
    assert_eq!(p.hit(x, list.y), Some(Part::File(0)));
    assert_eq!(p.visible_row_rect(2).unwrap().h, ROW_H / 2.0);
    assert_eq!(p.hit(x, list.bottom()), None);
    p.scroll_by(ROW_H);
    assert_eq!(p.hit(x, list.y), Some(Part::File(1)));
    assert_eq!(p.visible_row_rect(0), None);
    let (x, y) = p.close_rect().center();
    assert_eq!(p.hit(x, y), Some(Part::Close));
}

#[test]
fn keyboard_scrolls_and_selects_without_changing_the_current_file() {
    let mut p = PlaylistPanel::new(
        360.0,
        theme::SETTINGS_HEADER_H + 12.0 + ROW_H * 3.0,
        paths(12),
        1,
    );
    assert!(!p.focus_visible);
    p.key(PanelKey::Page(1));
    assert_eq!(p.focus, Part::File(4));
    assert_eq!(p.visible_row_rect(4).unwrap().h, ROW_H);
    assert_eq!(p.key(PanelKey::Activate), Some(Part::File(4)));
    assert_eq!(p.current, 1);
    assert!(p.focus_visible);
    p.key(PanelKey::End);
    p.key(PanelKey::Line(-1));
    assert_eq!(p.focus, Part::File(10));
    p.key(PanelKey::Page(-1));
    assert_eq!(p.focus, Part::File(7));
    p.key(PanelKey::Home);
    assert_eq!((p.focus, p.scroll), (Part::File(0), 0.0));
    p.key(PanelKey::Tab { backwards: false });
    assert_eq!(p.key(PanelKey::Activate), Some(Part::Close));
    p.key(PanelKey::Tab { backwards: true });
    assert_eq!(p.focus, Part::File(0));
    p.key(PanelKey::Tab { backwards: true });
    assert_eq!(p.focus, Part::Close);
    p.key(PanelKey::Tab { backwards: false });
    assert_eq!(p.focus, Part::File(0));
}

#[test]
fn changing_the_playlist_reveals_its_current_row_and_invalidates_pressed_items() {
    let mut p = PlaylistPanel::new(360.0, 180.0, paths(4), 0);
    p.pressed = Some(Part::File(0));
    assert!(p.replace(paths(12), 10));
    assert_eq!(p.current, 10);
    assert_eq!(p.focus, Part::File(10));
    assert_eq!(p.visible_row_rect(10).unwrap().h, ROW_H);
    assert_eq!(p.pressed, None);
    assert!(!p.replace(paths(12), 10));
}
