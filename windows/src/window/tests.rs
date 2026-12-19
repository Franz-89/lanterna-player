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
fn small_screens_and_tiny_videos_respect_the_minimum() {
    let (w, h) = fit_client_size((160, 90), (3840, 2000), 0.7, (720, 405));
    assert!(w >= 720 && h >= 405);
    let (w, h) = fit_client_size((1920, 1080), (800, 500), 0.7, (720, 405));
    assert!(w <= 800 && h <= 500);
}
