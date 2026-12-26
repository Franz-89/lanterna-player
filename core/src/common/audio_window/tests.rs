use super::*;
use crate::theme;

#[test]
fn the_width_is_kept_between_the_minimum_and_the_screen() {
    assert_eq!(fit_width(None, 660, 432, None), 660);
    assert_eq!(fit_width(Some(100), 660, 432, None), 432);
    assert_eq!(fit_width(Some(900), 660, 432, Some(800)), 800);
    assert_eq!(fit_width(Some(500), 660, 432, Some(200)), 432);
    assert_eq!(fit_width(None, 660, 432, Some(500)), 500);
}

#[test]
fn a_saved_width_comes_back_and_a_bad_file_is_ignored() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(load_width(dir.path(), 432), None);
    save_width(dir.path(), 512).unwrap();
    assert_eq!(load_width(dir.path(), 432), Some(512));
    save_width(dir.path(), 600).unwrap();
    assert_eq!(load_width(dir.path(), 432), Some(600));
    assert_eq!(
        load_width(dir.path(), 700),
        Some(700),
        "raised to the minimum"
    );
    std::fs::write(dir.path().join("audio-width"), " 640\n").unwrap();
    assert_eq!(load_width(dir.path(), 432), Some(640));
    std::fs::write(dir.path().join("audio-width"), "abc").unwrap();
    assert_eq!(load_width(dir.path(), 432), None);
}

#[test]
fn saving_creates_nothing_but_the_file() {
    let dir = tempfile::tempdir().unwrap();
    save_width(dir.path(), 500).unwrap();
    let names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["audio-width"]);
}

#[test]
fn the_panel_height_is_remembered() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(load_panel_height(dir.path(), 160), None);
    save_panel_height(dir.path(), 420).unwrap();
    assert_eq!(load_panel_height(dir.path(), 160), Some(420));
    save_panel_height(dir.path(), 160).unwrap();
    assert_eq!(load_panel_height(dir.path(), 160), Some(160));
    let file = dir.path().join("audio-panel-height");
    for small in ["159", "0"] {
        std::fs::write(&file, small).unwrap();
        assert_eq!(load_panel_height(dir.path(), 160), Some(160), "{small}");
    }
    // Not a number or not a readable file: nothing is remembered.
    for bad in ["-200", "abc", ""] {
        std::fs::write(&file, bad).unwrap();
        assert_eq!(load_panel_height(dir.path(), 160), None, "{bad:?}");
    }
    std::fs::write(&file, " 300\n").unwrap();
    assert_eq!(load_panel_height(dir.path(), 160), Some(300));
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    assert_eq!(load_panel_height(dir.path(), 160), None);
}

#[test]
fn the_panel_height_and_the_width_are_two_files() {
    let dir = tempfile::tempdir().unwrap();
    save_width(dir.path(), 700).unwrap();
    save_panel_height(dir.path(), 400).unwrap();
    assert_eq!(load_width(dir.path(), 432), Some(700));
    assert_eq!(load_panel_height(dir.path(), 160), Some(400));
}

#[test]
fn the_panel_never_exceeds_the_screen() {
    assert_eq!(fit_panel_height(None, 320, 160, None), 320);
    assert_eq!(fit_panel_height(Some(500), 320, 160, None), 500);
    assert_eq!(fit_panel_height(Some(100), 320, 160, None), 160);
    assert_eq!(fit_panel_height(Some(900), 320, 160, Some(600)), 600);
    assert_eq!(fit_panel_height(None, 320, 160, Some(200)), 200);
    // A screen with less room than the minimum: the screen wins.
    assert_eq!(fit_panel_height(Some(500), 320, 160, Some(100)), 100);
    assert_eq!(fit_panel_height(None, 320, 160, Some(0)), 0);
}

fn close(a: Rect, b: Rect) {
    let near = |x: f32, y: f32| (x - y).abs() < 0.001;
    assert!(
        near(a.x, b.x) && near(a.y, b.y) && near(a.w, b.w) && near(a.h, b.h),
        "{a:?} != {b:?}"
    );
}

#[test]
fn the_compact_window_has_the_cover_at_the_left_and_the_texts_beside_it() {
    for (w, text_w) in [(432.0, 256.0), (660.0, 484.0), (1920.0, 1744.0)] {
        let two = layout(w, 160.0, true, true);
        assert!(!two.centered);
        close(two.bounds, Rect::new(16.0, 16.0, w - 32.0, 128.0));
        close(two.cover, Rect::new(0.0, 0.0, 128.0, 128.0));
        close(two.title, Rect::new(144.0, 6.0, text_w, 26.0));
        close(two.details.unwrap(), Rect::new(144.0, 32.0, text_w, 20.0));
        // One line only: the title sits in the middle of the two.
        let one = layout(w, 160.0, true, false);
        assert!(one.details.is_none() && !one.centered);
        close(one.bounds, two.bounds);
        close(one.cover, two.cover);
        close(one.title, Rect::new(144.0, 16.0, text_w, 26.0));
        // The texts end above the bar.
        let details = two.details.unwrap();
        assert!(two.bounds.y + details.bottom() <= 160.0 - theme::AUDIO_PAD - theme::AUDIO_BAR_H);
    }
}

