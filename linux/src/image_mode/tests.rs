use super::*;

#[test]
fn wheel_zoom_is_1_2_per_notch_and_proportional_for_fractions() {
    assert!((wheel_zoom_factor(1.0) - 1.2).abs() < 1e-12);
    assert!((wheel_zoom_factor(-1.0) - 1.0 / 1.2).abs() < 1e-12);
    assert!((wheel_zoom_factor(0.0) - 1.0).abs() < 1e-12);
    assert!((wheel_zoom_factor(0.5) - 1.2_f64.sqrt()).abs() < 1e-12);
    // Four quarter notches add up to one notch.
    assert!((wheel_zoom_factor(0.25).powi(4) - 1.2).abs() < 1e-12);
}

#[test]
fn keys_zoom_by_a_quarter() {
    assert!((KEY_ZOOM_FACTOR.powi(1) - 1.25).abs() < 1e-12);
    assert!((KEY_ZOOM_FACTOR.powi(-1) - 0.8).abs() < 1e-12);
}

#[test]
fn the_window_is_kept_from_one_picture_to_the_next_only() {
    // From nothing, a video or audio to a picture: sized from the picture.
    assert!(fits_window(true, false));
    // From a picture to the next: kept.
    assert!(!fits_window(true, true));
    // A video after a picture, or after a video: follows the setting.
    assert!(fits_window(false, true));
    assert!(fits_window(false, false));
}

#[test]
fn rotation_steps_wrap_round_in_quarter_turns() {
    assert_eq!(rotation_after(0, 1), 90);
    assert_eq!(rotation_after(270, 1), 0);
    assert_eq!(rotation_after(0, -1), 270);
    assert_eq!(rotation_after(90, -1), 0);
    assert_eq!(rotation_after(180, 2), 0);
}

#[test]
fn the_zoom_message_is_a_percentage_or_fit() {
    assert_eq!(zoom_percent(true, 0.37), None);
    assert_eq!(zoom_percent(false, 1.0), Some(100));
    assert_eq!(zoom_percent(false, 2.504), Some(250));
    assert_eq!(zoom_percent(false, 0.001), Some(1));
}
