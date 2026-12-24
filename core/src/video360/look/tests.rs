use super::*;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn dragging_a_quarter_of_the_width_turns_a_quarter_of_the_field_of_view() {
    let (dyaw, dpitch) = drag_to_angles(480.0, 0.0, 90.0, 1920.0, 1080.0);
    assert!(close(dyaw, -22.5), "{dyaw}");
    assert_eq!(dpitch, 0.0);
    let (dyaw, _) = drag_to_angles(-480.0, 0.0, 90.0, 1920.0, 1080.0);
    assert!(close(dyaw, 22.5), "scene follows the cursor");
}

#[test]
fn vertical_drag_uses_the_vertical_field_of_view() {
    let fov_v = vertical_fov(90.0, 1920.0, 1080.0);
    assert!((fov_v - 58.7).abs() < 0.1, "{fov_v}");
    let (_, dpitch) = drag_to_angles(0.0, 270.0, 90.0, 1920.0, 1080.0);
    assert!(close(dpitch, fov_v / 4.0));
    let (_, up) = drag_to_angles(0.0, -270.0, 90.0, 1920.0, 1080.0);
    assert!(close(up, -fov_v / 4.0));
    // zooming in shrinks the angle per pixel
    let (zoomed, _) = drag_to_angles(100.0, 0.0, 45.0, 1920.0, 1080.0);
    let (wide, _) = drag_to_angles(100.0, 0.0, 90.0, 1920.0, 1080.0);
    assert!(zoomed.abs() < wide.abs());
    assert_eq!(drag_to_angles(5.0, 5.0, 90.0, 0.0, 0.0), (0.0, 0.0));
}

#[test]
fn release_velocity_comes_from_the_last_moments() {
    // 2 degrees every 10 ms = 200 degrees per second to the right
    let samples: Vec<Sample> = (0..10)
        .map(|i| Sample {
            t: f64::from(i) * 0.01,
            dyaw: 2.0,
            dpitch: 0.0,
        })
        .collect();
    let v = Inertia::from_release(&samples, 0.095).expect("moving");
    assert!((v.vyaw - 200.0).abs() < 1.0, "{v:?}");
    assert!(v.vpitch.abs() < 1e-9);
    // a pause before the release leaves no inertia
    assert_eq!(Inertia::from_release(&samples, 0.5), None);
    // too little movement
    let slow = [
        Sample {
            t: 0.0,
            dyaw: 0.01,
            dpitch: 0.0,
        },
        Sample {
            t: 0.02,
            dyaw: 0.01,
            dpitch: 0.0,
        },
    ];
    assert_eq!(Inertia::from_release(&slow, 0.03), None);
    assert_eq!(Inertia::from_release(&[], 0.0), None);
    // one sample is not enough to tell a speed
    assert_eq!(Inertia::from_release(&samples[..1], 0.0), None);
}

#[test]
fn release_velocity_is_capped() {
    let fast: Vec<Sample> = (0..6)
        .map(|i| Sample {
            t: f64::from(i) * 0.01,
            dyaw: 50.0,
            dpitch: 0.0,
        })
        .collect();
    let v = Inertia::from_release(&fast, 0.05).unwrap();
    assert!(close(v.speed(), INERTIA_MAX));
}

