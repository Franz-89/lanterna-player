
use super::super::view::WIDTH;
use super::super::view::HEIGHT;
use super::wndproc::fit_factor;
#[test]
fn the_page_is_shrunk_to_fit_a_small_work_area() {
    // 1080p at 250 %: the work area is about 1920 x 1040 pixels, the frame needs 25 % more than that.
    let fit = fit_factor(240, (1920, 1040), (16, 39));
    assert!(fit < 1.0 && fit > 0.5, "{fit}");
    let scale = 2.5 * fit;
    assert!((HEIGHT * scale).round() as i32 + 39 <= 1040);
    assert!((WIDTH * scale).round() as i32 + 16 <= 1920);
    // Enough room: nothing changes.
    assert_eq!(fit_factor(96, (1920, 1040), (16, 39)), 1.0);
    assert_eq!(fit_factor(144, (2560, 1400), (16, 39)), 1.0);
}
