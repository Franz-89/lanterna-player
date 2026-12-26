use super::*;

#[test]
fn the_audio_window_is_fixed_in_height_and_remembers_its_width() {
    assert_eq!(audio_window_size(440, 47, None), (440, 207));
    assert_eq!(audio_width(None, None), theme::AUDIO_WINDOW_DEFAULT_W);
    // Never narrower than the minimum, never wider than the monitor.
    assert_eq!(audio_width(Some(100), None), theme::AUDIO_WINDOW_MIN_W);
    assert_eq!(audio_width(Some(900), Some(700)), 700);
    assert_eq!(audio_width(Some(500), Some(1920)), 500);
    assert_eq!(audio_width(Some(500), Some(200)), theme::AUDIO_WINDOW_MIN_W);
}

#[test]
fn a_music_file_opens_the_compact_window_at_once() {
    let g = audio_initial(Some(520), Some((1920, 1080)));
    assert_eq!((g.width, g.height), (520, HEADER_MIN_H + 160));
    assert!(!g.maximized && g.restored);
    let default = audio_initial(None, None);
    assert_eq!(default.width, theme::AUDIO_WINDOW_DEFAULT_W as i32);
}

#[test]
fn the_closed_window_keeps_its_height() {
    assert_eq!(held_height(500, 47, false), Some(207));
    assert_eq!(held_height(207, 47, false), None);
}

#[test]
fn an_open_panel_asks_for_its_height() {
    let screen = Some(1080);
    let height = open_panel_height(None, screen, 47);
    assert_eq!(height, theme::AUDIO_PANEL_DEFAULT_H);
    assert_eq!(
        audio_window_size(440, 47, Some(height)),
        (440, 207 + theme::AUDIO_PANEL_DEFAULT_H as i32)
    );
    assert_eq!(open_panel_height(Some(400), screen, 47), 400);
    // What the screen has no room for is not asked.
    let room = 480 - theme::WORK_MARGIN_H - 47 - 160;
    assert_eq!(open_panel_height(Some(900), Some(480), 47), room as u32);
    // Only a height the user gave after the window took the asked one is theirs.
    assert_eq!(user_panel_height(600, 47, true, screen), Some(393));
    assert_eq!(user_panel_height(600, 47, false, screen), None);
    assert_eq!(user_panel_height(250, 47, true, screen), None);
}

#[test]
fn a_smaller_window_shrinks_the_panel() {
    // The panel is what the player leaves of the window it has, and it is not pushed back.
    assert_eq!(panel_room(400, 47), 193);
    assert_eq!(held_height(400, 47, true), None);
    assert_eq!(panel_room(150, 47), 0);
}

#[test]
fn a_full_screen_or_maximized_height_is_not_the_users() {
    // The window may be given such a height a frame before or after it says which state it is in.
    let screen = Some(1080);
    assert_eq!(user_panel_height(1080, 47, true, screen), None);
    assert_eq!(user_panel_height(1048, 47, true, screen), None);
    // The most the panel is ever asked with.
    let most = 1080 - theme::WORK_MARGIN_H;
    assert_eq!(user_panel_height(most, 47, true, screen), Some(777));
    assert_eq!(user_panel_height(1080, 47, true, None), Some(873));
}
