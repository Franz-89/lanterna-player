use super::*;

#[test]
fn fits_video_into_seventy_percent_of_the_screen() {
    // 4K work area, 1080p video: width-limited by height 2080*0.7/1080.
    let (w, h) = fit_client_size((1920, 1080), (3840, 2000), 0.7, (720, 405));
    assert_eq!((w, h), (2489, 1400));
    assert!((w as f32 / h as f32 - 16.0 / 9.0).abs() < 0.01);
    // Portrait video is limited by height.
    let (w, h) = fit_client_size((1080, 1920), (3840, 2000), 0.7, (720, 405));
    assert!(h <= 1400 && w < h);
}

fn rect(l: i32, t: i32, r: i32, b: i32) -> RECT {
    RECT { left: l, top: t, right: r, bottom: b }
}

#[test]
fn scales_video_in_physical_pixels() {
    let min = (480, 270);
    assert_eq!(scaled_client_size((1920, 1080), 1.0, (2560, 1400), min), (1920, 1080));
    assert_eq!(scaled_client_size((1920, 1080), 0.5, (2560, 1400), min), (960, 540));
    assert_eq!(scaled_client_size((1920, 1080), 2.0, (4000, 2400), min), (3840, 2160));
    assert_eq!(scaled_client_size((640, 360), 0.5, (2560, 1400), min), min);
    assert_eq!(scaled_client_size((640, 480), 0.5, (2560, 1400), min), (480, 360));
}

#[test]
fn scaled_video_fits_with_its_aspect_ratio() {
    let min = (480, 270);
    assert_eq!(scaled_client_size((3840, 2160), 1.0, (1920, 1040), min), (1849, 1040));
    assert_eq!(scaled_client_size((1920, 1080), 2.0, (1920, 1080), min), (1920, 1080));
    assert_eq!(scaled_client_size((1920, 1080), 2.0, (1700, 1040), min), (1700, 956));
    assert_eq!(scaled_client_size((640, 360), 0.5, (400, 250), min), (400, 225));
}

#[test]
fn placement_preserves_the_center_unless_it_hits_a_work_area_edge() {
    let work = rect(-1000, 40, 0, 840);
    let outer = (400, 300);
    assert_eq!(place_around_center((-500, 440), outer, work), (-700, 290));
    assert_eq!(place_around_center((-950, 440), outer, work), (-1000, 290));
    assert_eq!(place_around_center((-50, 440), outer, work), (-400, 290));
    assert_eq!(place_around_center((-500, 80), outer, work), (-700, 40));
    assert_eq!(place_around_center((-500, 800), outer, work), (-700, 540));
    assert_eq!(place_around_center((-950, 800), outer, work), (-1000, 540));
}

#[test]
fn pip_resize_keeps_the_aspect_ratio() {
    let aspect = 16.0 / 9.0;
    // Dragging the right edge: the height follows, the top-left corner stays.
    let mut r = rect(100, 100, 700, 300);
    constrain_aspect(&mut r, 2, aspect, 240);
    assert_eq!((r.left, r.top, r.right, r.bottom), (100, 100, 700, 438));
    // Dragging the top edge: the width follows from the new height.
    let mut r = rect(100, 100, 500, 500);
    constrain_aspect(&mut r, WMSZ_TOP, aspect, 240);
    assert_eq!((r.right - r.left, r.bottom), (711, 500));
    // Dragging the top-left corner anchors the bottom-right corner.
    let mut r = rect(50, 60, 500, 400);
    constrain_aspect(&mut r, WMSZ_TOPLEFT, aspect, 240);
    assert_eq!((r.right, r.bottom, r.right - r.left), (500, 400, 450));
    assert_eq!(r.bottom - r.top, 253);
    // Never narrower than the minimum.
    let mut r = rect(0, 0, 100, 60);
    constrain_aspect(&mut r, 8, aspect, 240);
    assert_eq!((r.right - r.left, r.bottom - r.top), (240, 135));
}

#[test]
fn pip_edges_and_corners_are_hit() {
    let hit = |x, y| pip_hit(400, 225, x, y, 8, 16);
    assert_eq!(hit(200, 100), HTCLIENT);
    assert_eq!(hit(2, 100), HTLEFT);
    assert_eq!(hit(398, 100), HTRIGHT);
    assert_eq!(hit(200, 2), HTTOP);
    assert_eq!(hit(200, 223), HTBOTTOM);
    assert_eq!(hit(3, 3), HTTOPLEFT);
    assert_eq!(hit(12, 2), HTTOPLEFT);
    assert_eq!(hit(397, 222), HTBOTTOMRIGHT);
    assert_eq!(hit(12, 12), HTCLIENT);
    assert_eq!(pip_size(144, 16.0 / 9.0, 400.0), (600, 338));
}

#[test]
fn small_screens_and_tiny_videos_respect_the_minimum() {
    let (w, h) = fit_client_size((160, 90), (3840, 2000), 0.7, (720, 405));
    assert!(w >= 720 && h >= 405);
    let (w, h) = fit_client_size((1920, 1080), (800, 500), 0.7, (720, 405));
    assert!(w <= 800 && h <= 500);
}
