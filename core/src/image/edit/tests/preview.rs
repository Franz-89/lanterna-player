//! The maps of the preview against [`Geometry`] and mpv's own turns, and the text of the shaders.

use super::super::preview::{
    Decoded, Frame, View, colour_hook, geometry_hook, hook_options, orientation_of_turn,
};
use super::super::*;

/// The picture fills the surface.
const ALL: View = View {
    picture: [0.0, 0.0, 600.0, 400.0],
    surface: (600.0, 400.0),
};
const SOURCE: (u32, u32) = (60, 40);

/// A decoded picture that is `SOURCE` once upright, as mpv turns it: a mirrored orientation loses its
/// mirror there.
fn decoded(orientation: u8) -> Decoded {
    let (w, h) = SOURCE;
    Decoded {
        size: if orientation >= 5 { (h, w) } else { (w, h) },
        orientation,
        turned: match orientation {
            2 | 3 => 2,
            5 | 6 => 1,
            7 | 8 => 3,
            _ => 0,
        },
        converted: false,
    }
}

fn frame<'a>(a: &'a Adjustments, space: &'a ColorSpace, decoded: Decoded) -> Frame<'a> {
    Frame {
        adjustments: a,
        space,
        source: SOURCE,
        decoded,
        base_turns: 0,
        whole: false,
        compare: false,
        alpha: false,
    }
}

