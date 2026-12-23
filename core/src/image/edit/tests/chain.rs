use super::common::*;
use crate::image::edit::{
    Adjustments, CURVE_TABLE_SIZE, Chain, ColorSpace, Effect, Levels, PixelBuf, Samples,
};

fn spaces() -> Vec<ColorSpace> {
    vec![
        ColorSpace::srgb(),
        ColorSpace::display_p3(),
        ColorSpace::adobe_rgb(),
    ]
}

#[test]
fn table_render_is_within_one_step_of_apply_in_8_bits() {
    let picture = noise8(97, 61, 3, 11);
    let (w, h) = (97u32, 61u32);
    let Samples::Eight(data) = picture.samples().clone() else {
        unreachable!()
    };
    for space in spaces() {
        let chain = Chain::new(&everything(), &space, (w, h));
        let Samples::Eight(out) = chain.render(&picture, &running()).unwrap().into_samples() else {
            unreachable!()
        };
        let mut worst = 0;
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) as usize * 3;
                let e = [data[i], data[i + 1], data[i + 2]].map(|v| f32::from(v) / 255.0);
                let want = chain.apply(
                    e,
                    [(x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32],
                );
                for c in 0..3 {
                    let exact = (want[c] * 255.0).round() as i32;
                    worst = worst.max((exact - i32::from(out[i + c])).abs());
                }
            }
        }
        assert!(worst <= 1, "{space:?}: {worst} steps");
    }
}

#[test]
fn table_render_is_within_one_8_bit_step_in_16_bits() {
    let picture = noise16(64, 48, 4, 5);
    let Samples::Sixteen(data) = picture.samples().clone() else {
        unreachable!()
    };
    let chain = Chain::new(&everything(), &ColorSpace::srgb(), (64, 48));
    let Samples::Sixteen(out) = chain.render(&picture, &running()).unwrap().into_samples() else {
        unreachable!()
    };
    for y in 0..48usize {
        for x in 0..64usize {
            let i = (y * 64 + x) * 4;
            let e = [data[i], data[i + 1], data[i + 2]].map(|v| f32::from(v) / 65_535.0);
            let want = chain.apply(e, [(x as f32 + 0.5) / 64.0, (y as f32 + 0.5) / 48.0]);
            for c in 0..3 {
                let exact = (want[c] * 65_535.0).round() as i32;
                assert!((exact - i32::from(out[i + c])).abs() <= 257);
            }
            assert_eq!(out[i + 3], data[i + 3], "alpha untouched");
        }
    }
}

fn gray(chain: &Chain, v: f32) -> f32 {
    chain.apply([v; 3], [0.5, 0.5])[0]
}

#[test]
fn white_and_exposure_work_in_linear_light() {
    let a = Adjustments {
        exposure: 1.0,
        ..Adjustments::default()
    };
    let chain = Chain::new(&a, &ColorSpace::srgb(), (10, 10));
    // Encoded 0.5 is 0.2140 in light; twice that is 0.4280, encoded 0.6855.
    assert!((gray(&chain, 0.5) - 0.6855).abs() < 1e-3);
}

#[test]
fn stages_come_in_order() {
    // Exposure in light, then contrast on the encoded value (factor 2 around 0.5).
    let a = Adjustments {
        exposure: 1.0,
        contrast: 1.0,
        ..Adjustments::default()
    };
    let chain = Chain::new(&a, &ColorSpace::srgb(), (10, 10));
    assert!((gray(&chain, 0.5) - ((0.6855 - 0.5) * 2.0 + 0.5)).abs() < 2e-3);
    // Levels come after saturation and before curves: black 0.2 white 0.8 on 0.5 gives 0.5, then
    // a curve that doubles the middle is applied to that.
    let a = Adjustments {
        levels: Levels {
            black: 0.2,
            gamma: 1.0,
            white: 0.8,
        },
        master: crate::image::edit::Curve::new(&[(0.0, 0.0), (0.5, 0.7), (1.0, 1.0)]),
        ..Adjustments::default()
    };
    let chain = Chain::new(&a, &ColorSpace::srgb(), (10, 10));
    assert!((gray(&chain, 0.5) - 0.7).abs() < 2e-3);
    assert!((gray(&chain, 0.2) - 0.0).abs() < 2e-3);
    assert!((gray(&chain, 0.8) - 1.0).abs() < 2e-3);
}

