use super::*;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn looking_straight_ahead_shows_the_axes_as_they_are() {
    let z = project(0.0, 0.0, 0.0, [0.0, 0.0, 1.0]);
    assert!(close(z.x, 0.0) && close(z.y, 0.0) && close(z.z, -1.0));
    let x = project(0.0, 0.0, 0.0, [1.0, 0.0, 0.0]);
    assert!(close(x.x, 1.0) && close(x.z, 0.0));
}

#[test]
fn turning_right_points_the_right_hand_axis_away_and_moves_the_front_to_the_left() {
    let x = project(90.0, 0.0, 0.0, [1.0, 0.0, 0.0]);
    assert!(close(x.z, -1.0), "{x:?}");
    let z = project(90.0, 0.0, 0.0, [0.0, 0.0, 1.0]);
    assert!(close(z.x, -1.0), "{z:?}");
}

#[test]
fn looking_up_points_the_up_axis_away_from_the_viewer() {
    let up = project(0.0, 90.0, 0.0, [0.0, 1.0, 0.0]);
    assert!(close(up.z, -1.0) && close(up.y, 0.0), "{up:?}");
}

/// The nearest point of the horizon: the middle of the half that the apps draw solid.
fn nearest_of_the_horizon(pitch: f64) -> Seen {
    horizon(0.0, pitch, 0.0)
        .into_iter()
        .max_by(|a, b| a.z.total_cmp(&b.z))
        .unwrap()
}

#[test]
fn looking_up_shows_the_sphere_from_below_and_looking_down_from_above() {
    let up = nearest_of_the_horizon(35.0);
    assert!(up.z > 0.0 && up.y > 0.5, "{up:?}");
    let down = nearest_of_the_horizon(-35.0);
    assert!(down.z > 0.0 && down.y < -0.5, "{down:?}");
}

#[test]
fn roll_turns_the_picture_plane() {
    let x = project(0.0, 0.0, 90.0, [1.0, 0.0, 0.0]);
    assert!(close(x.x, 0.0) && close(x.y, 1.0), "{x:?}");
}

#[test]
fn the_rings_are_closed_and_the_arms_come_farthest_first() {
    for ring in [horizon(30.0, 10.0, 5.0), meridian(30.0, 10.0, 5.0)] {
        assert_eq!(ring.len(), RING_SEGMENTS + 1);
        let (first, last) = (ring[0], ring[RING_SEGMENTS]);
        assert!(close(first.x, last.x) && close(first.y, last.y) && close(first.z, last.z));
    }
    let arms = arms(20.0, 35.0, 0.0);
    assert_eq!(arms.len(), 6);
    assert!(arms.windows(2).all(|w| w[0].end.z <= w[1].end.z));
    assert_eq!(arms.iter().filter(|a| a.positive).count(), 3);
}
