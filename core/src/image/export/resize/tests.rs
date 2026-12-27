use std::sync::atomic::AtomicBool;

use super::shrink;
use crate::convert::Failure;
use crate::image::edit::{PixelBuf, Samples, Transfer};

fn made(width: u32, height: u32, channels: usize, samples: Samples, to: (u32, u32)) -> Samples {
    let pixels = PixelBuf::new(width, height, channels, samples).unwrap();
    let small = shrink(pixels, to, Transfer::Srgb, &AtomicBool::new(false)).unwrap();
    assert_eq!((small.width(), small.height()), to);
    assert_eq!(small.channels(), channels);
    small.into_samples()
}

fn eight(samples: Samples) -> Vec<u8> {
    match samples {
        Samples::Eight(v) => v,
        Samples::Sixteen(_) => panic!("16 bits"),
    }
}

#[test]
fn lines_of_one_pixel_halved_give_the_mean_of_the_light() {
    // Black and white lines, upright and lying down.
    for upright in [true, false] {
        let samples = (0..8 * 8)
            .flat_map(|i| {
                let line = if upright { i % 8 } else { i / 8 };
                [if line % 2 == 0 { 0u8 } else { 255 }; 3]
            })
            .collect();
        for v in eight(made(8, 8, 3, Samples::Eight(samples), (4, 4))) {
            assert!(v.abs_diff(188) <= 1, "{v}");
        }
    }
}

#[test]
fn a_picture_is_averaged_over_all_it_covers() {
    // One white column in ten: a tenth of the light, wherever it lies.
    let samples = (0..100 * 2)
        .flat_map(|i| [if i % 10 == 7 { 255u8 } else { 0 }; 3])
        .collect();
    let tenth = (Transfer::Srgb.encode(0.1) * 255.0).round() as u8;
    for v in eight(made(100, 2, 3, Samples::Eight(samples), (10, 1))) {
        assert!(v.abs_diff(tenth) <= 1, "{v}");
    }
}

#[test]
fn a_hidden_colour_does_not_show_at_an_edge() {
    let samples = [[255, 0, 0, 255], [0, 255, 0, 0]].concat();
    let got = eight(made(2, 1, 4, Samples::Eight(samples), (1, 1)));
    assert_eq!(got, [255, 0, 0, 128]);
}

#[test]
fn an_even_colour_stays_exactly_the_same() {
    for transfer in [Transfer::Srgb, Transfer::Gamma(2.199_218_8)] {
        for channels in [3, 4] {
            for alpha in [255u8, 200] {
                for value in 0..=255u8 {
                    let pixel = [value, value / 2, 255 - value, alpha];
                    let samples = pixel[..channels].repeat(13 * 7);
                    let pixels =
                        PixelBuf::new(13, 7, channels, Samples::Eight(samples.clone())).unwrap();
                    let got = shrink(pixels, (5, 3), transfer, &AtomicBool::new(false)).unwrap();
                    assert_eq!(eight(got.into_samples()), pixel[..channels].repeat(15));
                }
            }
            for value in (0..=65_535u16).step_by(257).chain([1, 2, 300, 65_534]) {
                let pixel = [value, value / 2, 65_535 - value, 65_535];
                let samples = Samples::Sixteen(pixel[..channels].repeat(1000 * 3));
                let pixels = PixelBuf::new(1000, 3, channels, samples).unwrap();
                let got = shrink(pixels, (7, 2), transfer, &AtomicBool::new(false)).unwrap();
                assert_eq!(
                    got.into_samples(),
                    Samples::Sixteen(pixel[..channels].repeat(14))
                );
            }
        }
    }
}

#[test]
fn a_thin_picture_keeps_its_one_row() {
    let samples = Samples::Eight([9, 8, 7].repeat(5000));
    assert_eq!(
        eight(made(5000, 1, 3, samples, (1280, 1))),
        [9, 8, 7].repeat(1280)
    );
}

#[test]
fn a_cancel_ends_it() {
    let pixels = PixelBuf::new(8, 8, 3, Samples::Eight(vec![0; 8 * 8 * 3])).unwrap();
    let got = shrink(pixels, (4, 4), Transfer::Srgb, &AtomicBool::new(true));
    assert_eq!(got, Err(Failure::Cancelled));
}

/// Rings that get finer from the centre out: what a filter that skips pixels turns into rings that
/// were not there.
fn rings(width: u32, height: u32) -> Vec<u8> {
    let step = std::f32::consts::PI / (2.0 * width as f32);
    (0..width * height)
        .flat_map(|i| {
            let x = (i % width) as f32 - width as f32 / 2.0;
            let y = (i / width) as f32 - height as f32 / 2.0;
            let v = (127.5 + 127.5 * ((x * x + y * y) * step).cos()) as u8;
            [v; 3]
        })
        .collect()
}

/// The times of this filter beside those of the `image` crate, which averages the numbers of the
/// file and not the light. `LANTERNA_RINGS` names a folder to write the pictures in.
#[test]
#[ignore = "prints times; run in release"]
fn shrinking_is_fast() {
    use image::imageops::{FilterType, resize, thumbnail};
    for (width, height) in [(4000u32, 3000u32), (8000, 6000)] {
        let to = (1920, 1440);
        let samples = rings(width, height);
        let source = image::RgbImage::from_raw(width, height, samples.clone()).unwrap();
        let pixels = PixelBuf::new(width, height, 3, Samples::Eight(samples)).unwrap();
        let timed = |name: &str, make: &dyn Fn() -> Vec<u8>| {
            let began = std::time::Instant::now();
            let made = make();
            println!("{width}x{height} {name}: {:?}", began.elapsed());
            if let Ok(folder) = std::env::var("LANTERNA_RINGS") {
                image::RgbImage::from_raw(to.0, to.1, made)
                    .unwrap()
                    .save(format!("{folder}/{width}-{name}.png"))
                    .unwrap();
            }
        };
        timed("area", &|| {
            let cancel = AtomicBool::new(false);
            eight(
                shrink(pixels.clone(), to, Transfer::Srgb, &cancel)
                    .unwrap()
                    .into_samples(),
            )
        });
        timed("thumbnail", &|| thumbnail(&source, to.0, to.1).into_raw());
        for (name, filter) in [
            ("triangle", FilterType::Triangle),
            ("lanczos3", FilterType::Lanczos3),
        ] {
            timed(name, &|| resize(&source, to.0, to.1, filter).into_raw());
        }
    }
}
