use super::common::*;
use crate::image::edit::{Adjustments, Chain, ColorSpace, Crop, Effect, PixelBuf, Samples};

fn through(adjustments: &Adjustments, picture: &PixelBuf) -> PixelBuf {
    let chain = Chain::new(
        adjustments,
        &ColorSpace::srgb(),
        (picture.width(), picture.height()),
    );
    chain.render(picture, &running()).unwrap()
}

#[test]
fn default_is_identity() {
    assert!(Adjustments::default().is_identity());
    // No effect chosen: the amount alone changes nothing.
    let mut a = Adjustments {
        effect_amount: 0.3,
        ..Adjustments::default()
    };
    assert!(a.is_identity());
    a.vignette = 0.1;
    assert!(!a.is_identity());
}

#[test]
fn identity_keeps_every_8_bit_value() {
    let data: Vec<u8> = (0..=255u8).flat_map(|v| [v, 255 - v, v / 2]).collect();
    let picture = PixelBuf::new(256, 1, 3, Samples::Eight(data)).unwrap();
    assert_eq!(through(&Adjustments::default(), &picture), picture);
}

#[test]
fn identity_keeps_every_16_bit_value_and_alpha() {
    let data: Vec<u16> = (0..=65_535u32)
        .flat_map(|v| {
            [
                v as u16,
                (65_535 - v) as u16,
                (v / 3) as u16,
                (v ^ 0x5a5a) as u16,
            ]
        })
        .collect();
    let picture = PixelBuf::new(256, 256, 4, Samples::Sixteen(data)).unwrap();
    assert_eq!(through(&Adjustments::default(), &picture), picture);
}

#[test]
fn neutral_values_that_are_not_zero_still_change_nothing() {
    // Every stage set to its neutral value, an effect chosen at no amount: still the same bytes.
    let picture = noise8(31, 17, 4, 3);
    let a = Adjustments {
        effect: Effect::Sepia,
        effect_amount: 0.0,
        crop: Crop::FULL,
        ..Adjustments::default()
    };
    assert!(a.is_identity());
    assert_eq!(through(&a, &picture), picture);
}

#[test]
fn clamped_replaces_numbers_that_are_not_numbers() {
    let a = Adjustments {
        exposure: f32::NAN,
        contrast: f32::INFINITY,
        straighten: 1e9,
        turns: 7,
        vignette: -3.0,
        crop: Crop {
            x: f32::NAN,
            y: 2.0,
            width: -1.0,
            height: f32::NAN,
        },
        ..Adjustments::default()
    }
    .clamped();
    assert_eq!(a.exposure, 0.0);
    assert_eq!(a.contrast, 0.0);
    assert_eq!(a.straighten, 45.0);
    assert_eq!(a.turns, 3);
    assert_eq!(a.vignette, 0.0);
    assert!(a.crop.width >= 0.001 && a.crop.x >= 0.0 && a.crop.y + a.crop.height <= 1.0);
    assert!(a.crop.height == 1.0);
}

#[test]
fn levels_keep_a_span_between_black_and_white() {
    let mut a = Adjustments::default();
    a.levels.black = 0.9;
    a.levels.white = 0.2;
    let c = a.clamped();
    assert!(c.levels.white - c.levels.black >= 0.049);
}
