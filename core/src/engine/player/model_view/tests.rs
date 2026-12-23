use super::*;
use crate::model3d::testing::{binary_stl, cube};
use crate::model3d::{MIN_BUDGET, MOVING_BUDGET, ModelLayer, ModelLayers};
use crate::model3d::{ModelFormat, load_bytes};

const VIEWPORT: (f64, f64) = (800.0, 600.0);

fn view() -> ModelView {
    let scene = load_bytes(&binary_stl(&[0; 80], &cube()), ModelFormat::Stl, None).unwrap();
    ModelView::new(scene)
}

fn yaw(v: &ModelView) -> f64 {
    lock(&v.ctl).camera.yaw_degrees()
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[test]
fn a_new_view_asks_for_one_draw_and_then_rests() {
    let v = view();
    assert!(v.tick(0.0), "the first picture is drawn");
    assert!(!v.tick(0.1));
    assert!(!v.is_animating());
}

#[test]
fn an_input_asks_for_a_draw() {
    let v = view();
    v.tick(0.0);
    v.pan(10.0, 0.0, VIEWPORT);
    assert!(v.tick(0.1));
    assert!(!v.tick(0.2));
    v.set_wireframe(true);
    assert!(v.tick(0.3));
    assert!(v.state().wireframe);
    assert!(v.frame(800.0, 600.0, DepthRange::MinusOneToOne).wireframe);
}

#[test]
fn a_reset_eases_back_to_the_fitted_view_and_then_stops() {
    let v = view();
    let home = yaw(&v);
    v.key_orbit(3.0, 0.0);
    assert!((yaw(&v) - home).abs() > 1.0);
    v.reset();
    assert!(v.is_animating());
    let mut now = 0.0;
    v.tick(now);
    for _ in 0..40 {
        now += 0.02;
        v.tick(now);
    }
    assert!(!v.is_animating(), "250 ms are over");
    assert!((yaw(&v) - home).abs() < 1e-6);
}

#[test]
fn the_turntable_turns_slowly_and_a_drag_stops_it() {
    let v = view();
    v.tick(0.0);
    let start = yaw(&v);
    v.set_auto_rotate(true);
    assert!(v.is_animating());
    v.tick(1.0);
    assert!(v.tick(1.05), "the turntable asks for a draw on every step");
    let turned = yaw(&v) - start;
    assert!(
        (turned - AUTO_ROTATE_DEG_PER_SEC * 0.05).abs() < 1e-6,
        "{turned}"
    );
    v.begin_drag();
    assert!(!v.state().auto_rotate);
    assert!(!v.is_animating());
    let still = yaw(&v);
    v.tick(2.0);
    assert_eq!(yaw(&v), still);
}

#[test]
fn a_late_tick_does_not_make_the_turntable_jump() {
    let v = view();
    v.set_auto_rotate(true);
    v.tick(0.0);
    let before = yaw(&v);
    v.tick(60.0);
    let turned = (yaw(&v) - before).abs();
    assert!(
        turned <= AUTO_ROTATE_DEG_PER_SEC * MAX_TICK_SECONDS + 1e-9,
        "{turned}"
    );
}

#[test]
fn a_key_turn_takes_the_turntable_away_too() {
    let v = view();
    v.set_auto_rotate(true);
    v.key_orbit(1.0, 0.0);
    assert!(!v.state().auto_rotate);
}

#[test]
fn a_pinch_factor_is_a_number_of_wheel_steps() {
    let a = view();
    let b = view();
    let d0 = lock(&a.ctl).camera.distance();
    a.zoom_factor(ZOOM_STEP.powi(3), (400.0, 300.0), VIEWPORT);
    b.zoom_steps(3.0, (400.0, 300.0), VIEWPORT);
    let (da, db) = (
        lock(&a.ctl).camera.distance(),
        lock(&b.ctl).camera.distance(),
    );
    assert!(da < d0, "zooming in comes closer");
    assert!((da - db).abs() < 1e-9 * d0, "{da} {db}");
    for bad in [0.0, -2.0, f64::NAN, f64::INFINITY] {
        a.zoom_factor(bad, (0.0, 0.0), VIEWPORT);
        assert_eq!(lock(&a.ctl).camera.distance(), da, "{bad}");
    }
}

#[test]
fn nonsense_viewports_and_pointers_never_break_the_camera() {
    let v = view();
    v.orbit(f64::NAN, 5.0, (0.0, 0.0), 1.0);
    v.pan(1.0, 1.0, (f64::NAN, -3.0));
    v.zoom_steps(1.0, (f64::NAN, 0.0), (0.0, 0.0));
    let f = v.frame(0.0, f64::NAN, DepthRange::ZeroToOne);
    assert!(f.view.iter().chain(&f.projection).all(|x| x.is_finite()));
    assert!(f.eye.iter().chain(&f.light).all(|x| x.is_finite()));
}

#[test]
fn a_viewport_that_is_not_one_ignores_drag_pan_and_zoom() {
    let v = view();
    v.frame(800.0, 600.0, DepthRange::MinusOneToOne);
    v.tick(0.0);
    let (yaw0, dist0) = {
        let c = lock(&v.ctl);
        (c.camera.yaw_degrees(), c.camera.distance())
    };
    for bad in [
        (0.0, 600.0),
        (800.0, 0.0),
        (f64::NAN, 600.0),
        (800.0, f64::INFINITY),
        (-1.0, -1.0),
    ] {
        v.orbit(30.0, 10.0, bad, 1.0);
        v.pan(30.0, 10.0, bad);
        v.zoom_steps(3.0, (10.0, 10.0), bad);
        v.zoom_factor(2.0, (10.0, 10.0), bad);
    }
    let c = lock(&v.ctl);
    assert_eq!((c.camera.yaw_degrees(), c.camera.distance()), (yaw0, dist0));
}

#[test]
fn a_zoomed_and_turned_camera_keeps_its_relative_size_when_the_window_changes_shape() {
    let v = view();
    v.frame(800.0, 800.0, DepthRange::MinusOneToOne);
    v.key_orbit(2.0, 1.0);
    v.zoom_steps(2.0, (400.0, 400.0), (800.0, 800.0));
    let (before, home_before, yaw0, pitch0) = {
        let c = lock(&v.ctl);
        (
            c.camera.distance(),
            c.camera.home_distance(),
            c.camera.yaw_degrees(),
            c.camera.pitch_degrees(),
        )
    };
    // A narrow window needs a farther camera to fit the width.
    v.frame(300.0, 900.0, DepthRange::MinusOneToOne);
    let c = lock(&v.ctl);
    let ratio = c.camera.home_distance() / home_before;
    assert!(ratio > 1.5, "{ratio}");
    assert!((c.camera.distance() / before - ratio).abs() < 1e-9);
    assert_eq!(
        (c.camera.yaw_degrees(), c.camera.pitch_degrees()),
        (yaw0, pitch0)
    );
}

#[test]
fn the_light_follows_the_camera_from_over_the_shoulder() {
    let v = view();
    let back_of = |f: &ModelFrame| {
        let m = f.view;
        [m[2], m[6], m[10]]
    };
    let first = v.frame(800.0, 600.0, DepthRange::MinusOneToOne);
    let len = dot(first.light, first.light).sqrt();
    assert!((len - 1.0).abs() < 1e-5);
    assert!(
        dot(first.light, back_of(&first)) > 0.7,
        "the lit side faces the viewer"
    );
    v.key_orbit(4.0, 2.0);
    let second = v.frame(800.0, 600.0, DepthRange::MinusOneToOne);
    assert!(dot(second.light, back_of(&second)) > 0.7);
    assert_ne!(
        first.light, second.light,
        "the light turned with the camera"
    );
    // Up and to the left of the eye: positive on screen up, negative on screen right.
    let m = second.view;
    let (right, up) = ([m[0], m[4], m[8]], [m[1], m[5], m[9]]);
    assert!(dot(second.light, up) > 0.0);
    assert!(dot(second.light, right) < 0.0);
}

#[test]
fn the_depth_range_changes_the_projection_only() {
    let v = view();
    let gl = v.frame(800.0, 600.0, DepthRange::MinusOneToOne);
    let d3d = v.frame(800.0, 600.0, DepthRange::ZeroToOne);
    assert_eq!(gl.view, d3d.view);
    assert_eq!(gl.eye, d3d.eye);
    assert_ne!(gl.projection, d3d.projection);
}

#[test]
fn a_tall_viewport_frames_the_model_from_farther_away() {
    let v = view();
    let wide = v.frame(800.0, 600.0, DepthRange::MinusOneToOne).eye;
    let tall = v.frame(300.0, 900.0, DepthRange::MinusOneToOne).eye;
    let distance = |eye: [f32; 3]| {
        let t = lock(&v.ctl).camera.target();
        ((eye[0] - t[0]).powi(2) + (eye[1] - t[1]).powi(2) + (eye[2] - t[2]).powi(2)).sqrt()
    };
    assert!(distance(tall) > distance(wide));
    // Wider than tall changes nothing more: the height decides.
    let wider = v.frame(1600.0, 600.0, DepthRange::MinusOneToOne).eye;
    let again = v.frame(800.0, 600.0, DepthRange::MinusOneToOne).eye;
    assert_eq!(wider, again);
}

#[test]
fn a_viewport_that_changes_keeps_a_camera_the_user_moved() {
    let v = view();
    v.frame(800.0, 600.0, DepthRange::MinusOneToOne);
    v.key_orbit(2.0, 0.0);
    let moved = yaw(&v);
    v.frame(300.0, 900.0, DepthRange::MinusOneToOne);
    assert_eq!(yaw(&v), moved);
}

#[test]
fn the_events_of_the_file_before_are_ignored_but_volume_is_not() {
    let change = |name: &str| MpvEvent::PropertyChange {
        name: name.into(),
        value: MpvNode::None,
        reply_id: 1,
    };
    for ev in [
        MpvEvent::StartFile,
        MpvEvent::FileLoaded,
        MpvEvent::PlaybackRestart,
        MpvEvent::EndFile {
            reason: EndFileReason::Eof,
            error: None,
        },
        MpvEvent::EndFile {
            reason: EndFileReason::Error,
            error: Some("x".into()),
        },
        change("time-pos"),
        change("duration"),
        change("path"),
        change("eof-reached"),
        change("track-list"),
        change("aid"),
        change("pause"),
        change("paused-for-cache"),
    ] {
        assert!(ignored_while_model_open(&ev), "{ev:?}");
    }
    assert!(!ignored_while_model_open(&change("volume")));
    assert!(!ignored_while_model_open(&change("mute")));
    // The hook must always be released, and the log still flows.
    assert!(!ignored_while_model_open(&MpvEvent::Hook {
        name: HOOK_PRELOADED.into(),
        id: HOOK_ID
    }));
    assert!(!ignored_while_model_open(&MpvEvent::None));
}

#[test]
fn the_details_count_what_the_scene_holds() {
    let v = view();
    let d = ModelDetails::of(&v.scene, 1234);
    assert_eq!(d.format, ModelFormat::Stl);
    assert_eq!(d.triangles, 12);
    assert_eq!(d.parts, 1);
    assert_eq!((d.textures, d.file_size), (0, 1234));
    assert!(d.vertices >= 8 && d.warnings.is_empty());
}

fn scene_with_layers() -> Scene {
    use crate::model3d::{Material, Part, UpAxis};
    let mut scene = load_bytes(&binary_stl(&[0; 80], &cube()), ModelFormat::Stl, None).unwrap();
    scene.up = UpAxis::Z;
    scene.parts = vec![Part {
        first_index: 0,
        index_count: scene.indices.len() as u32,
        material: Some(0),
    }];
    // A tinted colour and a glow: these two layers exist, the others do not.
    scene.materials = vec![Material {
        base_color: [0.8, 0.4, 0.2, 1.0],
        emissive: [0.5, 0.5, 0.5],
        ..Material::default()
    }];
    scene
}

fn view_with_layers() -> ModelView {
    ModelView::new(scene_with_layers())
}

#[test]
fn a_new_view_has_every_layer_the_file_has_on_and_none_it_lacks() {
    let v = view_with_layers();
    let state = v.state();
    assert_eq!(
        state.available,
        ModelLayers::only(ModelLayer::Color).with(ModelLayer::Glow)
    );
    assert_eq!(state.layers, state.available);
    // A bare mesh has none to show.
    let bare = view().state();
    assert!(bare.available.is_empty() && bare.layers.is_empty());
}

#[test]
fn a_layer_the_file_has_can_be_switched_and_asks_for_a_draw() {
    let v = view_with_layers();
    v.tick(0.0);
    assert_eq!(
        v.toggle_layer(ModelLayer::Glow),
        Some(ModelLayers::ALL.without(ModelLayer::Glow))
    );
    assert!(v.tick(0.1), "the picture changes");
    assert!(!v.state().layers.contains(ModelLayer::Glow));
    let frame = v.frame(800.0, 600.0, DepthRange::MinusOneToOne);
    assert!(!frame.layers.contains(ModelLayer::Glow));
    assert!(frame.layers.contains(ModelLayer::Color));
    v.toggle_layer(ModelLayer::Glow);
    assert!(v.state().layers.contains(ModelLayer::Glow));
}

#[test]
fn a_layer_the_file_lacks_cannot_be_switched_and_the_frame_has_it_on() {
    let v = view_with_layers();
    v.tick(0.0);
    assert_eq!(v.toggle_layer(ModelLayer::Relief), None);
    assert!(!v.tick(0.1), "nothing changed");
    assert!(!v.state().layers.contains(ModelLayer::Relief));
    // The frame leaves the layers the file lacks on: the picture of a plain file is the plain one.
    let frame = v.frame(800.0, 600.0, DepthRange::MinusOneToOne);
    assert!(frame.layers.contains(ModelLayer::Relief) && frame.layers.contains(ModelLayer::Metal));
}

#[test]
fn the_layers_a_view_starts_with_are_the_ones_it_is_given() {
    let v = ModelView::with_layers(scene_with_layers(), ModelLayers::only(ModelLayer::Color));
    let state = v.state();
    assert_eq!(state.layers, ModelLayers::only(ModelLayer::Color));
    assert!(state.available.contains(ModelLayer::Glow));
    let frame = v.frame(1.0, 1.0, DepthRange::MinusOneToOne);
    assert!(!frame.layers.contains(ModelLayer::Glow) && frame.layers.contains(ModelLayer::Color));
}

fn cloud_view() -> ModelView {
    let ply = b"ply\nformat ascii 1.0\nelement vertex 2\nproperty float x\nproperty float y\nproperty float z\nend_header\n0 0 0\n1 2 3\n";
    ModelView::new(load_bytes(ply, ModelFormat::Ply, None).unwrap())
}

#[test]
fn a_cloud_has_no_wireframe() {
    let v = cloud_view();
    assert!(!v.state().triangles);
    v.set_wireframe(true);
    assert!(!v.state().wireframe);
    assert!(!v.frame(800.0, 600.0, DepthRange::MinusOneToOne).wireframe);
    assert!(view().state().triangles);
}

/// A cloud with more points than a moving frame needs to draw whole.
fn big_cloud_view() -> ModelView {
    use crate::model3d::{Bounds, Point, testing::empty_scene};
    let mut scene = empty_scene(ModelFormat::Ply);
    scene.points = (0..MIN_BUDGET + 1000)
        .map(|i| Point::new([(i % 500) as f32, (i / 500) as f32, 0.0], [255; 4], None))
        .collect();
    scene.bounds = Bounds::from_points(&scene.points);
    ModelView::new(scene)
}

fn budget(v: &ModelView) -> usize {
    v.frame(800.0, 600.0, DepthRange::MinusOneToOne)
        .point_budget
}

/// The budget of a frame asked for `ms` after `start`: a busy machine cannot change the gap.
fn budget_at(v: &ModelView, start: Instant, ms: u64) -> usize {
    v.next_budget(&mut lock(&v.ctl), start + Duration::from_millis(ms))
}

/// The last step stays fresh, however long the test takes to look.
fn keep_unsettled(v: &ModelView) {
    lock(&v.ctl).moved_at = Some(Instant::now() + Duration::from_secs(3600));
}

/// The last step is longer ago than the view needs to settle.
fn let_settle(v: &ModelView) {
    lock(&v.ctl).moved_at = None;
}

#[test]
fn a_drag_draws_a_prefix_and_exactly_one_whole_picture_follows_the_release() {
    let v = big_cloud_view();
    assert!(v.tick(0.0));
    assert_eq!(budget(&v), usize::MAX);
    v.begin_drag();
    assert!(v.tick(0.1));
    assert!(budget(&v) < usize::MAX);
    v.release(0.2);
    // The release itself is a change; after it nothing is drawn but the one whole picture.
    let mut redraws = 0;
    let mut now = 0.2;
    for _ in 0..50 {
        now += 0.02;
        redraws += usize::from(v.tick(now));
    }
    assert_eq!(redraws, 1, "one picture, whole, and then rest");
    assert_eq!(budget(&v), usize::MAX);
    assert!(!v.is_animating());
}

#[test]
fn a_zoom_step_counts_as_moving_until_the_view_has_been_still_a_moment() {
    let v = big_cloud_view();
    v.tick(0.0);
    v.zoom_steps(1.0, (400.0, 300.0), VIEWPORT);
    keep_unsettled(&v);
    assert!(v.tick(0.1));
    assert!(budget(&v) < usize::MAX);
    assert!(v.is_animating(), "the host keeps ticking while it settles");
    let_settle(&v);
    assert!(v.tick(0.4), "the whole picture is drawn once");
    assert_eq!(budget(&v), usize::MAX);
    assert!(!v.is_animating());
    assert!(!v.tick(0.5), "nothing is drawn at rest");
    // A key step is the same.
    v.key_orbit(1.0, 0.0);
    keep_unsettled(&v);
    assert!(budget(&v) < usize::MAX);
}

#[test]
fn a_picture_drawn_in_part_keeps_the_host_ticking_until_the_whole_one() {
    let v = big_cloud_view();
    v.tick(0.0);
    v.zoom_steps(1.0, (400.0, 300.0), VIEWPORT);
    assert!(v.tick(0.1));
    assert!(budget(&v) < usize::MAX);
    // The moment to settle runs out after the frame was asked for and before the host asks whether to go on.
    std::thread::sleep(std::time::Duration::from_millis(220));
    assert!(v.is_animating(), "the picture on screen is a partial one");
    assert!(v.tick(0.4));
    assert_eq!(budget(&v), usize::MAX);
    assert!(!v.is_animating());
}

#[test]
fn a_drag_held_still_does_not_keep_the_host_ticking() {
    let v = big_cloud_view();
    v.tick(0.0);
    v.begin_drag();
    v.pan(5.0, 0.0, VIEWPORT);
    std::thread::sleep(std::time::Duration::from_millis(220));
    assert!(v.tick(0.1));
    assert!(!v.is_animating());
    assert!(budget(&v) < usize::MAX);
    v.release(0.2);
    assert!(v.tick(0.3), "a pan ends with the whole picture too");
    assert_eq!(budget(&v), usize::MAX);
}

#[test]
fn a_mesh_or_a_small_cloud_never_settles() {
    for v in [view(), cloud_view()] {
        v.tick(0.0);
        v.zoom_steps(1.0, (400.0, 300.0), VIEWPORT);
        v.key_orbit(1.0, 0.0);
        assert!(!v.is_animating());
        assert_eq!(budget(&v), usize::MAX);
    }
}

#[test]
fn the_budget_halves_on_slow_frames_and_grows_back_on_quick_ones() {
    let v = big_cloud_view();
    v.begin_drag();
    let start = Instant::now();
    let first = budget_at(&v, start, 0);
    assert_eq!(first, MOVING_BUDGET);
    let mut last = first;
    for i in 1..=3 {
        // Moves queue up (two since the last frame) and the frame comes late.
        v.orbit(1.0, 0.0, VIEWPORT, 0.0);
        v.orbit(1.0, 0.0, VIEWPORT, 0.0);
        let now = budget_at(&v, start, 35 * i);
        assert!(now <= last / 2 + 1 && now >= MIN_BUDGET, "{last} -> {now}");
        last = now;
    }
    for i in 1..=5 {
        let now = budget_at(&v, start, 105 + 10 * i);
        assert!(now > last, "{last} -> {now}");
        last = now;
    }
    assert!(last <= MOVING_BUDGET);
}

#[test]
fn sparse_moves_never_lower_the_budget() {
    let v = big_cloud_view();
    v.begin_drag();
    let start = Instant::now();
    budget_at(&v, start, 0);
    for i in 1..=4 {
        // One move per frame, 40 ms apart: the gap is the user's pace.
        v.orbit(1.0, 0.0, VIEWPORT, 0.0);
        assert_eq!(budget_at(&v, start, 40 * i), MOVING_BUDGET);
    }
}

#[test]
fn a_new_movement_starts_from_the_full_budget() {
    let v = big_cloud_view();
    v.begin_drag();
    let start = Instant::now();
    budget_at(&v, start, 0);
    for i in 1..=3 {
        v.orbit(1.0, 0.0, VIEWPORT, 0.0);
        v.orbit(1.0, 0.0, VIEWPORT, 0.0);
        budget_at(&v, start, 35 * i);
    }
    assert!(budget_at(&v, start, 127) < MOVING_BUDGET);
    v.release(0.0);
    let_settle(&v);
    assert_eq!(budget(&v), usize::MAX, "at rest");
    v.zoom_steps(1.0, (400.0, 300.0), VIEWPORT);
    keep_unsettled(&v);
    assert_eq!(budget(&v), MOVING_BUDGET);
}

#[test]
fn a_view_that_opens_during_a_drag_starts_out_moving() {
    let v = big_cloud_view();
    v.set_dragging(true);
    assert!(budget(&v) < usize::MAX);
    v.release(0.0);
    assert_eq!(budget(&v), usize::MAX);
}