#[test]
fn inertia_decays_exponentially_and_stops() {
    let mut v = Inertia {
        vyaw: 120.0,
        vpitch: 0.0,
    };
    let (d, _) = v.step(0.1);
    let k = (-0.1 / INERTIA_TAU).exp();
    assert!(close(v.vyaw, 120.0 * k), "{}", v.vyaw);
    assert!(close(d, 120.0 * INERTIA_TAU * (1.0 - k)));
    // total distance is v0 * tau however it is sliced into frames
    let (mut a, mut b) = (
        Inertia {
            vyaw: 120.0,
            vpitch: 60.0,
        },
        Inertia {
            vyaw: 120.0,
            vpitch: 60.0,
        },
    );
    let (mut ya, mut yb) = (0.0, 0.0);
    for _ in 0..200 {
        ya += a.step(0.016).0;
    }
    for _ in 0..100 {
        yb += b.step(0.032).0;
    }
    assert!((ya - yb).abs() < 0.01, "{ya} {yb}");
    assert!((ya - 120.0 * INERTIA_TAU).abs() < 0.1, "{ya}");
    let mut c = Inertia {
        vyaw: 300.0,
        vpitch: 0.0,
    };
    let mut steps = 0;
    while c.is_moving() {
        c.step(0.016);
        steps += 1;
        assert!(steps < 1000);
    }
    let secs = f64::from(steps) * 0.016;
    assert!(
        (secs - INERTIA_TAU * (300.0f64 / INERTIA_STOP).ln()).abs() < 0.05,
        "{secs}"
    );
}

#[test]
fn a_long_frame_does_not_overshoot() {
    let mut v = Inertia {
        vyaw: 100.0,
        vpitch: 0.0,
    };
    let (d, _) = v.step(5.0);
    assert!(d < 100.0 * INERTIA_TAU * 0.3 + 1.0, "{d}");
}

#[test]
fn view_interpolation_takes_the_short_way() {
    let from = ViewState {
        yaw: 170.0,
        pitch: 40.0,
        roll: 0.0,
        fov: 50.0,
    };
    let to = ViewState {
        yaw: -170.0,
        pitch: 0.0,
        roll: 0.0,
        fov: 90.0,
    };
    let mid = lerp_view(&from, &to, 0.5);
    assert!(close(mid.yaw.abs(), 180.0), "{}", mid.yaw);
    assert!(close(mid.pitch, 20.0) && close(mid.fov, 70.0));
    let end = lerp_view(&from, &to, 1.0);
    assert!(close(end.yaw, -170.0) && close(end.fov, 90.0));
    assert_eq!(lerp_view(&from, &to, 0.0).yaw, 170.0);
}

#[test]
fn heading_and_field_of_view_labels() {
    assert_eq!(heading_degrees(0.0), 0);
    assert_eq!(heading_degrees(90.0), 90);
    assert_eq!(heading_degrees(-90.0), 270);
    assert_eq!(heading_degrees(180.0), 180);
    assert_eq!(heading_degrees(359.7), 0);
    assert_eq!(fov_degrees(74.6), 75);
    assert_eq!(fov_degrees(500.0), 120);
    assert_eq!(fov_degrees(1.0), 25);
}

#[test]
fn a_drag_without_movement_changes_nothing() {
    let mut drag = LookDrag::begin((10.0, 10.0));
    assert_eq!(drag.moved((10.0, 10.0), 0.0, 90.0, 1920.0, 1080.0), None);
    assert_eq!(drag.release(0.01), None);
}

#[test]
fn a_drag_follows_the_pointer_and_coasts_on_a_fast_release() {
    let mut drag = LookDrag::begin((0.0, 0.0));
    let mut turned = 0.0;
    for i in 1..=10 {
        let (dyaw, _) = drag
            .moved(
                ((i * 20) as f64, 0.0),
                i as f64 * 0.01,
                90.0,
                1920.0,
                1080.0,
            )
            .unwrap();
        turned += dyaw;
    }
    assert!(close(turned, -10.0 * 20.0 * 90.0 / 1920.0), "{turned}");
    let v = drag.release(0.105).expect("coasts");
    assert!(v.vyaw < 0.0 && v.is_moving());
    // A pointer that rested before the release leaves no inertia.
    assert_eq!(drag.release(0.5), None);
}

#[test]
fn old_samples_leave_the_drag() {
    let mut drag = LookDrag::begin((0.0, 0.0));
    drag.moved((5.0, 0.0), 0.0, 90.0, 1920.0, 1080.0);
    drag.moved((10.0, 0.0), SAMPLE_KEEP + 0.1, 90.0, 1920.0, 1080.0);
    assert_eq!(drag.samples.len(), 1);
}
