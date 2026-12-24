use super::*;

#[test]
fn the_left_button_orbits_and_shift_or_the_middle_button_pans() {
    assert_eq!(
        drag_for_press(true, false, false, false),
        Some(DragKind::Orbit)
    );
    assert_eq!(
        drag_for_press(true, false, false, true),
        Some(DragKind::Pan)
    );
    assert_eq!(
        drag_for_press(true, false, true, false),
        Some(DragKind::Pan)
    );
    assert_eq!(drag_for_press(true, false, true, true), Some(DragKind::Pan));
}

#[test]
fn a_press_on_a_control_the_bar_or_the_header_never_drags_the_model() {
    for (middle, shift) in [(false, false), (false, true), (true, false)] {
        assert_eq!(drag_for_press(true, true, middle, shift), None);
    }
}

#[test]
fn without_a_model_no_press_drags_it() {
    assert_eq!(drag_for_press(false, false, false, false), None);
    assert_eq!(drag_for_press(false, false, true, true), None);
}

#[test]
fn the_wheel_zooms_towards_the_pointer_or_the_centre() {
    assert_eq!(zoom_point(Some((10.0, 20.0)), (800.0, 600.0)), (10.0, 20.0));
    assert_eq!(zoom_point(None, (800.0, 600.0)), (400.0, 300.0));
}

#[test]
fn scrolling_up_zooms_in() {
    assert_eq!(wheel_zoom_steps(-1.0), 1.0);
    assert_eq!(wheel_zoom_steps(0.5), -0.5);
}

#[test]
fn only_a_missing_file_warns_about_files() {
    use lanterna_core::model3d::ModelFormat;
    let details = |warnings| ModelDetails {
        points: 0,
        format: ModelFormat::Obj,
        triangles: 1,
        vertices: 3,
        parts: 1,
        textures: 0,
        file_size: 10,
        warnings,
    };
    assert!(!lacks_files(&details(Vec::new())));
    assert!(!lacks_files(&details(vec![Warning::IgnoredExtension(
        "KHR_x".into()
    )])));
    assert!(lacks_files(&details(vec![
        Warning::Skipped {
            what: "faces".into(),
            count: 2
        },
        Warning::MissingFile("a.mtl".into()),
    ])));
}