fn value(numbers: &[(&'static str, f64)], name: &str) -> f64 {
    numbers
        .iter()
        .find(|(n, _)| *n == name)
        .unwrap_or_else(|| panic!("no {name}"))
        .1
}

fn mapped(numbers: &[(&'static str, f64)], map: &str, (x, y): (f64, f64)) -> (f64, f64) {
    let v = |n: &str| value(numbers, &format!("{map}{n}"));
    (
        v("a") * x + v("b") * y + v("c"),
        v("d") * x + v("e") * y + v("f"),
    )
}

/// The stored pixel an upright position (pixels) lies in, from the definition of the orientations.
fn stored(orientation: u8, (x, y): (f64, f64)) -> (f64, f64) {
    let (w, h) = (f64::from(SOURCE.0), f64::from(SOURCE.1));
    match orientation {
        2 => (w - x, y),
        3 => (w - x, h - y),
        4 => (x, h - y),
        5 => (y, x),
        6 => (y, w - x),
        7 => (h - y, w - x),
        8 => (h - y, x),
        _ => (x, y),
    }
}

fn shapes() -> Vec<Adjustments> {
    let crop = Crop {
        x: 0.25,
        y: 0.1,
        width: 0.5,
        height: 0.4,
    };
    let mut all = Vec::new();
    for turns in 0..4 {
        for (mirror, straighten, crop) in [
            (false, 0.0, Crop::FULL),
            (true, 0.0, Crop::FULL),
            (false, 0.0, crop),
            (true, 7.0, crop),
        ] {
            all.push(Adjustments {
                turns,
                mirror,
                straighten,
                crop,
                ..Adjustments::default()
            });
        }
    }
    all
}

/// A pixel of the screen, through mpv's turn and the hook, is the stored pixel the saved file has there.
#[test]
fn the_hook_and_the_turn_of_mpv_give_the_pixels_of_the_saved_file() {
    let space = ColorSpace::srgb();
    /// Zoomed in, a part of it outside.
    const VIEW: View = View {
        picture: [-130.0, 20.0, 900.0, 700.0],
        surface: (600.0, 400.0),
    };
    for orientation in 1..=8 {
        for a in shapes() {
            let decoded = decoded(orientation);
            let frame = frame(&a, &space, decoded);
            let numbers = frame.hook_numbers(&VIEW);
            let geometry = Geometry::new(&a, SOURCE.0, SOURCE.1);
            let (w, h) = geometry.size();
            let turn = (decoded.turned + frame.place().turns) % 4;
            for (px, py) in [(0, 0), (w - 1, 0), (w / 3, h - 1)] {
                let shown = (
                    (f64::from(px) + 0.5) / f64::from(w),
                    (f64::from(py) + 0.5) / f64::from(h),
                );
                let [left, top, across, down] = VIEW.picture;
                let (x, y) = (
                    (left + shown.0 * across) / VIEW.surface.0,
                    (top + shown.1 * down) / VIEW.surface.1,
                );
                // The picture before mpv's clockwise turn.
                let before = match turn {
                    1 => (y, 1.0 - x),
                    2 => (1.0 - x, 1.0 - y),
                    3 => (1.0 - y, x),
                    _ => (x, y),
                };
                let place = mapped(&numbers, "edit_view_", before);
                assert!((place.0 - shown.0).abs() < 1e-9 && (place.1 - shown.1).abs() < 1e-9);
                let got = mapped(&numbers, "edit_map_", before);
                let want = stored(orientation, geometry.source_position(px, py));
                let size = decoded.size;
                assert!(
                    (got.0 * f64::from(size.0) - want.0).abs() < 1e-6
                        && (got.1 * f64::from(size.1) - want.1).abs() < 1e-6,
                    "orientation {orientation} {a:?}: {got:?} {want:?}"
                );
            }
        }
    }
}

#[test]
fn a_turn_alone_needs_no_moved_pixels_and_a_mirrored_file_does() {
    let space = ColorSpace::srgb();
    for orientation in [1, 3, 6, 8] {
        for turns in 0..4 {
            let a = Adjustments {
                turns,
                ..Adjustments::default()
            };
            let place = frame(&a, &space, decoded(orientation)).place();
            assert_eq!((place.turns, place.moved), (u32::from(turns), false));
        }
    }
    let a = Adjustments::default();
    assert!(
        frame(&a, &space, decoded(2)).place().moved,
        "mpv leaves the mirror out, the saved file has it"
    );
}

#[test]
fn the_edited_picture_keeps_the_pixels_of_a_smaller_rendering() {
    let space = ColorSpace::srgb();
    let a = Adjustments {
        turns: 1,
        crop: Crop {
            x: 0.0,
            y: 0.0,
            width: 0.5,
            height: 1.0,
        },
        ..Adjustments::default()
    };
    let mut half = decoded(1);
    half.size = (30, 20);
    let mut frame = frame(&a, &space, half);
    assert_eq!(frame.size(), (20, 60));
    let view = |scale: f64| View {
        picture: [0.0, 0.0, 20.0 * scale, 60.0 * scale],
        surface: (100.0, 100.0),
    };
    let numbers = frame.hook_numbers(&view(1.0));
    assert_eq!(value(&numbers, "edit_exact"), 0.0);
    assert_eq!(value(&numbers, "edit_shrink"), 0.5);
    // The window before mpv's turn.
    frame.decoded = decoded(1);
    let numbers = frame.hook_numbers(&View {
        surface: (100.0, 80.0),
        ..view(1.0)
    });
    assert_eq!(value(&numbers, "edit_width"), 80.0);
    assert_eq!(value(&numbers, "edit_exact"), 1.0, "one to one");
    assert_eq!(value(&frame.hook_numbers(&view(2.0)), "edit_exact"), 0.0);
    assert_eq!(value(&frame.hook_numbers(&view(0.5)), "edit_shrink"), 2.0);
}

/// The output hook sees its picture with axes that run backwards after a turn; the position of the
/// vignette follows, also when only a part is on screen or the whole picture is shown to crop it.
#[test]
fn the_position_follows_the_turn_the_view_and_the_crop() {
    let space = ColorSpace::srgb();
    let position = |a: &Adjustments, whole: bool, view: View, at: (f64, f64)| {
        let mut f = frame(a, &space, decoded(1));
        f.whole = whole;
        let n = f.hook_numbers(&view);
        let v = |name: &str| value(&n, name);
        let shown = (
            v("edit_see_x") + v("edit_see_w") * at.0,
            v("edit_see_y") + v("edit_see_h") * at.1,
        );
        (
            v("edit_at_x") + v("edit_at_w") * shown.0,
            v("edit_at_y") + v("edit_at_h") * shown.1,
        )
    };
    // What the hook reads at the top left corner of the screen, for each turn.
    for (turns, corner) in [
        (0, (0.0, 0.0)),
        (1, (1.0, 0.0)),
        (2, (1.0, 1.0)),
        (3, (0.0, 1.0)),
    ] {
        let a = Adjustments {
            turns,
            ..Adjustments::default()
        };
        let (x, y) = position(&a, false, ALL, corner);
        assert!(x.abs() < 1e-9 && y.abs() < 1e-9, "{turns}: {x} {y}");
        let part = View {
            picture: [-50.0, -100.0, 200.0, 200.0],
            surface: (100.0, 50.0),
        };
        let (x, y) = position(&a, false, part, corner);
        assert!((x - 0.25).abs() < 1e-9 && (y - 0.5).abs() < 1e-9);
        // With the geometry hook the whole window is seen.
        let mirrored = Adjustments { mirror: true, ..a };
        let (x, y) = position(&mirrored, false, part, corner);
        assert!((x - 0.25).abs() < 1e-9 && (y - 0.5).abs() < 1e-9);
    }
    let a = Adjustments {
        crop: Crop {
            x: 0.5,
            y: 0.0,
            width: 0.5,
            height: 0.5,
        },
        ..Adjustments::default()
    };
    let (x, y) = position(&a, true, ALL, (0.75, 0.25));
    assert!(
        (x - 0.5).abs() < 1e-6 && (y - 0.5).abs() < 1e-6,
        "the middle of the crop is the middle of the vignette"
    );
}

#[test]
fn colours_are_left_alone_without_a_change_and_while_comparing() {
    let space = ColorSpace::display_p3();
    let on = |a: &Adjustments, compare: bool| {
        let mut f = frame(a, &space, decoded(1));
        f.compare = compare;
        value(&f.hook_numbers(&ALL), "edit_on")
    };
    let brighter = Adjustments {
        exposure: 1.0,
        ..Adjustments::default()
    };
    assert_eq!(on(&Adjustments::default(), false), 0.0);
    assert_eq!(on(&brighter, false), 1.0);
    assert_eq!(on(&brighter, true), 0.0);
    let wide = |space: &ColorSpace| {
        value(
            &frame(&brighter, space, decoded(1)).hook_numbers(&ALL),
            "edit_wide",
        )
    };
    assert_eq!(wide(&ColorSpace::srgb()), 0.0);
    assert_eq!(wide(&ColorSpace::display_p3()), 1.0);
    assert_eq!(wide(&ColorSpace::adobe_rgb()), 1.0);
    // A host's picture has the colours of the file unless mpv read them from its tags.
    let p3 = ColorSpace::display_p3();
    let mut f = frame(&brighter, &p3, decoded(1));
    assert_eq!(value(&f.pass_numbers(&ALL), "edit_wide"), 0.0);
    f.decoded.converted = true;
    assert_eq!(value(&f.pass_numbers(&ALL), "edit_wide"), 1.0);
}

/// Every number the shaders are given is one they declare, and the other way round.
#[test]
fn the_shaders_declare_exactly_the_numbers_they_are_given() {
    let (a, space) = (Adjustments::default(), ColorSpace::srgb());
    let f = frame(&a, &space, decoded(1));
    let declared = |text: &str, before: &str| {
        let mut names: Vec<String> = text
            .lines()
            .filter_map(|l| l.strip_prefix(before))
            .map(|n| n.trim_end_matches(';').to_owned())
            .collect();
        names.sort();
        names
    };
    let given = |numbers: Vec<(&'static str, f64)>| {
        let mut names: Vec<String> = numbers.into_iter().map(|(n, _)| n.to_owned()).collect();
        names.sort();
        names
    };
    let hooks = geometry_hook() + &colour_hook(&f.curve_table());
    assert_eq!(declared(&hooks, "//!PARAM "), given(f.hook_numbers(&ALL)));
    for es in [false, true] {
        let mut names = declared(&edit_pass_glsl(es), "uniform float ");
        names.retain(|n| n != "uFlip");
        assert_eq!(names, given(f.pass_numbers(&ALL)));
    }
    let options = hook_options(&f.hook_numbers(&ALL));
    assert!(options.starts_with("edit_move=0.000000000,edit_width=600.000000000,"));
}

#[test]
fn a_quarter_turn_has_its_orientation() {
    assert_eq!([0, 1, 2, 3, 5].map(orientation_of_turn), [1, 6, 3, 8, 6]);
}
