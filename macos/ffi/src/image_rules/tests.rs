use super::*;

fn state(scale: f64, fit: bool) -> ImageViewState {
    ImageViewState {
        scale,
        fit,
        pannable: false,
    }
}

#[test]
fn the_steps_are_the_cores() {
    assert!((image_key_zoom_factor(1) - 1.25).abs() < 1e-12);
    assert!((image_wheel_zoom_factor(-1.0) - 1.0 / 1.2).abs() < 1e-12);
    assert_eq!(image_zoom_percent(true, 0.4), None);
    assert_eq!(image_zoom_percent(false, 0.001), Some(1));
    assert_eq!(image_rotation_after(0, -1), 270);
}

#[test]
fn actual_size_maps_the_cores_three_answers() {
    assert_eq!(
        image_actual_size_step(state(0.4, true)),
        ActualSizeStep::Toggle
    );
    assert_eq!(
        image_actual_size_step(state(2.0, false)),
        ActualSizeStep::Zoom { factor: 0.5 }
    );
    assert_eq!(
        image_actual_size_step(state(1.001, false)),
        ActualSizeStep::Keep
    );
}
