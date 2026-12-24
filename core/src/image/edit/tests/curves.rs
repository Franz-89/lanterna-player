use super::common::*;
use crate::image::edit::{Adjustments, CURVE_TABLE_SIZE, Chain, ColorSpace, Curve, MAX_POINTS};

fn table_of(master: Curve) -> Vec<f32> {
    let a = Adjustments {
        master,
        ..Adjustments::default()
    };
    let chain = Chain::new(&a, &ColorSpace::srgb(), (4, 4));
    chain
        .curve_table()
        .chunks(4)
        .map(|p| f32::from(p[0]) / 65_535.0)
        .collect()
}

#[test]
fn increasing_points_give_a_monotone_table_that_keeps_its_ends() {
    let mut next = random(21);
    for _ in 0..300 {
        let count = 2 + (next() % 7) as usize;
        let mut xs: Vec<f32> = (0..count)
            .map(|_| (next() & 1023) as f32 / 1023.0)
            .collect();
        let mut ys: Vec<f32> = (0..count)
            .map(|_| (next() & 1023) as f32 / 1023.0)
            .collect();
        xs.sort_by(f32::total_cmp);
        ys.sort_by(f32::total_cmp);
        let points: Vec<_> = xs.iter().copied().zip(ys.iter().copied()).collect();
        let curve = Curve::new(&points);
        let kept = curve.points.clone();
        let table = table_of(curve);
        assert_eq!(table.len(), CURVE_TABLE_SIZE);
        assert!(table.windows(2).all(|w| w[1] + 1e-4 >= w[0]), "{kept:?}");
        let (first, last) = (kept[0], kept[kept.len() - 1]);
        assert!(
            (table[0] - first.1).abs() < 1e-3,
            "starts at the first point"
        );
        assert!(
            (table[CURVE_TABLE_SIZE - 1] - last.1).abs() < 1e-3,
            "ends at the last"
        );
    }
}

#[test]
fn a_curve_never_overshoots_its_points() {
    // A bump and a plateau: no value outside the range of the points.
    let table = table_of(Curve::new(&[
        (0.0, 0.1),
        (0.3, 0.9),
        (0.5, 0.2),
        (0.8, 0.2),
        (1.0, 0.7),
    ]));
    assert!(
        table
            .iter()
            .all(|&v| (0.1 - 1e-3..=0.9 + 1e-3).contains(&v))
    );
}

#[test]
fn a_near_vertical_curve_stays_monotone_and_close_to_its_step() {
    let table = table_of(Curve::new(&[
        (0.0, 0.0),
        (0.5, 0.0),
        (0.504, 1.0),
        (1.0, 1.0),
    ]));
    assert!(table.windows(2).all(|w| w[1] + 1e-4 >= w[0]));
    assert!(table[400] < 0.01 && table[640] > 0.99);
    // The step falls in a few table entries: no wild values in between.
    let steep = table.iter().filter(|&&v| v > 0.01 && v < 0.99).count();
    assert!(steep <= 8, "{steep}");
}

#[test]
fn points_are_made_safe() {
    let c = Curve::new(&[
        (0.9, 0.9),
        (f32::NAN, 0.5),
        (0.1, 0.1),
        (0.1005, 0.2),
        (-3.0, 4.0),
    ]);
    assert!(c.points.windows(2).all(|w| w[1].0 - w[0].0 >= 0.002));
    assert!(
        c.points
            .iter()
            .all(|p| (0.0..=1.0).contains(&p.0) && (0.0..=1.0).contains(&p.1))
    );
    assert_eq!(Curve::new(&[(0.5, 0.5)]), Curve::default());
    let many: Vec<_> = (0..20).map(|i| (i as f32 / 19.0, 0.5)).collect();
    assert_eq!(Curve::new(&many).points.len(), MAX_POINTS);
}

