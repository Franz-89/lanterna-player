//! Speed: `cargo test --release -p lanterna-core --lib image::edit::tests::perf -- --ignored --nocapture`

use std::time::Instant;

use super::common::*;
use crate::image::edit::{Adjustments, Chain, ColorSpace, histogram};

fn median(mut times: Vec<f64>) -> f64 {
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

#[test]
#[ignore = "timing only: run in release"]
fn render_and_histogram_of_12_megapixels() {
    let picture = noise8(4000, 3000, 3, 1);
    let space = ColorSpace::srgb();
    let cancel = running();
    for (name, adjustments) in [
        ("everything on", everything()),
        (
            "everything on + straighten 5 deg",
            Adjustments {
                straighten: 5.0,
                ..everything()
            },
        ),
        (
            "turn and mirror only",
            Adjustments {
                turns: 1,
                mirror: true,
                ..Adjustments::default()
            },
        ),
    ] {
        let chain = Chain::new(&adjustments, &space, (4000, 3000));
        let times: Vec<f64> = (0..7)
            .map(|_| {
                let t = Instant::now();
                std::hint::black_box(chain.render(&picture, &cancel).unwrap());
                t.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        println!(
            "render 12 MP, {name}: median {:.0} ms (min {:.0})",
            median(times.clone()),
            times.iter().cloned().fold(f64::MAX, f64::min)
        );
    }
    let times: Vec<f64> = (0..9)
        .map(|_| {
            let t = Instant::now();
            std::hint::black_box(histogram(&picture));
            t.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    println!(
        "histogram 12 MP: median {:.1} ms (min {:.1})",
        median(times.clone()),
        times.iter().cloned().fold(f64::MAX, f64::min)
    );
}

#[test]
#[ignore = "timing only: run in release"]
fn cost_of_each_stage_alone() {
    use crate::image::edit::{Curve, Effect, Levels};
    let picture = noise8(4000, 3000, 3, 1);
    let cancel = running();
    let space = ColorSpace::srgb();
    let stages: Vec<(&str, Adjustments)> = vec![
        (
            "nothing but a crop",
            Adjustments {
                crop: crate::image::edit::Crop {
                    x: 0.0,
                    y: 0.0,
                    width: 0.9999,
                    height: 1.0,
                },
                ..Adjustments::default()
            },
        ),
        (
            "white",
            Adjustments {
                temperature: 0.2,
                exposure: 0.5,
                ..Adjustments::default()
            },
        ),
        (
            "tone",
            Adjustments {
                contrast: 0.2,
                shadows: 0.3,
                ..Adjustments::default()
            },
        ),
        (
            "saturation",
            Adjustments {
                saturation: 0.2,
                ..Adjustments::default()
            },
        ),
        (
            "levels with gamma",
            Adjustments {
                levels: Levels {
                    black: 0.03,
                    gamma: 1.15,
                    white: 0.97,
                },
                ..Adjustments::default()
            },
        ),
        (
            "curves",
            Adjustments {
                master: Curve::new(&[(0.0, 0.0), (0.3, 0.2), (1.0, 1.0)]),
                ..Adjustments::default()
            },
        ),
        (
            "effect",
            Adjustments {
                effect: Effect::Vintage,
                ..Adjustments::default()
            },
        ),
        (
            "vignette",
            Adjustments {
                vignette: 0.5,
                ..Adjustments::default()
            },
        ),
        ("everything", everything()),
    ];
    for (name, a) in stages {
        let chain = Chain::new(&a, &space, (4000, 3000));
        let times: Vec<f64> = (0..5)
            .map(|_| {
                let t = Instant::now();
                std::hint::black_box(chain.render(&picture, &cancel).unwrap());
                t.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        println!("stage {name}: median {:.0} ms", median(times));
    }
}
