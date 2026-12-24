use super::common::*;
use crate::image::edit::{Adjustments, Crop, Geometry};

/// Two sets of adjustments show the same source point at the places `same` maps onto each other.
fn assert_same(
    a: &Adjustments,
    b: &Adjustments,
    same: impl Fn(u32, u32, (u32, u32)) -> (u32, u32),
) {
    let (ga, gb) = (Geometry::new(a, 400, 300), Geometry::new(b, 400, 300));
    let size = ga.size();
    for (x, y) in [(0, 0), (size.0 - 1, 0), (3, size.1 - 1), (17, 9)] {
        let (bx, by) = same(x, y, size);
        let (p, q) = (ga.source_position(x, y), gb.source_position(bx, by));
        assert!(
            (p.0 - q.0).abs() < 1e-3 && (p.1 - q.1).abs() < 1e-3,
            "{a:?} -> {b:?}: {p:?} {q:?}"
        );
    }
}

/// Every order of turns and mirror, with a crop off the middle and an angle.
fn all() -> Vec<Adjustments> {
    let mut out = Vec::new();
    for turns in 0..4 {
        for mirror in [false, true] {
            for straighten in [0.0, 7.0] {
                out.push(Adjustments {
                    turns,
                    mirror,
                    straighten,
                    ..cropped(0.25, 0.5, 0.5, 0.25)
                });
            }
        }
    }
    out
}

#[test]
fn a_turn_turns_what_is_on_screen() {
    for a in all() {
        let clockwise = a.turned(true);
        assert_same(&a, &clockwise, |x, y, (_, h)| (h - 1 - y, x));
        assert_same(&a, &a.turned(false), |x, y, (w, _)| (y, w - 1 - x));
        assert_eq!(clockwise.turned(false), a);
        let (w, h) = a.turned_size(400, 300);
        assert_eq!(clockwise.turned_size(400, 300), (h, w));
    }
}

#[test]
fn a_mirror_mirrors_what_is_on_screen() {
    for a in all() {
        assert_same(&a, &a.mirrored(), |x, y, (w, _)| (w - 1 - x, y));
        assert_eq!(a.mirrored().mirrored(), a);
    }
}

#[test]
fn the_whole_picture_stays_whole() {
    let a = Adjustments::default();
    assert_eq!(a.turned(true).crop, Crop::FULL);
    assert_eq!(a.mirrored().crop, Crop::FULL);
    assert_eq!(a.turned(true).turned(true).turned(true).turned(true), a);
}
