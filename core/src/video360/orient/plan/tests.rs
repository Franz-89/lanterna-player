use super::*;

const D: f32 = 56.0;

fn colour_lines(shapes: &[Shape], want: Ink) -> Vec<(f32, f32)> {
    shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Line {
                ink, width, alpha, ..
            } if *ink == want => Some((*width, *alpha)),
            _ => None,
        })
        .collect()
}

#[test]
fn the_plan_starts_with_the_glow_and_ends_with_the_centre_dot() {
    let shapes = plan(0.0, 0.0, 0.0, D, false);
    assert_eq!(
        shapes[0],
        Shape::Glow {
            c: (D / 2.0 * 0.78, D / 2.0 * 0.74),
            r: D / 2.0 * 1.15,
            alpha: 0.10
        }
    );
    assert_eq!(
        shapes.last(),
        Some(&Shape::Disc {
            c: (D / 2.0, D / 2.0),
            r: 1.5,
            ink: Ink::Text,
            alpha: 1.0
        })
    );
}

#[test]
fn the_hover_disc_comes_first_and_only_when_hot() {
    let cold = plan(0.0, 0.0, 0.0, D, false);
    let hot = plan(0.0, 0.0, 0.0, D, true);
    assert_eq!(hot.len(), cold.len() + 1);
    assert_eq!(
        hot[0],
        Shape::Disc {
            c: (D / 2.0, D / 2.0),
            r: D / 2.0 - 1.5,
            ink: Ink::HoverBg,
            alpha: 1.0
        }
    );
    assert_eq!(hot[1..], cold[..]);
}

#[test]
fn the_silhouette_is_one_closed_ring_of_faint_segments() {
    let shapes = plan(0.0, 0.0, 0.0, D, false);
    let rim: Vec<&Shape> = shapes[1..=RING_SEGMENTS].iter().collect();
    assert!(rim.iter().all(|s| matches!(
        s,
        Shape::Line { width, ink: Ink::White, alpha, .. } if *width == 1.0 && *alpha == 0.20
    )));
    let (Shape::Line { a, .. }, Shape::Line { b, .. }) = (rim[0], rim[RING_SEGMENTS - 1]) else {
        panic!("not lines");
    };
    assert!((a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3);
}

#[test]
fn the_far_half_of_a_circle_is_dashed_and_the_near_half_solid() {
    let shapes = plan(0.0, 35.0, 0.0, D, false);
    let white = colour_lines(&shapes, Ink::White);
    let count = |width: f32, alpha: f32| {
        white
            .iter()
            .filter(|(w, a)| *w == width && *a == alpha)
            .count()
    };
    // The horizon has 72 segments, about half of them on each side; the far side draws every second.
    let (far, near) = (count(1.0, 0.30), count(1.2, 0.48));
    assert!((34..=38).contains(&near), "{near}");
    assert!((16..=20).contains(&far), "{far}");
}

#[test]
fn the_axes_are_drawn_the_farthest_first() {
    let shapes = plan(20.0, 35.0, 0.0, D, false);
    // The alpha of an axis grows with its nearness; a stub carries 0.34 of it.
    let depth: Vec<f32> = shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Line {
                width, alpha, ink, ..
            } if *ink != Ink::White => Some(if *width == 1.2 { alpha / 0.34 } else { *alpha }),
            _ => None,
        })
        .collect();
    assert_eq!(depth.len(), 6);
    assert!(depth.windows(2).all(|w| w[0] <= w[1] + 1e-6), "{depth:?}");
    // One line, one dot at its tip, and one stub for each of the three axes.
    for ink in [Ink::Red, Ink::Green, Ink::Blue] {
        let lines = colour_lines(&shapes, ink);
        assert_eq!(lines.len(), 2, "{ink:?}");
        let dots = shapes
            .iter()
            .filter(|s| matches!(s, Shape::Disc { ink: i, .. } if *i == ink))
            .count();
        assert_eq!(dots, 1, "{ink:?}");
    }
}

#[test]
fn a_negative_half_is_a_short_faint_stub() {
    let shapes = plan(0.0, 0.0, 0.0, D, false);
    let mid = D / 2.0;
    let stubs: Vec<(&(f32, f32), f32)> = shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Line {
                b, width, alpha, ..
            } if *width == 1.2 && *alpha < 0.4 => Some((b, *alpha)),
            _ => None,
        })
        .collect();
    assert_eq!(stubs.len(), 3);
    // The stub of the left half points 0.34 of the radius to the left.
    let radius = mid * 0.70;
    assert!(
        stubs
            .iter()
            .any(|(b, _)| ((mid - b.0) - 0.34 * radius).abs() < 1e-3 && (b.1 - mid).abs() < 1e-3)
    );
}

#[test]
fn looking_straight_ahead_puts_the_blue_tip_in_the_middle_and_far() {
    let shapes = plan(0.0, 0.0, 0.0, D, false);
    let mid = D / 2.0;
    let tip = shapes
        .iter()
        .find_map(|s| match s {
            Shape::Disc {
                c,
                ink: Ink::Blue,
                r,
                ..
            } => Some((*c, *r)),
            _ => None,
        })
        .expect("the front tip");
    assert!(
        (tip.0.0 - mid).abs() < 1e-3 && (tip.0.1 - mid).abs() < 1e-3,
        "{tip:?}"
    );
    // The front of the video points away from the viewer, so its tip is on the far half: the smallest dot.
    assert!(tip.1 < 2.5, "{tip:?}");
}

#[test]
fn the_front_letter_stays_inside_the_glass() {
    for (yaw, pitch) in [(0.0, 0.0), (90.0, 10.0), (180.0, 80.0), (-45.0, -60.0)] {
        let shapes = plan(yaw, pitch, 0.0, D, false);
        let letters: Vec<&Shape> = shapes
            .iter()
            .filter(|s| matches!(s, Shape::Letter { .. }))
            .collect();
        assert_eq!(letters.len(), 1, "{yaw} {pitch}");
        let Shape::Letter { c, ink, alpha } = letters[0] else {
            unreachable!()
        };
        assert_eq!(*ink, Ink::Blue);
        assert!(*alpha >= 0.65);
        let mid = D / 2.0;
        let dist = (c.0 - mid).hypot(c.1 - mid);
        assert!(dist <= mid - 8.0 + 1e-3, "{yaw} {pitch}: {dist}");
    }
}

#[test]
fn the_letter_comes_after_every_axis_and_before_the_centre_dot() {
    let shapes = plan(10.0, 20.0, 0.0, D, false);
    let letter = shapes
        .iter()
        .position(|s| matches!(s, Shape::Letter { .. }))
        .unwrap();
    let last_line = shapes.iter().rposition(|s| matches!(s, Shape::Line { .. }));
    assert!(last_line.unwrap() < letter);
    assert_eq!(letter, shapes.len() - 2);
}

#[test]
fn only_the_fixed_inks_have_a_colour() {
    assert_eq!(Ink::Red.rgb(), Some([1.0, 0.40, 0.40]));
    assert_eq!(Ink::Green.rgb(), Some([0.42, 0.88, 0.48]));
    assert_eq!(Ink::Blue.rgb(), Some([0.42, 0.66, 1.0]));
    assert_eq!(Ink::White.rgb(), Some([1.0; 3]));
    assert_eq!(Ink::Text.rgb(), None);
    assert_eq!(Ink::HoverBg.rgb(), None);
}
