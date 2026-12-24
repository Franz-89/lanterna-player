//! Pictures and adjustments the tests share.

use std::sync::atomic::AtomicBool;

use crate::image::edit::{Adjustments, Crop, Curve, Effect, Levels, PixelBuf, Samples};

/// A small deterministic random sequence.
pub fn random(seed: u64) -> impl FnMut() -> u32 {
    let mut state = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
    move || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as u32
    }
}

pub fn noise8(width: u32, height: u32, channels: usize, seed: u64) -> PixelBuf {
    let mut next = random(seed);
    let data = (0..width as usize * height as usize * channels)
        .map(|_| (next() & 255) as u8)
        .collect();
    PixelBuf::new(width, height, channels, Samples::Eight(data)).unwrap()
}

pub fn noise16(width: u32, height: u32, channels: usize, seed: u64) -> PixelBuf {
    let mut next = random(seed);
    let data = (0..width as usize * height as usize * channels)
        .map(|_| (next() & 0xffff) as u16)
        .collect();
    PixelBuf::new(width, height, channels, Samples::Sixteen(data)).unwrap()
}

/// A picture of one colour.
pub fn flat8(width: u32, height: u32, rgb: [u8; 3]) -> PixelBuf {
    let data = (0..width as usize * height as usize)
        .flat_map(|_| rgb)
        .collect();
    PixelBuf::new(width, height, 3, Samples::Eight(data)).unwrap()
}

/// Every colour stage set to something, no straightening.
pub fn everything() -> Adjustments {
    Adjustments {
        temperature: 0.2,
        tint: -0.1,
        exposure: 0.5,
        contrast: 0.2,
        highlights: -0.3,
        shadows: 0.3,
        saturation: 0.2,
        levels: Levels {
            black: 0.03,
            gamma: 1.15,
            white: 0.97,
        },
        master: Curve::new(&[(0.0, 0.0), (0.3, 0.26), (0.7, 0.76), (1.0, 1.0)]),
        red: Curve::new(&[(0.0, 0.02), (0.5, 0.5), (1.0, 1.0)]),
        blue: Curve::new(&[(0.0, 0.0), (0.5, 0.45), (1.0, 0.97)]),
        effect: Effect::Vintage,
        effect_amount: 0.4,
        vignette: 0.5,
        ..Adjustments::default()
    }
}

/// Only a crop, to check geometry alone.
pub fn cropped(x: f32, y: f32, width: f32, height: f32) -> Adjustments {
    Adjustments {
        crop: Crop {
            x,
            y,
            width,
            height,
        },
        ..Adjustments::default()
    }
}

pub fn running() -> AtomicBool {
    AtomicBool::new(false)
}
