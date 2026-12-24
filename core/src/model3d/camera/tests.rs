use super::*;
use crate::model3d::math::{inverse, multiply, transform_point};

const VP: (f64, f64) = (800.0, 600.0);

fn bounds(min: [f32; 3], max: [f32; 3]) -> Bounds {
    Bounds { min, max }
}

fn cube() -> Bounds {
    bounds([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0])
}

fn cam() -> OrbitCamera {
    OrbitCamera::new(&cube(), UpAxis::Y, VP.0 / VP.1)
}

fn viewproj(c: &OrbitCamera, depth: DepthRange) -> Mat4 {
    multiply(&c.projection_matrix(VP.0 / VP.1, depth), &c.view_matrix())
}

fn ndc(c: &OrbitCamera, p: Vec3) -> Vec3 {
    transform_point(&viewproj(c, DepthRange::MinusOneToOne), p).unwrap()
}

/// World point on the target plane under a pointer, through the inverse matrix.
fn unproject_on_target_plane(c: &OrbitCamera, px: (f64, f64)) -> Vec3 {
    let inv = inverse(&viewproj(c, DepthRange::MinusOneToOne)).unwrap();
    let x = 2.0 * px.0 / VP.0 - 1.0;
    let y = 1.0 - 2.0 * px.1 / VP.1;
    let near = transform_point(&inv, Vec3::new(x, y, -1.0)).unwrap();
    let far = transform_point(&inv, Vec3::new(x, y, 1.0)).unwrap();
    let dir = (far - near).normalized();
    let t = Vec3::from_f32(c.target());
    let n = (Vec3::from_f32(c.eye_position()) - t).normalized();
    let s = (t - near).dot(n) / dir.dot(n);
    near + dir * s
}

#[test]
fn fit_frames_the_eight_corners_tightly_for_several_aspects() {
    for aspect in [0.3, 0.75, 1.0, 1.78, 3.0] {
        let b = bounds([-2.0, 0.0, -1.0], [4.0, 3.0, 5.0]);
        let c = OrbitCamera::new(&b, UpAxis::Y, aspect);
        let vp = multiply(
            &c.projection_matrix(aspect, DepthRange::MinusOneToOne),
            &c.view_matrix(),
        );
        let mut widest: f64 = 0.0;
        for x in [b.min[0], b.max[0]] {
            for y in [b.min[1], b.max[1]] {
                for z in [b.min[2], b.max[2]] {
                    let q = transform_point(&vp, Vec3::from_f32([x, y, z])).unwrap();
                    assert!(
                        q.x.abs() <= 1.0 && q.y.abs() <= 1.0 && q.z.abs() <= 1.0,
                        "aspect {aspect}: {q:?}"
                    );
                    widest = widest.max(q.x.abs()).max(q.y.abs());
                }
            }
        }
        // The binding corner sits at 1 / FIT_MARGIN of the half viewport: an 8 % margin.
        assert!(
            (widest - 1.0 / FIT_MARGIN).abs() < 0.01,
            "aspect {aspect}: {widest}"
        );
    }
}

#[test]
fn a_flat_wide_model_fills_the_window_better_than_its_sphere_would() {
    // 4 x 0.2 x 1: the box is far smaller than its bounding sphere in height.
    let b = bounds([-2.0, 0.0, -0.5], [2.0, 0.2, 0.5]);
    let c = OrbitCamera::new(&b, UpAxis::Y, 16.0 / 9.0);
    let sphere = f64::from(b.radius())
        / (c.fov_y / 2.0)
            .sin()
            .min(((c.fov_y / 2.0).tan() * 16.0 / 9.0).atan().sin())
        * FIT_MARGIN;
    assert!(c.distance() < 0.85 * sphere, "{} vs {sphere}", c.distance());
}

#[test]
fn refit_follows_the_box_after_a_resize() {
    let b = bounds([-2.0, 0.0, -1.0], [4.0, 3.0, 5.0]);
    let mut c = OrbitCamera::new(&b, UpAxis::Y, 1.78);
    c.refit(0.5);
    let expected = OrbitCamera::new(&b, UpAxis::Y, 0.5).distance();
    assert!((c.distance() - expected).abs() < 1e-9);
}

#[test]
fn default_view_is_front_right_above() {
    let c = cam();
    let e = c.eye_position();
    assert!(e[0] > 0.0 && e[1] > 0.0 && e[2] > 0.0, "{e:?}");
}