#[test]
fn channel_curves_come_after_the_master() {
    let a = Adjustments {
        master: Curve::new(&[(0.0, 0.0), (0.5, 0.7), (1.0, 1.0)]),
        red: Curve::new(&[(0.0, 0.0), (0.7, 0.35), (1.0, 1.0)]),
        ..Adjustments::default()
    };
    let chain = Chain::new(&a, &ColorSpace::srgb(), (4, 4));
    let out = chain.apply([0.5; 3], [0.5, 0.5]);
    assert!((out[1] - 0.7).abs() < 2e-3);
    assert!((out[0] - 0.35).abs() < 2e-3);
}

#[test]
fn the_fast_power_matches_the_exact_one() {
    let mut next = random(5);
    let mut worst = 0.0f32;
    for _ in 0..200_000 {
        let x = ((next() & 0xfffff) as f32 + 1.0) / 1_048_576.0;
        let p = 0.1 + (next() & 1023) as f32 / 1023.0 * 9.9;
        worst = worst.max((super::super::power::power(x, p) - x.powf(p)).abs());
    }
    assert!(worst < 2e-5, "{worst}");
    assert!(super::super::power::power(0.0, 2.0) < 1e-20);
    assert!((super::super::power::power(1.0, 0.3) - 1.0).abs() < 1e-6);
}

#[test]
fn a_point_goes_between_the_ends_and_not_on_another() {
    let line = Curve::default();
    let (curve, at) = line.with_point(0.4, 0.7).unwrap();
    assert_eq!((at, curve.points[1]), (1, (0.4, 0.7)));
    assert_eq!(curve.clamped(), curve);
    for (x, y) in [
        (0.4, 0.1),
        (0.402, 0.1),
        (0.0, 0.5),
        (1.0, 0.5),
        (-0.5, 0.5),
        (1.5, 0.5),
        (f32::NAN, 0.5),
        (0.6, f32::NAN),
    ] {
        assert_eq!(curve.with_point(x, y), None, "{x} {y}");
    }
    let mut full = line;
    for i in 1..=6 {
        full = full.with_point(i as f32 / 7.0, 0.5).unwrap().0;
    }
    assert_eq!(full.points.len(), MAX_POINTS);
    assert_eq!(full.with_point(0.05, 0.5), None);
}

#[test]
fn a_moved_point_stays_between_its_neighbours_and_is_never_dropped() {
    let curve = Curve::new(&[(0.0, 0.0), (0.3, 0.3), (0.6, 0.6), (1.0, 1.0)]);
    for index in 0..4 {
        for x in [-1.0, 0.0, 0.3, 0.6, 1.0, 9.0] {
            let moved = curve.with_point_at(index, x, 2.0);
            assert_eq!(moved.clamped(), moved, "{index} to {x}");
            assert_eq!(moved.points.len(), 4);
            assert_eq!(moved.points[index].1, 1.0);
        }
    }
    assert_eq!(curve.with_point_at(1, f32::NAN, 0.5), curve);
    assert_eq!(curve.with_point_at(9, 0.5, 0.5), curve);
}

#[test]
fn only_a_point_between_the_ends_is_removed() {
    let curve = Curve::new(&[(0.1, 0.0), (0.3, 0.9), (1.0, 1.0)]);
    assert_eq!(curve.without_point(0), None);
    assert_eq!(curve.without_point(2), None);
    assert_eq!(curve.without_point(7), None);
    let without = curve.without_point(1).unwrap();
    assert_eq!(without.points, [(0.1, 0.0), (1.0, 1.0)]);
}

#[test]
fn a_drawn_curve_goes_through_its_ends() {
    let drawn = Curve::new(&[(0.0, 0.2), (0.5, 0.9), (1.0, 0.4)]).sampled(10);
    assert_eq!(drawn.len(), 11);
    assert_eq!((drawn[0], drawn[10]), ((0.0, 0.2), (1.0, 0.4)));
    assert!((drawn[5].1 - 0.9).abs() < 1e-5);
}
