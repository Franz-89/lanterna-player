//! Writes what a check of the preview shader on a graphics card needs: for each case the uniforms,
//! the curve table and the exact result of `apply` for a 320 x 240 picture that the checker made.
//! Run: `LANTERNA_EDIT_DUMP=<dir> cargo test -p lanterna-core --lib image::edit::tests::gpu -- --ignored`.
//! `<dir>` must hold `src_srgb.rgb` and `src_p3.rgb` (8 bit RGB, 320 x 240).

use std::fmt::Write as _;
use std::path::Path;

use crate::image::edit::{Adjustments, Chain, ColorSpace, Crop, Curve, Effect, Levels};

use super::common::everything;

const WIDTH: usize = 320;
const HEIGHT: usize = 240;

fn cases() -> Vec<(&'static str, bool, Adjustments)> {
    let d = Adjustments::default;
    let curves = Adjustments {
        master: Curve::new(&[(0.0, 0.0), (0.2, 0.08), (0.5, 0.5), (0.8, 0.93), (1.0, 1.0)]),
        red: Curve::new(&[(0.0, 0.05), (0.5, 0.4), (1.0, 1.0)]),
        green: Curve::new(&[(0.0, 0.0), (0.45, 0.45), (0.5, 0.9), (1.0, 1.0)]),
        blue: Curve::new(&[(0.0, 0.0), (0.5, 0.6), (1.0, 0.9)]),
        ..d()
    };
    let wide = Adjustments {
        exposure: 2.0,
        effect: Effect::Sepia,
        effect_amount: 1.0,
        ..d()
    };
    let flat = Adjustments {
        contrast: 1.0,
        effect: Effect::BlackWhite,
        ..d()
    };
    let glow = Adjustments {
        exposure: 2.0,
        vignette: 0.8,
        ..d()
    };
    let warm = Adjustments {
        temperature: 0.6,
        tint: 0.3,
        effect: Effect::Warm,
        effect_amount: 0.5,
        vignette: 0.4,
        ..d()
    };
    vec![
        ("srgb_everything", false, everything()),
        ("srgb_exposure_sepia", false, wide.clone()),
        ("srgb_contrast_bw", false, flat.clone()),
        ("srgb_exposure_vignette", false, glow.clone()),
        ("srgb_curves", false, curves.clone()),
        (
            "srgb_levels_gamma",
            false,
            Adjustments {
                levels: Levels {
                    black: 0.1,
                    gamma: 0.6,
                    white: 0.8,
                },
                ..d()
            },
        ),
        ("srgb_white_balance", false, warm.clone()),
        (
            "srgb_tone",
            false,
            Adjustments {
                highlights: -0.8,
                shadows: 0.9,
                contrast: -0.4,
                ..d()
            },
        ),
        (
            "srgb_saturation_down",
            false,
            Adjustments {
                saturation: -1.0,
                ..d()
            },
        ),
        (
            "srgb_saturation_up",
            false,
            Adjustments {
                saturation: 1.0,
                effect: Effect::Cool,
                ..d()
            },
        ),
        (
            "srgb_vintage_vignette",
            false,
            Adjustments {
                effect: Effect::Vintage,
                vignette: 1.0,
                ..d()
            },
        ),
        (
            "srgb_cropped_vignette",
            false,
            Adjustments {
                vignette: 1.0,
                crop: Crop {
                    x: 0.0,
                    y: 0.0,
                    width: 1.0,
                    height: 1.0,
                },
                ..d()
            },
        ),
        ("p3_everything", true, everything()),
        ("p3_exposure_sepia", true, wide),
        ("p3_contrast_bw", true, flat),
        ("p3_warm_vignette", true, warm),
        ("p3_curves", true, curves),
        ("p3_exposure_vignette", true, glow),
    ]
}

fn matrix_text(m: [[f32; 3]; 3]) -> String {
    m.iter()
        .flatten()
        .map(|v| format!("{v:?} "))
        .collect::<String>()
        + "\n"
}

#[test]
#[ignore = "needs LANTERNA_EDIT_DUMP and the pictures of the checker"]
fn dump_for_the_graphics_card_check() {
    let dir = std::env::var("LANTERNA_EDIT_DUMP").expect("LANTERNA_EDIT_DUMP");
    let dir = Path::new(&dir);
    std::fs::write(dir.join("shader.glsl"), crate::image::edit::glsl()).unwrap();
    let p3 = ColorSpace::display_p3();
    let mut text = matrix_text(p3.to_srgb());
    text += &matrix_text(p3.from_srgb());
    std::fs::write(dir.join("p3.matrices"), text).unwrap();
    for (name, wide, adjustments) in cases() {
        let (space, source) = if wide {
            (ColorSpace::display_p3(), "src_p3.rgb")
        } else {
            (ColorSpace::srgb(), "src_srgb.rgb")
        };
        let rgb = std::fs::read(dir.join(source)).unwrap();
        assert_eq!(rgb.len(), WIDTH * HEIGHT * 3);
        let chain = Chain::new(&adjustments, &space, (WIDTH as u32, HEIGHT as u32));
        let mut expected = Vec::with_capacity(rgb.len() * 4);
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let i = (y * WIDTH + x) * 3;
                let e = [rgb[i], rgb[i + 1], rgb[i + 2]].map(|v| f32::from(v) / 255.0);
                let position = [
                    (x as f32 + 0.5) / WIDTH as f32,
                    (y as f32 + 0.5) / HEIGHT as f32,
                ];
                for v in chain.apply(e, position) {
                    expected.extend_from_slice(&v.to_le_bytes());
                }
            }
        }
        std::fs::write(dir.join(format!("{name}.expected")), expected).unwrap();
        let mut uniforms = String::new();
        for u in chain.uniforms() {
            writeln!(uniforms, "{} {:?}", u.name, u.value).unwrap();
        }
        std::fs::write(dir.join(format!("{name}.uniforms")), uniforms).unwrap();
        let table: Vec<u8> = chain
            .curve_table()
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        std::fs::write(dir.join(format!("{name}.table")), table).unwrap();
    }
}