#[test]
fn up_axis_decides_where_the_eye_is() {
    let mut y = cam();
    y.key_orbit(-2.0, 0.0);
    let mut z = OrbitCamera::new(&cube(), UpAxis::Z, 1.0);
    z.reset();
    let ey = y.eye_position();
    let ez = z.eye_position();
    assert!(ey[1] > 0.0 && ey[1].abs() < ey[2].abs() + ey[0].abs());
    // Z-up: above means +Z, the front is -Y.
    assert!(ez[2] > 0.0 && ez[1] < 0.0 && ez[0] > 0.0, "{ez:?}");
    // The view matrix keeps the model upright: +Z maps to screen up.
    let top = transform_point(&z.view_matrix(), Vec3::new(0.0, 0.0, 1.0)).unwrap();
    assert!(top.y > 0.0);
}

#[test]
fn orbit_drag_signs() {
    let mut c = cam();
    let (yaw, pitch) = (c.yaw_degrees(), c.pitch_degrees());
    c.orbit_drag(100.0, 0.0, VP.0, VP.1);
    assert!(c.yaw_degrees() < yaw, "dragging right moves the eye left");
    assert!((yaw - c.yaw_degrees() - 100.0 * 180.0 / VP.0).abs() < 1e-9);
    c.orbit_drag(-200.0, 0.0, VP.0, VP.1);
    assert!(c.yaw_degrees() > yaw);
    let p = c.pitch_degrees();
    c.orbit_drag(0.0, 50.0, VP.0, VP.1);
    assert!(c.pitch_degrees() > p, "dragging down moves the eye up");
    c.orbit_drag(0.0, -100.0, VP.0, VP.1);
    assert!(c.pitch_degrees() < p);
    assert!((pitch - 20.0).abs() < 1e-12);
}

#[test]
fn full_width_drag_is_half_a_turn() {
    let mut c = cam();
    let yaw = c.yaw_degrees();
    c.orbit_drag(VP.0, 0.0, VP.0, VP.1);
    assert!((wrap_deg(c.yaw_degrees() - yaw).abs() - 180.0).abs() < 1e-9);
}

#[test]
fn pitch_is_clamped_short_of_the_poles() {
    let mut c = cam();
    c.orbit_drag(0.0, 100000.0, VP.0, VP.1);
    assert_eq!(c.pitch_degrees(), PITCH_LIMIT_DEG);
    c.orbit_drag(0.0, -1000000.0, VP.0, VP.1);
    assert_eq!(c.pitch_degrees(), -PITCH_LIMIT_DEG);
    assert!(c.view_matrix().iter().all(|v| v.is_finite()));
}

#[test]
fn key_orbit_uses_the_key_step() {
    let mut c = cam();
    c.key_orbit(1.0, 1.0);
    assert!((c.yaw_degrees() - (HOME_YAW_DEG + look::KEY_STEP_DEG)).abs() < 1e-9);
    assert!((c.pitch_degrees() - (HOME_PITCH_DEG + look::KEY_STEP_DEG)).abs() < 1e-9);
}

#[test]
fn zoom_at_keeps_the_point_under_the_pointer_fixed() {
    let mut c = cam();
    c.orbit_drag(60.0, -30.0, VP.0, VP.1);
    for (steps, ptr) in [
        (3.0, (650.0, 120.0)),
        (-2.0, (100.0, 500.0)),
        (1.0, (400.0, 300.0)),
    ] {
        let p = unproject_on_target_plane(&c, ptr);
        let before = ndc(&c, p);
        let d = c.distance();
        c.zoom_at(steps, ptr, VP);
        let after = ndc(&c, p);
        assert!(c.distance() != d);
        assert!(
            (before.x - after.x).abs() < 1e-4 && (before.y - after.y).abs() < 1e-4,
            "{before:?} vs {after:?}"
        );
    }
}

#[test]
fn zoom_steps_scale_the_distance_by_zoom_step() {
    let mut c = cam();
    let d = c.distance();
    c.zoom_at(2.0, (400.0, 300.0), VP);
    assert!((c.distance() - d / look::ZOOM_STEP.powi(2)).abs() < 1e-9);
}

#[test]
fn zoom_distance_is_clamped() {
    let mut c = cam();
    c.zoom_at(1000.0, (400.0, 300.0), VP);
    assert!((c.distance() - 0.1 * 3.0_f64.sqrt()).abs() < 1e-6);
    c.zoom_at(-100000.0, (400.0, 300.0), VP);
    assert!(c.distance() >= 20.0 * 3.0_f64.sqrt() - 1e-6);
    assert!(c.distance() <= (20.0 * 3.0_f64.sqrt()).max(c.home.distance * 3.0) + 1e-6);
}

