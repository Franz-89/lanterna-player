use std::sync::atomic::AtomicBool;

use super::{Shrinker, shrink};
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
        let samples = (0..32 * 32)
            .flat_map(|i| {
                let line = if upright { i % 32 } else { i / 32 };
                [if line % 2 == 0 { 0u8 } else { 255 }; 3]
            })
            .collect();
        let got = eight(made(32, 32, 3, Samples::Eight(samples), (16, 16)));
        for y in 3..13 {
            for v in &got[(y * 16 + 3) * 3..(y * 16 + 13) * 3] {
                assert!(v.abs_diff(188) <= 1, "{v}");
            }
        }
    }
}

#[test]
fn a_picture_is_averaged_over_all_it_covers() {
    // One white column in ten: a tenth of the light, wherever it lies.
    let samples = (0..200 * 2)
        .flat_map(|i| [if i % 200 % 10 == 7 { 255u8 } else { 0 }; 3])
        .collect();
    let tenth = (Transfer::Srgb.encode(0.1) * 255.0).round() as u8;
    let got = eight(made(200, 2, 3, Samples::Eight(samples), (20, 1)));
    for &v in &got[4 * 3..16 * 3] {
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

/// Rings finer than the new pixels cannot be shown: what is left of them should be even.
#[test]
fn rings_too_fine_for_the_new_pixels_leave_none() {
    let size = 800u32;
    let step = std::f32::consts::PI / size as f32;
    let distance = |x: u32, y: u32, side: u32| {
        let at = |v: u32| v as f32 + 0.5 - side as f32 / 2.0;
        at(x).hypot(at(y))
    };
    // A wave in the light itself: one in the numbers would bring finer ones of its own.
    let value =
        |r: f32| (Transfer::Srgb.encode(0.5 + 0.4 * (r * r * step).cos()) * 255.0 + 0.5) as u8;
    let samples = (0..size * size)
        .flat_map(|i| [value(distance(i % size, i / size, size)); 3])
        .collect();
    let got = eight(made(size, size, 3, Samples::Eight(samples), (200, 200)));
    let mut worst = 0.0f32;
    for (i, pixel) in got.as_chunks::<3>().0.iter().enumerate() {
        // Across or down, from half again as fine as the new pixels can show to the finest of the
        // source. A filter of one side after the other lets through part of what is finer only
        // aslant.
        let (x, y) = (i as u32 % 200, i as u32 / 200);
        let at = |v: u32| (4.0 * (v as f32 + 0.5 - 100.0)).abs();
        let across = at(x).max(at(y));
        if across >= 0.1875 * size as f32 && 4.0 * distance(x, y, 200) < 0.48 * size as f32 {
            let light = Transfer::Srgb.decode(f32::from(pixel[0]) / 255.0);
            worst = worst.max((light - 0.5).abs());
        }
    }
    println!("rings: {worst}");
    assert!(worst < 0.02, "{worst}");
}

/// Fine lines made a little smaller, as 4032 to 3840: each must come out as strong as the next.
#[test]
fn a_ratio_near_one_treats_every_line_alike() {
    let (from, to) = (4032u32, 3840u32);
    let turn = |x: f64| (std::f64::consts::TAU * 0.25 * x).sin_cos();
    let samples = (0..from)
        .flat_map(|x| {
            let light = 0.5 + 0.4 * turn(f64::from(x)).1 as f32;
            [(Transfer::Srgb.encode(light) * 65_535.0 + 0.5) as u16; 3]
        })
        .collect();
    let got = made(from, 1, 3, Samples::Sixteen(samples), (to, 1));
    let Samples::Sixteen(got) = got else {
        panic!("8 bits");
    };
    let ratio = f64::from(from) / f64::from(to);
    // The closest wave of the same fineness, away from the edges.
    let points: Vec<(f64, f64, f64)> = (16..to - 16)
        .map(|i| {
            let (sin, cos) = turn((f64::from(i) + 0.5) * ratio - 0.5);
            let v = f32::from(got[i as usize * 3]) / 65_535.0;
            (cos, sin, f64::from(Transfer::Srgb.decode(v)) - 0.5)
        })
        .collect();
    let part = |f: &dyn Fn(&(f64, f64, f64)) -> f64| points.iter().map(f).sum::<f64>();
    let (cc, ss, cs) = (
        part(&|p| p.0 * p.0),
        part(&|p| p.1 * p.1),
        part(&|p| p.0 * p.1),
    );
    let (cy, sy) = (part(&|p| p.0 * p.2), part(&|p| p.1 * p.2));
    let det = cc * ss - cs * cs;
    let (a, b) = ((cy * ss - sy * cs) / det, (sy * cc - cy * cs) / det);
    let worst = points
        .iter()
        .map(|p| (p.2 - a * p.0 - b * p.1).abs())
        .fold(0.0, f64::max);
    println!("near one: {worst}");
    assert!(worst < 0.025, "{worst}");
}

#[test]
fn one_shrinker_serves_picture_after_picture() {
    let cancel = AtomicBool::new(false);
    let mut shrinker = Shrinker::<u8>::new((40, 30), (16, 12), Transfer::Srgb).unwrap();
    for seed in [3u32, 90] {
        let samples: Vec<u8> = (0..40 * 30 * 4).map(|i| ((i * seed) % 251) as u8).collect();
        let mut out = vec![0; 16 * 12 * 4];
        shrinker.run(&samples, 4, &mut out, &cancel).unwrap();
        let alone = eight(made(40, 30, 4, Samples::Eight(samples), (16, 12)));
        assert_eq!(out, alone);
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
        timed("own", &|| {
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
