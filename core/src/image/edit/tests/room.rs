use super::common::random;
use crate::image::edit::{
    Adjustments, Area, Crop, Geometry, Ratio, Room, Shape, crop_inside, fit_shape, largest_crop,
};

const SIZES: [(u32, u32); 6] = [
    (4000, 3000),
    (3000, 4000),
    (1000, 1000),
    (6000, 50),
    (50, 6000),
    (12_000, 9000),
];

fn assert_covered(crop: Crop, angle: f32, (w, h): (u32, u32)) {
    let a = Adjustments {
        straighten: angle,
        crop,
        ..Adjustments::default()
    };
    // An edited picture has one pixel at least, more than a crop thinner than that covers.
    if crop.width * w as f32 <= 1.0 || crop.height * h as f32 <= 1.0 {
        return;
    }
    let g = Geometry::new(&a, w, h);
    let (ow, oh) = g.size();
    for (x, y) in [(0, 0), (ow - 1, 0), (0, oh - 1), (ow - 1, oh - 1)] {
        let p = g.source_position(x, y);
        assert!(g.contains(p), "{w}x{h} at {angle}, {crop:?}: {p:?}");
    }
}

/// A random crop, near an edge as often as not.
fn any_crop(next: &mut impl FnMut() -> u32) -> Crop {
    let mut unit = || (next() % 1001) as f32 / 1000.0;
    Crop {
        width: unit().max(0.01),
        height: unit().max(0.01),
        x: unit(),
        y: unit(),
    }
    .clamped()
}

#[test]
fn no_crop_shows_an_empty_corner() {
    let mut next = random(7);
    for size in SIZES {
        for step in -9..=9 {
            let angle = step as f32 * 5.0;
            for _ in 0..40 {
                let crop = any_crop(&mut next);
                let inside = crop_inside(crop, angle, size);
                assert_covered(inside, angle, size);
                // The shape stays, down to the smallest crop there is.
                if inside.width.min(inside.height) > 0.001 {
                    let ratio = |c: Crop| f64::from(c.width) / f64::from(c.height);
                    assert!((ratio(inside) / ratio(crop) - 1.0).abs() < 1e-3);
                }
            }
        }
    }
}

#[test]
fn a_crop_that_is_inside_stays_where_it_is() {
    let crop = Crop {
        x: 0.4,
        y: 0.45,
        width: 0.2,
        height: 0.1,
    };
    for angle in [0.0, 10.0, -45.0] {
        let inside = crop_inside(crop, angle, (4000, 3000));
        for (a, b) in [
            (crop.x, inside.x),
            (crop.y, inside.y),
            (crop.width, inside.width),
            (crop.height, inside.height),
        ] {
            assert!((a - b).abs() < 1e-5, "{angle}: {inside:?}");
        }
    }
    assert_eq!(crop_inside(Crop::FULL, 0.0, (4000, 3000)), Crop::FULL);
}

#[test]
fn a_crop_that_was_brought_inside_is_not_moved_again() {
    let mut next = random(11);
    for size in SIZES {
        for angle in [0.5, 30.0, -45.0] {
            let room = Room::new(angle, size).unwrap();
            for _ in 0..60 {
                let once = room.inside(&room.area(any_crop(&mut next)));
                // Also as the numbers of a crop, which are rounder.
                let twice = room.inside(&room.area(room.crop(&once)));
                assert!(
                    (once.left - twice.left).abs() < 0.1 && (once.top - twice.top).abs() < 0.1,
                    "{size:?} {angle}: {once:?} {twice:?}"
                );
            }
        }
    }
}

#[test]
fn a_rectangle_at_a_limit_still_goes_along_it() {
    let room = Room::new(0.0, (400, 300)).unwrap();
    let from = Area {
        left: 100.0,
        top: 0.0,
        right: 200.0,
        bottom: 100.0,
    };
    let to = Area {
        right: 300.0,
        ..from
    };
    assert_eq!(room.reach(&from, &to), to);
    let rounded = Area { top: -1e-9, ..from };
    assert!(room.reach(&rounded, &Area { top: -1e-9, ..to }).right > 299.9);
}

#[test]
fn a_crop_in_a_corner_moves_before_it_shrinks() {
    let corner = Crop {
        x: 0.0,
        y: 0.0,
        width: 0.3,
        height: 0.3,
    };
    let inside = crop_inside(corner, 20.0, (4000, 3000));
    assert!((inside.width - 0.3).abs() < 1e-5 && (inside.height - 0.3).abs() < 1e-5);
    assert!(inside.x > 0.0 || inside.y > 0.0);
}

#[test]
fn the_whole_picture_becomes_its_largest_crop() {
    for size in SIZES {
        for angle in [3.0, -20.0, 45.0] {
            let (a, b) = (
                crop_inside(Crop::FULL, angle, size),
                largest_crop(angle, size.0, size.1),
            );
            assert!((a.width - b.width).abs() < 0.002, "{size:?} {angle}");
            assert!((a.x - b.x).abs() < 0.002);
        }
    }
    let wide = Shape {
        ratio: Ratio::SixteenNine,
        portrait: false,
    };
    let shaped = fit_shape(Crop::FULL, (4000, 3000), wide);
    assert_covered(crop_inside(shaped, 45.0, (4000, 3000)), 45.0, (4000, 3000));
}

#[test]
fn a_way_out_stops_at_the_limit() {
    let mut next = random(3);
    for size in SIZES {
        for angle in [0.0, 12.0, -45.0] {
            let room = Room::new(angle, size).unwrap();
            for _ in 0..60 {
                let from = room.inside(&room.area(any_crop(&mut next)));
                let mut far = || f64::from(next() % 20_000) - 10_000.0;
                let (left, top) = (far(), far());
                let to = Area {
                    left,
                    top,
                    right: left + far().abs() + 1.0,
                    bottom: top + far().abs() + 1.0,
                };
                assert_covered(room.crop(&room.reach(&from, &to)), angle, size);
                let near = room.reach(&from, &from);
                assert!((near.left - from.left).abs() < 1e-9);
            }
        }
    }
}

#[test]
fn numbers_that_are_none_and_pictures_without_a_size_do_no_harm() {
    assert!(Room::new(10.0, (0, 5)).is_none() && Room::new(10.0, (5, 0)).is_none());
    assert_eq!(crop_inside(Crop::FULL, f32::NAN, (400, 300)), Crop::FULL);
    let nothing = Crop {
        x: f32::NAN,
        y: f32::NAN,
        width: f32::NAN,
        height: f32::NAN,
    };
    assert_eq!(crop_inside(nothing, 0.0, (400, 300)), Crop::FULL);
    assert_eq!(crop_inside(nothing, 5.0, (0, 0)), Crop::FULL);
    for size in [(1, 1), (1, 900), (2, 1)] {
        let c = crop_inside(Crop::FULL, 45.0, size);
        assert!(c.width > 0.0 && c.height > 0.0 && c.x >= 0.0 && c.y >= 0.0);
    }
}