#[test]
fn pan_makes_the_point_under_the_pointer_follow_it() {
    let mut c = cam();
    c.orbit_drag(-40.0, 25.0, VP.0, VP.1);
    let start = (300.0, 200.0);
    let p = unproject_on_target_plane(&c, start);
    c.pan_drag(80.0, -45.0, VP);
    let q = ndc(&c, p);
    let want = (
        2.0 * (start.0 + 80.0) / VP.0 - 1.0,
        1.0 - 2.0 * (start.1 - 45.0) / VP.1,
    );
    assert!(
        (q.x - want.0).abs() < 1e-4 && (q.y - want.1).abs() < 1e-4,
        "{q:?} {want:?}"
    );
}

#[test]
fn pan_is_limited_around_the_model() {
    let mut c = cam();
    c.pan_drag(-1.0e7, 0.0, VP);
    let off = (Vec3::from_f32(c.target()) - Vec3::from_f32(cube().center())).length();
    assert!(off <= MAX_PAN_RADII * 3.0_f64.sqrt() + 1e-4);
}

#[test]
fn near_and_far_bracket_the_model_at_any_zoom() {
    let mut c = cam();
    let r = f64::from(cube().radius());
    for steps in [0.0, 5.0, -5.0, 40.0, -40.0] {
        c.zoom_at(steps, (200.0, 100.0), VP);
        let (near, far) = c.near_far();
        let dc = (Vec3::from_f32(c.eye_position()) - Vec3::ZERO).length();
        assert!(near > 0.0 && far > near);
        assert!(near <= (dc - r).max(r * 0.001) + 1e-9);
        assert!(far >= dc + r - 1e-9);
    }
}

#[test]
fn depth_ranges_map_near_and_far() {
    let c = cam();
    let (near, far) = c.near_far();
    let eye = Vec3::from_f32(c.eye_position());
    let dir = (Vec3::from_f32(c.target()) - eye).normalized();
    for (depth, near_z) in [
        (DepthRange::MinusOneToOne, -1.0),
        (DepthRange::ZeroToOne, 0.0),
    ] {
        let vp = viewproj(&c, depth);
        let n = transform_point(&vp, eye + dir * near).unwrap();
        let f = transform_point(&vp, eye + dir * far).unwrap();
        assert!((n.z - near_z).abs() < 1e-3, "{n:?}");
        assert!((f.z - 1.0).abs() < 1e-3, "{f:?}");
    }
}

#[test]
fn animated_reset_ends_at_the_fit_view_by_the_short_way() {
    let mut c = cam();
    // Yaw 170 is 160 degrees from the home yaw 30 one way and 200 the other.
    c.key_orbit(140.0 / look::KEY_STEP_DEG, 0.0);
    c.orbit_drag(0.0, 40.0, VP.0, VP.1);
    c.pan_drag(30.0, 10.0, VP);
    assert_eq!(c.yaw_degrees(), 170.0);
    c.reset_animated();
    assert!(c.is_animating());
    let mut last = c.yaw_degrees();
    let mut steps = 0;
    while c.is_animating() {
        assert!(c.tick(1.0 / 60.0));
        assert!(
            c.yaw_degrees() <= last + 1e-9,
            "yaw must decrease monotonically"
        );
        last = c.yaw_degrees();
        steps += 1;
        assert!(steps < 100);
    }
    assert!((15..=17).contains(&steps), "{steps}");
    assert_eq!(c.yaw_degrees(), HOME_YAW_DEG);
    assert_eq!(c.pitch_degrees(), HOME_PITCH_DEG);
    assert_eq!(c.distance(), cam().distance());
    assert_eq!(c.target(), cam().target());

    // From the other side the short way crosses +-180.
    let mut c = cam();
    c.key_orbit(-14.0, 0.0); // 30 - 210 = -180
    c.reset_animated();
    c.tick(0.05);
    assert!(c.yaw_degrees() < -150.0 || c.yaw_degrees() > 150.0 || c.yaw_degrees() < 0.0);
}

#[test]
fn inertia_coasts_after_release_and_stops() {
    let mut c = cam();
    c.begin_drag();
    for i in 0..6 {
        c.orbit_drag_at(-20.0, 0.0, VP.0, VP.1, i as f64 * 0.016);
    }
    let yaw = c.yaw_degrees();
    c.release(5.0 * 0.016 + 0.005);
    assert!(c.is_animating());
    assert!(c.tick(0.016));
    assert!(c.yaw_degrees() > yaw, "keeps turning the same way");
    let mut n = 0;
    while c.is_animating() {
        c.tick(0.016);
        n += 1;
        assert!(n < 1000);
    }
}

