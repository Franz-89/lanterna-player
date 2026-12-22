use super::*;

fn state(scale: f64, fit: bool) -> ImageViewState {
    ImageViewState {
        scale,
        fit,
        pannable: false,
    }
}

#[test]
fn wheel_zoom_is_1_2_per_notch_and_proportional_for_fractions() {
    assert!((wheel_zoom_factor(1.0) - 1.2).abs() < 1e-12);
    assert!((wheel_zoom_factor(-1.0) - 1.0 / 1.2).abs() < 1e-12);
    assert!((wheel_zoom_factor(0.0) - 1.0).abs() < 1e-12);
    assert!((wheel_zoom_factor(0.5) - 1.2_f64.sqrt()).abs() < 1e-12);
    assert!((wheel_zoom_factor(0.25).powi(4) - 1.2).abs() < 1e-12);
}

#[test]
fn keys_zoom_by_a_quarter_per_press() {
    assert!((key_zoom_factor(1) - 1.25).abs() < 1e-12);
    assert!((key_zoom_factor(-1) - 0.8).abs() < 1e-12);
    assert!((key_zoom_factor(2) - 1.5625).abs() < 1e-12);
    assert!((key_zoom_factor(0) - 1.0).abs() < 1e-12);
}

#[test]
fn the_zoom_message_is_a_percentage_or_nothing_while_fitting() {
    assert_eq!(zoom_percent(true, 0.37), None);
    assert_eq!(zoom_percent(false, 1.0), Some(100));
    assert_eq!(zoom_percent(false, 2.504), Some(250));
    assert_eq!(zoom_percent(false, 0.001), Some(1));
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
fn actual_size_toggles_from_fit_zooms_by_the_inverse_and_keeps_one_to_one() {
    assert_eq!(actual_size_step(state(0.4, true)), ActualSizeStep::Toggle);
    assert_eq!(
        actual_size_step(state(2.0, false)),
        ActualSizeStep::Zoom(0.5)
    );
    assert_eq!(
        actual_size_step(state(0.5, false)),
        ActualSizeStep::Zoom(2.0)
    );
    assert_eq!(actual_size_step(state(1.0, false)), ActualSizeStep::Keep);
    assert_eq!(actual_size_step(state(1.004, false)), ActualSizeStep::Keep);
    assert_eq!(
        actual_size_step(state(0.994, false)),
        ActualSizeStep::Zoom(1.0 / 0.994)
    );
}
