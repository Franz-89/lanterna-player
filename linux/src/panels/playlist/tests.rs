use super::*;

fn paths(len: usize) -> Vec<PathBuf> {
    (0..len)
        .map(|i| PathBuf::from(format!("folder/file {i}.mp4")))
        .collect()
}

#[test]
fn the_panel_is_never_wider_than_the_window_less_its_insets() {
    assert_eq!(PlaylistPanel::width_for(1280.0), theme::SETTINGS_W);
    assert_eq!(
        PlaylistPanel::width_for(theme::AUDIO_MIN_W as f32),
        theme::AUDIO_MIN_W as f32 - 2.0 * theme::SETTINGS_INSET
    );
    assert_eq!(PlaylistPanel::width_for(10.0), 0.0);
    let mut p = PlaylistPanel::new(theme::SETTINGS_W, 400.0, paths(3), 0);
    p.set_size(336.0, 400.0);
    assert!(p.close_rect().right() <= 336.0);
    assert!(p.list_rect().right() <= 336.0);
}

#[test]
fn clips_rows_to_the_list_and_hits_the_visible_part() {
    let mut p = PlaylistPanel::new(
        theme::SETTINGS_W,
        theme::SETTINGS_HEADER_H + 12.0 + ROW_H * 2.5,
        paths(8),
        0,
    );
    assert!(p.close_rect().right() <= theme::SETTINGS_W);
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
    // Enter plays the row the keyboard is on; the playing row stays as it is.
    assert_eq!(p.key(PanelKey::Activate), Outcome::Play(4));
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
    assert_eq!(p.key(PanelKey::Activate), Outcome::Close);
    p.key(PanelKey::Tab { backwards: true });
    assert_eq!(p.focus, Part::File(0));
    p.key(PanelKey::Tab { backwards: true });
    assert_eq!(p.focus, Part::Close);
    p.key(PanelKey::Tab { backwards: false });
    assert_eq!(p.focus, Part::File(0));
}

#[test]
fn clicking_the_playing_row_does_nothing_and_another_plays_it() {
    let mut p = PlaylistPanel::new(360.0, 400.0, paths(5), 2);
    assert_eq!(p.click(Part::File(2)), Outcome::None);
    assert_eq!(p.click(Part::File(4)), Outcome::Play(4));
    assert!(!p.focus_visible, "a click does not show the ring");
    assert_eq!(p.click(Part::Close), Outcome::Close);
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

#[test]
fn an_empty_list_keeps_the_close_button_as_the_only_stop() {
    let mut p = PlaylistPanel::new(360.0, 300.0, Vec::new(), 0);
    p.key(PanelKey::Tab { backwards: false });
    assert_eq!(p.focus, Part::Close);
    p.key(PanelKey::End);
    assert_eq!(p.hit(40.0, 100.0), None);
}

#[test]
fn only_the_rows_near_the_visible_ones_are_described() {
    let mut p = PlaylistPanel::new(theme::SETTINGS_W, 400.0, paths(5000), 3);
    let rows = p.described_rows(10);
    assert!(rows.len() < 60, "{} rows", rows.len());
    assert_eq!(rows[0], 0);
    assert!(rows.contains(&3));
    // Scrolled far down: the rows there, plus the playing one at the top.
    p.scroll = 2500.0 * ROW_H;
    let rows = p.described_rows(10);
    assert!(rows.len() < 60, "{} rows", rows.len());
    assert!(rows.contains(&2500) && rows.contains(&3));
    assert!(
        rows.windows(2).all(|w| w[0] < w[1]),
        "sorted, no duplicates"
    );
    // A short list is described whole.
    assert_eq!(
        PlaylistPanel::new(360.0, 400.0, paths(3), 1).described_rows(10),
        vec![0, 1, 2]
    );
}

#[test]
fn episodes_read_as_season_episode_and_title_and_other_files_by_name() {
    let list = vec![
        PathBuf::from("show/Breaking.Bad.S01E04.Cancer.Man.mkv"),
        PathBuf::from("show/Breaking.Bad.S01E05.Gray.Matter.mkv"),
        PathBuf::from("show/notes.txt.mp4"),
    ];
    let p = PlaylistPanel::new(theme::SETTINGS_W, 400.0, list, 0);
    assert_eq!(p.names()[0], "S01E04 \u{b7} Cancer Man");
    assert_eq!(p.names()[1], "S01E05 \u{b7} Gray Matter");
    assert_eq!(p.names()[2], "notes.txt.mp4");
}

#[test]
fn an_address_is_named_by_its_path_never_by_its_query_or_credentials() {
    let list = vec![
        PathBuf::from(
            "http://user:secret@host.example/shows/Pilot.mkv?x=S01E04.Title.mkv&token=abc",
        ),
        PathBuf::from("folder/Show.S01E02.Name.mkv"),
    ];
    let p = PlaylistPanel::new(theme::SETTINGS_W, 400.0, list, 0);
    assert_eq!(p.names[0], "Pilot.mkv");
    assert!(!p.names[0].contains("secret") && !p.names[0].contains("token"));
    // A local episode keeps its series label.
    assert_ne!(p.names[1], "Show.S01E02.Name.mkv");
}
