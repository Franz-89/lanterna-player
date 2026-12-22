use super::*;

#[test]
fn entering_a_picture_from_nothing_video_or_audio_sizes_the_window_by_the_setting() {
    for mode in [WindowSize::Original, WindowSize::Half, WindowSize::Double] {
        for shaped in [false, true] {
            assert!(should_fit_window(true, false, false, mode, shaped));
        }
    }
    assert!(should_fit_window(
        true,
        false,
        false,
        WindowSize::Custom,
        false
    ));
    assert!(!should_fit_window(
        true,
        false,
        false,
        WindowSize::Custom,
        true
    ));
}

#[test]
fn one_picture_after_another_keeps_the_window() {
    for mode in [
        WindowSize::Original,
        WindowSize::Half,
        WindowSize::Double,
        WindowSize::Custom,
    ] {
        for shaped in [false, true] {
            assert!(!should_fit_window(true, true, false, mode, shaped));
        }
    }
}

#[test]
fn coming_from_audio_always_sizes_the_window() {
    assert!(should_fit_window(
        false,
        false,
        true,
        WindowSize::Custom,
        true
    ));
    assert!(should_fit_window(
        true,
        false,
        true,
        WindowSize::Custom,
        true
    ));
}

#[test]
fn a_video_follows_the_setting_even_after_a_picture() {
    assert!(should_fit_window(
        false,
        true,
        false,
        WindowSize::Original,
        true
    ));
    assert!(should_fit_window(
        false,
        false,
        false,
        WindowSize::Custom,
        false
    ));
    assert!(!should_fit_window(
        false,
        false,
        false,
        WindowSize::Custom,
        true
    ));
}

#[test]
fn the_window_follows_the_displayed_size_turned_when_the_player_knows_it() {
    assert_eq!(
        window_video_size((720, 576), 0, Some((1024, 576)), false),
        (1024, 576)
    );
    assert_eq!(window_video_size((720, 576), 0, None, false), (720, 576));
    assert_eq!(
        window_video_size((1920, 1080), 90, None, false),
        (1080, 1920)
    );
    assert_eq!(
        window_video_size((1920, 1080), 180, None, false),
        (1920, 1080)
    );
    assert_eq!(
        window_video_size((1920, 1080), 270, None, false),
        (1080, 1920)
    );
}

#[test]
fn a_360_view_is_sized_like_its_panorama_not_like_the_strip_the_player_plays() {
    // GoPro MAX: the player shows the 6:1 strip of tracks, the sphere is 2:1.
    assert_eq!(
        window_video_size((5248, 2624), 0, Some((8192, 1344)), true),
        (5248, 2624)
    );
    assert_eq!(
        window_video_size((5248, 2624), 90, None, true),
        (2624, 5248)
    );
}