#[test]
fn white_balance_warms_and_cools() {
    let warm = Adjustments {
        temperature: 1.0,
        ..Adjustments::default()
    };
    let out = Chain::new(&warm, &ColorSpace::srgb(), (4, 4)).apply([0.5; 3], [0.5, 0.5]);
    assert!(out[0] > 0.5 && out[2] < 0.5 && (out[1] - 0.5).abs() < 0.05);
    let magenta = Adjustments {
        tint: 1.0,
        ..Adjustments::default()
    };
    let out = Chain::new(&magenta, &ColorSpace::srgb(), (4, 4)).apply([0.5; 3], [0.5, 0.5]);
    assert!(out[1] < 0.5 && out[0] > 0.5 && out[2] > 0.5);
}

#[test]
fn every_value_stays_in_range_at_the_extremes() {
    let extreme = Adjustments {
        temperature: 1.0,
        tint: -1.0,
        exposure: 3.0,
        contrast: 1.0,
        highlights: 1.0,
        shadows: 1.0,
        saturation: 1.0,
        levels: Levels {
            black: 0.9,
            gamma: 0.1,
            white: 0.95,
        },
        effect: Effect::Vintage,
        effect_amount: 1.0,
        vignette: 1.0,
        ..Adjustments::default()
    };
    let low = Adjustments {
        temperature: -1.0,
        tint: 1.0,
        exposure: -3.0,
        contrast: -1.0,
        highlights: -1.0,
        shadows: -1.0,
        saturation: -1.0,
        levels: Levels {
            black: 0.0,
            gamma: 10.0,
            white: 0.05,
        },
        effect: Effect::Sepia,
        ..Adjustments::default()
    };
    let mut next = random(9);
    for a in [extreme, low] {
        let chain = Chain::new(&a, &ColorSpace::adobe_rgb(), (40, 30));
        for _ in 0..2000 {
            let e = [0; 3].map(|_| (next() & 1023) as f32 / 1023.0);
            let p = [(next() & 255) as f32 / 255.0, (next() & 255) as f32 / 255.0];
            let out = chain.apply(e, p);
            assert!(
                out.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v)),
                "{out:?}"
            );
        }
    }
}

#[test]
fn black_and_white_has_no_colour_and_vignette_darkens_corners() {
    let a = Adjustments {
        effect: Effect::BlackWhite,
        vignette: 1.0,
        ..Adjustments::default()
    };
    let chain = Chain::new(&a, &ColorSpace::srgb(), (400, 300));
    let centre = chain.apply([0.8, 0.4, 0.2], [0.5, 0.5]);
    assert!((centre[0] - centre[1]).abs() < 1e-5 && (centre[1] - centre[2]).abs() < 1e-5);
    let corner = chain.apply([0.8, 0.4, 0.2], [0.0, 0.0]);
    assert!(corner[0] < 0.01);
}

#[test]
fn vignette_follows_the_cropped_picture() {
    let a = Adjustments {
        vignette: 1.0,
        crop: crate::image::edit::Crop {
            x: 0.5,
            y: 0.5,
            width: 0.5,
            height: 0.5,
        },
        ..Adjustments::default()
    };
    let chain = Chain::new(&a, &ColorSpace::srgb(), (400, 400));
    assert_eq!(chain.output_size(), (200, 200));
    // The middle of the crop is not dark, its corner is.
    assert!(chain.apply([1.0; 3], [0.5, 0.5])[0] > 0.99);
    assert!(chain.apply([1.0; 3], [1.0, 1.0])[0] < 0.05);
}

#[test]
fn uniforms_and_table_have_the_documented_shape() {
    let chain = Chain::new(&everything(), &ColorSpace::adobe_rgb(), (100, 50));
    let uniforms = chain.uniforms();
    let mut names: Vec<_> = uniforms.iter().map(|u| u.name).collect();
    let all = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), all);
    assert!(
        uniforms
            .iter()
            .all(|u| u.name.starts_with("edit_") && !u.doc.is_empty())
    );
    let table = chain.curve_table();
    assert_eq!(table.len(), CURVE_TABLE_SIZE * 4);
    assert!(table.chunks(4).all(|p| p[3] == u16::MAX));
    let value = |name: &str| uniforms.iter().find(|u| u.name == name).unwrap().value;
    assert!((value("edit_transfer_gamma") - 2.199).abs() < 0.01);
    assert_eq!(value("edit_aspect"), 2.0);
}

