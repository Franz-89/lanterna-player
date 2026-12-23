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

/// The largest gap between the blocks of 64 scan positions that the first `prefix` points of the
/// spread order come from, in multiples of the ideal gap (the blocks are dealt whole).
fn worst_gap(n: usize, prefix: usize) -> f64 {
    // Scan order is the point's number: it is stored in x and y.
    let scan = grid(n);
    let spread = spread(scan);
    let mut at: Vec<usize> = spread[..prefix]
        .iter()
        .map(|p| (p.position[1] as usize * 1000 + p.position[0] as usize) / 64)
        .collect();
    at.dedup();
    at.sort_unstable();
    at.dedup();
    let gap = at.windows(2).map(|w| w[1] - w[0]).max().unwrap_or(n);
    gap as f64 / (n.div_ceil(64) as f64 / at.len() as f64)
}

#[test]
fn the_even_order_is_a_permutation() {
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
    assert_eq!(spread[..], super::spread(scan)[..], "deterministic");
}

#[test]
fn any_prefix_of_the_even_order_has_no_big_gap() {
    for n in [1_048_576, 1_000_192, 1_300_000, 2_000_000, 3_000_017] {
        for fraction in [0.02, 0.1, 0.3, 0.77] {
            let prefix = (n as f64 * fraction) as usize;
            let worst = worst_gap(n, prefix);
            assert!(
                worst < 3.0,
                "n {n} prefix {prefix}: gap {worst:.1} times the ideal"
            );
        }
    }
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
    assert_eq!(drawn(1000, usize::MAX), (1000, 1.0));
    assert_eq!(drawn(1000, 5000), (1000, 1.0));
    let total = 12 * MOVING_BUDGET;
    assert_eq!(drawn(total, usize::MAX), (total, 1.0));
    let (count, grow) = drawn(total, MOVING_BUDGET);
    assert_eq!(count, MOVING_BUDGET);
    assert!((grow - 12f32.sqrt()).abs() < 1e-4);
    assert_eq!(drawn(0, 10), (0, 1.0));
}

#[test]
fn a_stray_point_at_the_end_of_the_range_does_not_break_the_size() {
    let mut cloud: Vec<Point> = (0..400 * 400)
        .map(|i| point((i % 400) as f32, (i / 400) as f32, 0.0))
        .collect();
    cloud.push(point(f32::MAX, f32::MIN, f32::MAX));
    cloud.push(point(-3.0e38, 3.0e38, 1.0e38));
    let size = size::point_size(&cloud, &Bounds::from_points(&cloud));
    assert!(size.is_finite() && size > 0.0, "{size}");
}

#[test]
fn copies_of_one_point_do_not_make_the_size_huge_or_slow() {
    // 95% of the points are one point; the rest is a sheet with a spacing of 1.
    let mut cloud: Vec<Point> = (0..95_000).map(|_| point(5.0, 5.0, 0.0)).collect();
    cloud.extend((0..5_000).map(|i| point((i % 71) as f32, (i / 71) as f32, 0.0)));
    let started = std::time::Instant::now();
    let size = size::point_size(&cloud, &Bounds::from_points(&cloud));
    assert!(
        started.elapsed().as_millis() < 100,
        "{:?}",
        started.elapsed()
    );
    assert!(size > 0.0 && size < 3.0, "{size}");
}

#[test]
fn too_many_points_are_refused() {
    use crate::model3d::{ModelError, ModelFormat};
    let build = PointsBuild {
        points: vec![point(0.0, 0.0, 0.0); MAX_POINTS + 1],
        colors: false,
    };
    let mut scene = crate::model3d::testing::empty_scene(ModelFormat::Ply);
    assert!(matches!(
        build.attach(&mut scene, false),
        Err(ModelError::Malformed(_))
    ));
}

fn attached(points: Vec<Point>, colors: bool) -> Scene {
    use crate::model3d::ModelFormat;
    let mut scene = crate::model3d::testing::empty_scene(ModelFormat::Ply);
    PointsBuild { points, colors }
        .attach(&mut scene, false)
        .unwrap();
    scene
}

fn tower(color: [u8; 4], normal: Option<[f32; 3]>) -> Vec<Point> {
    (0..1000)
        .map(|i| Point::new([0.0, i as f32, 0.0], color, normal))
        .collect()
}

#[test]
fn one_colour_and_no_normals_gets_the_ramp_times_that_colour() {
    let scene = attached(tower([200, 100, 50, 255], None), true);
    assert!(!scene.cloud.colors, "the ramp is not a Colour layer");
    let (low, high) = (&scene.points[0], &scene.points[999]);
    assert!(low.color[0] < high.color[0] && low.color[2] < high.color[2]);
    // The ratios of the colour stay.
    assert!(high.color[0] > high.color[1] && high.color[1] > high.color[2]);
    // White gives the grey of a bare cloud.
    let white = attached(tower([255; 4], None), true);
    let bare = attached(tower([255; 4], None), false);
    assert_eq!(white.points[0].color, bare.points[0].color);
    assert!(bare.points[999].color[0] > bare.points[0].color[0]);
    // Colours within a few steps are one colour.
    let mut near = tower([250, 250, 250, 255], None);
    near[3].color = [255, 254, 253, 255];
    assert!(!attached(near, true).cloud.colors);
}

#[test]
fn real_colours_and_normals_keep_their_look() {
    let varied: Vec<Point> = (0..1000)
        .map(|i| Point::new([0.0, i as f32, 0.0], [(i % 256) as u8, 0, 0, 255], None))
        .collect();
    let scene = attached(varied, true);
    assert!(scene.cloud.colors);
    assert_eq!(scene.points[5].color, [5, 0, 0, 255]);
    // One colour with normals is lit, not ramped; the Colour layer stays.
    let lit = attached(tower([10, 20, 30, 255], Some([0.0, 0.0, 1.0])), true);
    assert!(lit.cloud.colors);
    assert_eq!(lit.points[7].color, [10, 20, 30, 255]);
}

#[test]
fn normals_come_from_the_data_not_the_header() {
    // Every normal had no length: the points have none, so the cloud is ramped.
    let zero = attached(tower([255; 4], Some([0.0; 3])), false);
    assert!(!zero.points[0].has_normal());
    assert!(zero.points[999].color[0] > zero.points[0].color[0]);
}

#[test]
fn the_ramp_runs_from_the_bottom_to_the_top_along_the_up_axis() {
    let scene = attached(tower([255; 4], None), false);
    let r = scene.cloud.ramp;
    let t = |p: &Point| (0..3).map(|k| p.position[k] * r[k]).sum::<f32>() + r[3];
    assert!((t(&scene.points[0])).abs() < 1e-5);
    assert!((t(&scene.points[999]) - 1.0).abs() < 1e-5);
    assert!((ramp_level(0.0) - 110.0 / 255.0).abs() < 1e-6);
}
