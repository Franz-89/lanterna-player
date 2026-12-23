use super::*;
use crate::model3d::scene::Bounds;

fn point(x: f32, y: f32, z: f32) -> Point {
    Point::new([x, y, z], [255; 4], None)
}

#[test]
fn a_normal_is_packed_as_signed_bytes_with_a_flag() {
    let p = Point::new([0.0; 3], [1, 2, 3, 4], Some([0.0, 3.0, 0.0]));
    assert_eq!(p.normal, [0, 127, 0, 127]);
    assert!(p.has_normal());
    let q = p.unit_normal();
    assert!((q[1] - 1.0).abs() < 1e-6);
    for bad in [[0.0; 3], [f32::NAN, 0.0, 1.0], [f32::INFINITY, 0.0, 0.0]] {
        assert!(
            !Point::new([0.0; 3], [0; 4], Some(bad)).has_normal(),
            "{bad:?}"
        );
    }
}

#[test]
fn bounds_cover_the_finite_points() {
    let b = Bounds::from_points(&[
        point(-1.0, 2.0, 3.0),
        point(f32::NAN, 9.0, 9.0),
        point(4.0, 0.0, 1.0),
    ]);
    assert_eq!((b.min, b.max), ([-1.0, 0.0, 1.0], [4.0, 2.0, 3.0]));
    assert_eq!(Bounds::from_points(&[]), Bounds::default());
}

/// Points on a grid in a slab, in scan order.
fn grid(n: usize) -> Vec<Point> {
    (0..n)
        .map(|i| point((i % 1000) as f32, (i / 1000) as f32, 0.0))
        .collect()
}

#[test]
fn the_even_order_is_a_permutation_and_any_prefix_covers_the_cloud() {
    let n = SPREAD_ABOVE + 12_345;
    let scan = grid(n);
    let spread = spread(scan.clone());
    assert_eq!(spread.len(), n);
    let key = |p: &Point| (p.position[0] as u32, p.position[1] as u32);
    let mut a: Vec<_> = scan.iter().map(key).collect();
    let mut b: Vec<_> = spread.iter().map(key).collect();
    a.sort_unstable();
    b.sort_unstable();
    assert_eq!(a, b, "no point lost or doubled");
    // The first tenth of the scan is the bottom tenth of the rows; the first tenth of the spread
    // order reaches every tenth of the rows.
    let rows = n / 1000;
    let mut seen = [0usize; 10];
    for p in &spread[..n / 10] {
        seen[(p.position[1] as usize * 10 / rows).min(9)] += 1;
    }
    assert!(seen.iter().all(|&c| c > n / 10 / 20), "{seen:?}");
    assert_eq!(spread[..], super::spread(scan.clone())[..], "deterministic");
}

#[test]
fn a_small_cloud_keeps_its_order() {
    let cloud = grid(5000);
    assert_eq!(spread(cloud.clone()), cloud);
}

#[test]
fn the_size_follows_the_density_not_the_outliers() {
    // A flat 100 x 100 sheet with a spacing of 0.5, and two stray points far away.
    let mut cloud: Vec<Point> = (0..200 * 200)
        .map(|i| point((i % 200) as f32 * 0.5, (i / 200) as f32 * 0.5, 0.0))
        .collect();
    let bounds = Bounds::from_points(&cloud);
    let clean = size::point_size(&cloud, &bounds);
    cloud.push(point(1.0e5, 1.0e5, 1.0e5));
    cloud.push(point(-1.0e5, 3.0, 9.0));
    let bounds = Bounds::from_points(&cloud);
    let dirty = size::point_size(&cloud, &bounds);
    // About two spacings.
    assert!((0.5..=2.5).contains(&clean), "{clean}");
    assert!((dirty / clean - 1.0).abs() < 0.35, "{clean} {dirty}");
    // Twice as dense, a point half as wide.
    let dense: Vec<Point> = (0..400 * 400)
        .map(|i| point((i % 400) as f32 * 0.25, (i / 400) as f32 * 0.25, 0.0))
        .collect();
    let denser = size::point_size(&dense, &Bounds::from_points(&dense));
    assert!((denser / clean - 0.5).abs() < 0.12, "{clean} {denser}");
}

#[test]
fn degenerate_clouds_still_get_a_size() {
    for cloud in [
        vec![point(1.0, 1.0, 1.0)],
        vec![point(2.0, 2.0, 2.0); 100],
        grid(7),
    ] {
        let size = size::point_size(&cloud, &Bounds::from_points(&cloud));
        assert!(size.is_finite() && size > 0.0, "{size}");
    }
}

#[test]
fn a_partial_draw_grows_the_points() {
    assert_eq!(drawn(1000, true), (1000, 1.0));
    assert_eq!(drawn(1000, false), (1000, 1.0));
    let total = 12 * MOVING_BUDGET;
    assert_eq!(drawn(total, false), (total, 1.0));
    let (count, grow) = drawn(total, true);
    assert_eq!(count, MOVING_BUDGET);
    assert!((grow - 12f32.sqrt()).abs() < 1e-4);
    assert_eq!(drawn(0, true), (0, 1.0));
}
