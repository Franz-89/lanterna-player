use super::*;

const MIN: (i32, i32) = (480, 270);

#[test]
fn fits_a_video_to_seventy_percent() {
    // 1080p on a 1920x1080 monitor: 70 % of each side.
    assert_eq!(
        fit_client_size((1920, 1080), (1920, 1080), 0.7, MIN),
        (1344, 756)
    );
    // Portrait video: 425 wide would be under the minimum, so it is raised to 480 (as on Windows).
    assert_eq!(
        fit_client_size((1080, 1920), (1920, 1080), 0.7, MIN),
        (480, 853)
    );
    // Ultra wide video: limited by the width.
    assert_eq!(
        fit_client_size((2560, 1080), (1920, 1080), 0.7, MIN),
        (1344, 567)
    );
}

#[test]
fn small_video_is_not_enlarged_beyond_the_screen_share_but_not_below_the_minimum() {
    // A 320x180 clip still opens at 70 % of the screen (the fit scales up).
    assert_eq!(
        fit_client_size((320, 180), (1920, 1080), 0.7, MIN),
        (1344, 756)
    );
    // A tiny screen: raised to the minimum on the limiting side, then capped by the screen.
    assert_eq!(
        fit_client_size((1920, 1080), (600, 340), 0.7, MIN),
        (480, 270)
    );
    assert_eq!(
        fit_client_size((1920, 1080), (400, 200), 0.7, MIN),
        (400, 200)
    );
}

#[test]
fn scaled_video_fits_with_its_aspect_ratio() {
    let min = (480, 270);
    assert_eq!(
        scaled_client_size((3840, 2160), 1.0, 1.0, (1920, 1040), min),
        (1849, 1040)
    );
    assert_eq!(
        scaled_client_size((1920, 1080), 2.0, 1.0, (1920, 1080), min),
        (1920, 1080)
    );
    assert_eq!(
        scaled_client_size((1920, 1080), 2.0, 1.0, (1700, 1040), min),
        (1700, 956)
    );
    assert_eq!(
        scaled_client_size((640, 360), 0.5, 1.0, (400, 250), min),
        (400, 225)
    );
    // Never below the minimum window, whatever the scale.
    assert_eq!(
        scaled_client_size((640, 360), 0.5, 1.0, (2560, 1400), min),
        min
    );
    assert_eq!(
        scaled_client_size((640, 480), 0.5, 1.0, (2560, 1400), min),
        (480, 360)
    );
}

#[test]
fn original_is_one_video_pixel_per_physical_pixel() {
    assert_eq!(size_scale(WindowSize::Original, 1.0), Some(1.0));
    assert_eq!(size_scale(WindowSize::Half, 1.0), Some(0.5));
    assert_eq!(size_scale(WindowSize::Double, 1.0), Some(2.0));
    // 200 % screen: a 1080p video is 960x540 logical pixels (1920x1080 physical).
    let min = (480, 270);
    let scale = size_scale(WindowSize::Original, 2.0).unwrap();
    assert_eq!(
        scaled_client_size((1920, 1080), scale, 2.0, (3000, 2000), min),
        (960, 540)
    );
    // Fractional scale.
    let scale = size_scale(WindowSize::Original, 1.5).unwrap();
    assert_eq!(
        scaled_client_size((1920, 1080), scale, 1.5, (3000, 2000), min),
        (1280, 720)
    );
    // 150 % screen: 1600 px has no exact logical size; the nearer device size is chosen
    // (1599, not 1601), and sizes that map exactly keep it.
    assert_eq!(
        scaled_client_size((1600, 900), scale, 1.5, (3000, 2000), min),
        (1066, 600)
    );
    assert_eq!(
        scaled_client_size((1200, 675), scale, 1.5, (3000, 2000), min),
        (800, 450)
    );
    // Custom keeps the window; a bad device scale counts as 1.
    assert_eq!(size_scale(WindowSize::Custom, 1.0), None);
    assert_eq!(size_scale(WindowSize::Double, 0.0), Some(2.0));
}

#[test]
fn uses_the_saved_size_when_usable() {
    let saved = WindowGeometry {
        x: 0,
        y: 0,
        width: 800,
        height: 450,
        maximized: true,
    };
    assert_eq!(
        initial_size(Some(&saved), None),
        Initial {
            width: 800,
            height: 450,
            maximized: true,
            restored: true
        }
    );
    let default = Initial {
        width: 1280,
        height: 720,
        maximized: false,
        restored: false,
    };
    assert_eq!(initial_size(None, None), default);
    // Below the minimum, or absurd: ignored.
    assert_eq!(
        initial_size(
            Some(&WindowGeometry {
                width: 479,
                ..saved
            }),
            None
        ),
        default
    );
    assert_eq!(
        initial_size(
            Some(&WindowGeometry {
                height: 269,
                ..saved
            }),
            None
        ),
        default
    );
    assert_eq!(
        initial_size(
            Some(&WindowGeometry {
                width: 100_000,
                ..saved
            }),
            None
        ),
        default
    );
    assert!(
        initial_size(
            Some(&WindowGeometry {
                width: 480,
                height: 270,
                ..saved
            }),
            None
        )
        .restored
    );
    // A small screen shrinks the default, keeping 16:9; a big one leaves it alone.
    let small = initial_size(None, Some((1280, 800)));
    assert_eq!(
        (small.width, small.height, small.restored),
        (896, 504, false)
    );
    assert_eq!(initial_size(None, Some((3840, 2160))), default);
}

#[test]
fn saves_size_without_a_position() {
    let g = geometry_to_save((1000, 600), false);
    assert_eq!(
        (g.x, g.y, g.width, g.height, g.maximized),
        (0, 0, 1000, 600, false)
    );
    assert_eq!(geometry_to_save((0, -5), true).width, 1);
}