#[test]
fn release_after_a_pause_has_no_inertia() {
    let mut c = cam();
    c.begin_drag();
    for i in 0..6 {
        c.orbit_drag_at(-20.0, 0.0, VP.0, VP.1, i as f64 * 0.016);
    }
    c.release(2.0);
    assert!(!c.is_animating());
}

#[test]
fn a_new_fit_replaces_the_view_and_the_default_is_usable() {
    let mut c = OrbitCamera::default();
    assert!(c.view_matrix().iter().all(|v| v.is_finite()));
    c.fit(&bounds([0.0; 3], [10.0, 10.0, 10.0]), UpAxis::Z, 1.0);
    assert_eq!(c.target(), [5.0, 5.0, 5.0]);
    assert!(c.distance() > 8.0);
}

fn all_finite(c: &OrbitCamera) -> bool {
    let (near, far) = c.near_far();
    near.is_finite()
        && far.is_finite()
        && near > 0.0
        && far > near
        && c.eye_position().iter().all(|v| v.is_finite())
        && c.target().iter().all(|v| v.is_finite())
        && [DepthRange::MinusOneToOne, DepthRange::ZeroToOne]
            .iter()
            .all(|&d| {
                c.view_matrix().iter().all(|v| v.is_finite())
                    && c.projection_matrix(1.5, d).iter().all(|v| v.is_finite())
            })
}

#[test]
fn extreme_models_never_give_nan() {
    let max = f32::MAX;
    for b in [
        bounds([-max, -max, -max], [max, max, max]),
        bounds([max / 2.0; 3], [max; 3]),
        bounds([0.0; 3], [1e-30; 3]),
        bounds([5.0; 3], [5.0; 3]),
        bounds([1e-20; 3], [2e-20; 3]),
        bounds([f32::NAN; 3], [f32::NAN; 3]),
        bounds([f32::NEG_INFINITY; 3], [f32::INFINITY; 3]),
        Bounds::default(),
    ] {
        for up in [UpAxis::Y, UpAxis::Z] {
            let mut c = OrbitCamera::new(&b, up, VP.0 / VP.1);
            assert!(all_finite(&c), "{b:?}");
            c.orbit_drag(30.0, -20.0, VP.0, VP.1);
            c.pan_drag(10.0, 10.0, VP);
            c.zoom_at(3.0, (100.0, 100.0), VP);
            c.zoom_at(-50.0, (0.0, 0.0), VP);
            assert!(all_finite(&c), "{b:?}");
        }
    }
}

#[test]
fn a_very_small_model_is_framed_at_its_own_size() {
    let small = bounds([-1e-10; 3], [1e-10; 3]);
    let c = OrbitCamera::new(&small, UpAxis::Y, 1.0);
    let r = f64::from(small.radius());
    assert!(
        c.distance() > r && c.distance() < 10.0 * r,
        "{}",
        c.distance()
    );
    let (near, far) = c.near_far();
    assert!(far < 1e-8 && near < far);
}

#[test]
fn bad_input_numbers_change_nothing() {
    let mut c = cam();
    let before = (c.yaw_degrees(), c.pitch_degrees(), c.distance(), c.target());
    c.orbit_drag(f64::NAN, f64::INFINITY, VP.0, VP.1);
    c.orbit_drag(5.0, 5.0, f64::NAN, VP.1);
    c.pan_drag(f64::NAN, 1.0, VP);
    c.pan_drag(1.0, 1.0, (VP.0, f64::NAN));
    c.zoom_at(f64::NAN, (1.0, 1.0), VP);
    c.zoom_at(1.0, (f64::NAN, 1.0), VP);
    c.key_orbit(f64::NAN, f64::INFINITY);
    c.orbit_drag_at(1.0, 1.0, VP.0, VP.1, f64::NAN);
    c.release(f64::NAN);
    assert!(!c.tick(f64::NAN));
    assert!(all_finite(&c));
    let after = (c.yaw_degrees(), c.pitch_degrees(), c.distance(), c.target());
    assert!(after.0.is_finite() && after.1.is_finite() && after.2.is_finite());
    assert_eq!((before.2, before.3), (after.2, after.3));
    let proj = c.projection_matrix(f64::NAN, DepthRange::MinusOneToOne);
    assert!(proj.iter().all(|v| v.is_finite()));
}
