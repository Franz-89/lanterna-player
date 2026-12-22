use super::*;

fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

#[test]
fn inverse_round_trips() {
    let view = look_at(
        Vec3::new(3.0, 2.0, 5.0),
        Vec3::new(0.5, 0.0, -1.0),
        Vec3::new(0.0, 1.0, 0.0),
    );
    let proj = perspective(0.8, 1.5, 0.1, 50.0, DepthRange::MinusOneToOne);
    let m = multiply(&proj, &view);
    let inv = inverse(&m).unwrap();
    let id = multiply(&m, &inv);
    for (i, v) in id.iter().enumerate() {
        let want = if i % 5 == 0 { 1.0 } else { 0.0 };
        assert!(close(*v as f64, want, 1e-3), "entry {i} is {v}");
    }
}

#[test]
fn singular_matrix_has_no_inverse() {
    assert!(inverse(&[0.0; 16]).is_none());
}

#[test]
fn look_at_puts_target_on_the_negative_z_axis() {
    let eye = Vec3::new(0.0, 0.0, 10.0);
    let v = look_at(eye, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
    let p = transform_point(&v, Vec3::ZERO).unwrap();
    assert!(close(p.x, 0.0, 1e-6) && close(p.y, 0.0, 1e-6) && close(p.z, -10.0, 1e-5));
    let right = transform_point(&v, Vec3::new(1.0, 0.0, 0.0)).unwrap();
    assert!(right.x > 0.0);
}

#[test]
fn perspective_maps_near_and_far_to_the_depth_range() {
    for (depth, near_z) in [
        (DepthRange::MinusOneToOne, -1.0),
        (DepthRange::ZeroToOne, 0.0),
    ] {
        let p = perspective(1.0, 1.0, 0.5, 20.0, depth);
        let n = transform_point(&p, Vec3::new(0.0, 0.0, -0.5)).unwrap();
        let f = transform_point(&p, Vec3::new(0.0, 0.0, -20.0)).unwrap();
        assert!(close(n.z, near_z, 1e-5), "{depth:?} near {}", n.z);
        assert!(close(f.z, 1.0, 1e-5), "{depth:?} far {}", f.z);
    }
}

#[test]
fn multiply_applies_the_right_operand_first() {
    let mut t = IDENTITY;
    t[12] = 5.0;
    let mut s = IDENTITY;
    s[0] = 2.0;
    let p = transform_point(&multiply(&t, &s), Vec3::new(1.0, 0.0, 0.0)).unwrap();
    assert!(close(p.x, 7.0, 1e-6));
}

#[test]
fn normal_matrix_keeps_normals_perpendicular_under_scaling() {
    let mut m = IDENTITY;
    m[0] = 2.0;
    let n = normal_matrix(&m).unwrap();
    // A surface spanned by (1,1,0) and (0,0,1) has normal (1,-1,0); scaling x by 2 gives
    // tangent (2,1,0), so the transformed normal must be parallel to (1,-2,0).
    let nx = n[0] as f64 - n[3] as f64;
    let ny = n[1] as f64 - n[4] as f64;
    assert!(close(nx * 2.0 + ny * 1.0, 0.0, 1e-6));
    assert!(normal_matrix(&[0.0; 16]).is_none());
}
