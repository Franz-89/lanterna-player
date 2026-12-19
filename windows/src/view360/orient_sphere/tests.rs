use super::*;

fn view(yaw: f32, pitch: f32, roll: f32) -> OrientView {
    OrientView {
        yaw,
        pitch,
        roll,
        fov: 90.0,
    }
}

fn near(a: Seen, x: f32, y: f32, z: f32) {
    assert!(
        (a.x - x).abs() < 1e-5 && (a.y - y).abs() < 1e-5 && (a.z - z).abs() < 1e-5,
        "{a:?} != ({x}, {y}, {z})"
    );
}

#[test]
fn forward_view_puts_z_at_the_centre_ahead() {
    let v = view(0.0, 0.0, 0.0);
    near(project(&v, AXIS_X), 1.0, 0.0, 0.0);
    near(project(&v, AXIS_Y), 0.0, 1.0, 0.0);
    near(project(&v, AXIS_Z), 0.0, 0.0, 1.0);
}

#[test]
fn turning_right_swings_the_front_to_the_left() {
    near(project(&view(90.0, 0.0, 0.0), AXIS_Z), -1.0, 0.0, 0.0);
    near(project(&view(90.0, 0.0, 0.0), AXIS_X), 0.0, 0.0, 1.0);
    near(project(&view(180.0, 0.0, 0.0), AXIS_Z), 0.0, 0.0, -1.0);
    near(project(&view(180.0, 0.0, 0.0), AXIS_X), -1.0, 0.0, 0.0);
    near(project(&view(-90.0, 0.0, 0.0), AXIS_Z), 1.0, 0.0, 0.0);
}

#[test]
fn looking_up_tilts_the_up_axis_towards_the_centre() {
    near(project(&view(0.0, 90.0, 0.0), AXIS_Y), 0.0, 0.0, 1.0);
    near(project(&view(0.0, 90.0, 0.0), AXIS_Z), 0.0, -1.0, 0.0);
    near(project(&view(0.0, -90.0, 0.0), AXIS_Y), 0.0, 0.0, -1.0);
    near(project(&view(0.0, -90.0, 0.0), AXIS_Z), 0.0, 1.0, 0.0);
    let half = project(&view(0.0, 45.0, 0.0), AXIS_Y);
    assert!(half.y > 0.7 && half.z > 0.7);
}

#[test]
fn rolling_the_view_clockwise_turns_the_world_counter_clockwise() {
    // a view rolled clockwise (the shader's +roll) sees the world turn counter-clockwise: the right axis rises
    let s = project(&view(0.0, 0.0, 90.0), AXIS_X);
    near(s, 0.0, 1.0, 0.0);
}

#[test]
fn projection_keeps_lengths() {
    let v = view(37.0, -23.0, 11.0);
    for a in [AXIS_X, AXIS_Y, AXIS_Z] {
        let s = project(&v, a);
        assert!((s.x * s.x + s.y * s.y + s.z * s.z - 1.0).abs() < 1e-5);
    }
}

#[test]
fn far_ends_are_behind_near_ends() {
    let v = view(0.0, 0.0, 0.0);
    let front = project(&v, AXIS_Z);
    let back = project(&v, AXIS_Z.map(|x| -x));
    assert!(front.z > 0.0 && back.z < 0.0);
    // drawing order: far first
    let mut zs = [front.z, back.z, project(&v, AXIS_X).z];
    zs.sort_by(f32::total_cmp);
    assert_eq!(zs[0], back.z);
    assert_eq!(zs[2], front.z);
}

#[test]
fn widget_sits_top_right_and_is_hit_inside_only() {
    let r = rect_px(1000.0, 1.5);
    let d = theme::ORIENT_SIZE * 1.5;
    assert_eq!(r.w, d);
    assert_eq!(r.y, (theme::ORIENT_MARGIN * 1.5).round());
    assert_eq!(r.x, (1000.0 - d - theme::ORIENT_MARGIN * 1.5).round());
    assert!(hit(r, (r.x + d / 2.0) as i32, (r.y + d / 2.0) as i32));
    assert!(hit(r, r.x as i32, r.y as i32));
    assert!(!hit(r, r.x as i32 - 1, r.y as i32 + 5));
    assert!(!hit(r, (r.x + d) as i32 + 1, r.y as i32 + 5));
    assert!(!hit(r, (r.x + d / 2.0) as i32, (r.y + d) as i32 + 1));
}