#[test]
fn a_compact_window_too_small_for_the_cover_and_texts_has_no_negative_sizes() {
    let g = layout(20.0, 20.0, true, true);
    assert_eq!((g.bounds.w, g.cover.w, g.title.w), (0.0, 0.0, 0.0));
}

#[test]
fn full_screen_centres_a_big_cover_with_the_texts_under_it() {
    // (width, height, block, cover side)
    for (w, h, bounds, side) in [
        (432.0, 800.0, Rect::new(16.0, 313.6, 400.0, 230.8), 172.8),
        (660.0, 800.0, Rect::new(50.0, 268.0, 560.0, 322.0), 264.0),
        (1920.0, 1080.0, Rect::new(680.0, 324.0, 560.0, 490.0), 432.0),
    ] {
        let two = layout(w, h, false, true);
        assert!(two.centered);
        close(two.bounds, bounds);
        close(
            two.cover,
            Rect::new((bounds.w - side) / 2.0, 0.0, side, side),
        );
        close(two.title, Rect::new(0.0, side + 12.0, bounds.w, 26.0));
        close(
            two.details.unwrap(),
            Rect::new(0.0, side + 38.0, bounds.w, 20.0),
        );
        let one = layout(w, h, false, false);
        assert!(one.details.is_none() && one.centered);
        close(
            one.bounds,
            Rect::new(bounds.x, bounds.y, bounds.w, bounds.h - 20.0),
        );
        close(one.cover, two.cover);
        close(one.title, two.title);
    }
}

#[test]
fn full_screen_keeps_the_block_above_the_bar_and_inside_the_window() {
    let g = layout(1920.0, 1080.0, false, true);
    assert!(g.bounds.bottom() <= 1080.0 - theme::BAR_MARGIN - theme::BAR_H);
    // A short window pushes the block up instead of under the bar.
    close(
        layout(800.0, 300.0, false, true).bounds,
        Rect::new(120.0, 30.0, 560.0, 178.0),
    );
    assert_eq!(layout(800.0, 100.0, false, true).bounds.y, 0.0);
    // A huge cover widens the block with it.
    assert_eq!(layout(3840.0, 2160.0, false, true).bounds.w, 864.0);
}

#[test]
fn the_content_is_as_tall_as_the_player_and_the_panel_under_it() {
    assert_eq!(content_height(None), 160);
    assert_eq!(content_height(Some(240)), 400);
}

#[test]
fn the_player_keeps_its_height_above_an_open_panel() {
    assert_eq!(player_height(480.0, true), 160.0);
    // A window too low for the panel: the player takes what there is.
    assert_eq!(player_height(120.0, true), 120.0);
    // No panel: the player is the window.
    assert_eq!(player_height(480.0, false), 480.0);
}

#[test]
fn the_panel_is_the_part_under_the_player() {
    assert_eq!(
        panel_rect(660.0, 480.0),
        Rect::new(0.0, 160.0, 660.0, 320.0)
    );
    assert_eq!(panel_rect(660.0, 100.0), Rect::new(0.0, 160.0, 660.0, 0.0));
}

#[test]
fn the_panel_gets_what_the_player_leaves_of_a_height() {
    assert_eq!(panel_share(1000), 840);
    assert_eq!(panel_share(160), 0);
    assert_eq!(panel_share(100), 0);
}

#[test]
fn the_window_keeps_its_top_left_corner_and_stays_in_the_area() {
    let area = Rect::new(0.0, 0.0, 1440.0, 900.0);
    let at = |x, y| place(Rect::new(x, y, 1000.0, 600.0), (660.0, 188.0), area);
    assert_eq!(at(300.0, 100.0), Rect::new(300.0, 100.0, 660.0, 188.0));
    assert_eq!(at(1300.0, 850.0), Rect::new(780.0, 712.0, 660.0, 188.0));
    assert_eq!(at(-50.0, -20.0), Rect::new(0.0, 0.0, 660.0, 188.0));
    // A second screen: its own edges.
    let second = Rect::new(-1920.0, 40.0, 1920.0, 1000.0);
    assert_eq!(
        place(Rect::new(-100.0, 0.0, 800.0, 450.0), (660.0, 188.0), second),
        Rect::new(-660.0, 40.0, 660.0, 188.0)
    );
    // Larger than the area: the top left corner stays visible.
    assert_eq!(
        place(
            Rect::new(50.0, 50.0, 10.0, 10.0),
            (660.0, 188.0),
            Rect::new(0.0, 0.0, 400.0, 100.0)
        ),
        Rect::new(0.0, 0.0, 660.0, 188.0)
    );
}