#[test]
fn glsl_uses_every_uniform_and_the_same_stage_names() {
    let source = crate::image::edit::glsl();
    let chain = Chain::new(&everything(), &ColorSpace::srgb(), (10, 10));
    for u in chain.uniforms() {
        assert!(source.contains(u.name), "{} missing from the GLSL", u.name);
        // A uniform and a function of one name cannot be declared together.
        assert!(
            !source.contains(&format!("{}(", u.name)),
            "{} is also a function",
            u.name
        );
    }
    let stages = [
        "white", "tone", "saturate", "range", "levels", "curves", "effect", "vignette",
    ];
    let mut at = 0;
    let entry = source.find("vec3 edit_colour").unwrap();
    for stage in stages {
        assert!(source.contains(&format!("vec3 edit_{stage}(")), "{stage}");
        let call = source[entry..].find(&format!("edit_{stage}(")).unwrap();
        assert!(call >= at, "{stage} out of order");
        at = call;
    }
}

#[test]
fn cancel_stops_the_render() {
    let picture = noise8(300, 300, 3, 1);
    let chain = Chain::new(&everything(), &ColorSpace::srgb(), (300, 300));
    let stop = std::sync::atomic::AtomicBool::new(true);
    assert!(matches!(
        chain.render(&picture, &stop),
        Err(crate::error::CoreError::Cancelled)
    ));
}

#[test]
fn a_picture_of_the_wrong_size_is_refused() {
    let picture: PixelBuf = noise8(10, 10, 3, 1);
    let chain = Chain::new(&everything(), &ColorSpace::srgb(), (11, 10));
    assert!(chain.render(&picture, &running()).is_err());
}

/// A random set of adjustments in which each stage is neutral half of the time.
fn random_adjustments(next: &mut dyn FnMut() -> u32) -> Adjustments {
    let value = |next: &mut dyn FnMut() -> u32, range: f32| {
        if next().is_multiple_of(2) {
            0.0
        } else {
            ((next() & 0xffff) as f32 / 32_767.5 - 1.0) * range
        }
    };
    let mut a = Adjustments {
        temperature: value(next, 1.0),
        tint: value(next, 1.0),
        exposure: value(next, 3.0),
        contrast: value(next, 1.0),
        highlights: value(next, 1.0),
        shadows: value(next, 1.0),
        saturation: value(next, 1.0),
        vignette: value(next, 1.0).abs(),
        ..Adjustments::default()
    };
    if next().is_multiple_of(2) {
        a.levels = Levels {
            black: value(next, 1.0).abs() * 0.9,
            gamma: 1.0 + value(next, 1.0) * 0.9,
            white: 1.0 - value(next, 1.0).abs() * 0.9,
        };
    }
    if next().is_multiple_of(2) {
        a.master = crate::image::edit::Curve::new(&[
            (0.0, 0.0),
            (0.4, 0.2 + value(next, 0.2)),
            (1.0, 1.0),
        ]);
    }
    a.effect = [
        Effect::None,
        Effect::BlackWhite,
        Effect::Sepia,
        Effect::Warm,
        Effect::Cool,
        Effect::Vintage,
    ][next() as usize % 6];
    a.effect_amount = (next() & 255) as f32 / 255.0;
    a
}

#[test]
fn skipping_a_neutral_stage_never_changes_the_result() {
    let mut next = random(404);
    for round in 0..3000 {
        let a = random_adjustments(&mut next);
        let space = if round % 2 == 0 {
            ColorSpace::srgb()
        } else {
            ColorSpace::adobe_rgb()
        };
        let chain = Chain::new(&a, &space, (60, 40));
        let always = chain.clone().with_every_stage();
        for _ in 0..20 {
            let e = [0; 3].map(|_| (next() & 1023) as f32 / 1023.0);
            let p = [(next() & 255) as f32 / 255.0, (next() & 255) as f32 / 255.0];
            let (got, want) = (chain.apply(e, p), always.apply(e, p));
            for c in 0..3 {
                assert!(
                    got[c].is_finite() && (0.0..=1.0).contains(&got[c]),
                    "{a:?} {got:?}"
                );
                assert!(
                    (got[c] - want[c]).abs() < 1e-4,
                    "{a:?} {e:?}: {got:?} vs {want:?}"
                );
            }
        }
    }
}
