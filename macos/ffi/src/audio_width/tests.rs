use super::*;

fn frame(x: f64, y: f64, width: f64, height: f64) -> GeoFrame {
    GeoFrame {
        x,
        y,
        width,
        height,
    }
}

/// AppKit counts `y` upwards: the top edge of the window is `y + height` and it is the one that stays.
#[test]
fn a_window_that_grows_keeps_its_top_and_stays_on_screen() {
    let area = frame(0.0, 0.0, 1440.0, 875.0);
    let high = place_audio_window(frame(100.0, 600.0, 660.0, 160.0), 660.0, 480.0, area);
    assert_eq!(high, frame(100.0, 280.0, 660.0, 480.0));
    // Near the lower edge there is no room below: the window moves up.
    let low = place_audio_window(frame(100.0, 10.0, 660.0, 160.0), 660.0, 480.0, area);
    assert_eq!(low, frame(100.0, 0.0, 660.0, 480.0));
}

#[test]
fn screens_with_a_negative_origin_or_above_the_main_one_hold_the_window() {
    let left = frame(-1920.0, -200.0, 1920.0, 1080.0);
    let placed = place_audio_window(frame(-300.0, -180.0, 660.0, 160.0), 660.0, 480.0, left);
    assert_eq!(placed, frame(-660.0, -200.0, 660.0, 480.0));
    let above = frame(0.0, 900.0, 1440.0, 900.0);
    let placed = place_audio_window(frame(10.0, 1600.0, 660.0, 160.0), 660.0, 480.0, above);
    assert_eq!(placed, frame(10.0, 1280.0, 660.0, 480.0));
}
