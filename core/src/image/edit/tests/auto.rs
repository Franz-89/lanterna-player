use super::common::*;
use crate::image::edit::{
    Adjustments, Chain, ColorSpace, PixelBuf, Samples, auto_enhance, auto_white, histogram,
    white_from_point,
};

/// A picture of 200 x 100 whose rows run through `shade` (0 to 1 across), with `tint` per channel.
fn shaded(tint: [f32; 3], low: f32, high: f32) -> PixelBuf {
    let mut next = random(2);
    let mut data = Vec::new();
    for _y in 0..100 {
        for x in 0..200 {
            let base =
                low + (high - low) * (x as f32 / 199.0) + ((next() & 7) as f32 - 3.0) / 255.0;
            for t in tint {
                data.push(((base * t).clamp(0.0, 1.0) * 255.0).round() as u8);
            }
        }
    }
    PixelBuf::new(200, 100, 3, Samples::Eight(data)).unwrap()
}

fn mean_linear(picture: &PixelBuf, space: &ColorSpace) -> [f32; 3] {
    let Samples::Eight(data) = picture.samples() else {
        unreachable!()
    };
    let mut sum = [0.0f64; 3];
    for px in data.chunks(3) {
        for c in 0..3 {
            sum[c] += f64::from(space.transfer().decode(f32::from(px[c]) / 255.0));
        }
    }
    sum.map(|s| (s / (data.len() / 3) as f64) as f32)
}

#[test]
fn grey_black_and_white_pictures_need_no_white_balance() {
    let space = ColorSpace::srgb();
    for v in [0u8, 128, 255] {
        let w = auto_white(&flat8(100, 100, [v; 3]), &space);
        assert_eq!((w.temperature, w.tint), (0.0, 0.0), "{v}");
    }
    let w = white_from_point(&flat8(10, 10, [120; 3]), &space, 5, 5);
    assert!(w.temperature.abs() < 1e-3 && w.tint.abs() < 1e-3);
}

#[test]
fn a_colour_cast_is_taken_out() {
    let space = ColorSpace::srgb();
    let warm = shaded([1.0, 0.9, 0.78], 0.1, 0.9);
    let w = auto_white(&warm, &space);
    assert!(w.temperature < -0.2, "{w:?}");
    assert!(w.temperature.abs() <= 0.75 && w.tint.abs() <= 0.75);
    let a = Adjustments {
        temperature: w.temperature,
        tint: w.tint,
        ..Adjustments::default()
    };
    let fixed = Chain::new(&a, &space, (200, 100))
        .render(&warm, &running())
        .unwrap();
    let m = mean_linear(&fixed, &space);
    // The cast is a factor on the encoded values, so a gain in light fixes the mean, not every tone.
    let before = mean_linear(&warm, &space);
    let spread = |m: [f32; 3]| (m[0] / m[2] - 1.0).abs();
    assert!(
        spread(m) < 0.15 && spread(m) < spread(before) / 3.0,
        "{m:?} from {before:?}"
    );

    // The same cast the other way round, and a green one (tint).
    let cool = shaded([0.78, 0.9, 1.0], 0.1, 0.9);
    assert!(auto_white(&cool, &space).temperature > 0.2);
    let green = shaded([0.9, 1.0, 0.9], 0.1, 0.9);
    assert!(auto_white(&green, &space).tint > 0.1);
}

#[test]
fn clipped_and_dark_pixels_are_ignored() {
    // A neutral picture with a big blown red sky and a black frame: still neutral.
    let mut data = Vec::new();
    for i in 0..200 * 100 {
        let px: [u8; 3] = match i % 3 {
            0 => [255, 20, 20],
            1 => [2, 2, 2],
            _ => [140, 140, 140],
        };
        data.extend_from_slice(&px);
    }
    let picture = PixelBuf::new(200, 100, 3, Samples::Eight(data)).unwrap();
    let w = auto_white(&picture, &ColorSpace::srgb());
    assert!(w.temperature.abs() < 0.01 && w.tint.abs() < 0.01, "{w:?}");
}

#[test]
fn a_picked_grey_makes_that_point_neutral() {
    let space = ColorSpace::srgb();
    let picture = flat8(50, 50, [170, 150, 130]);
    let w = white_from_point(&picture, &space, 49, 0);
    let a = Adjustments {
        temperature: w.temperature,
        tint: w.tint,
        ..Adjustments::default()
    };
    let out = Chain::new(&a, &space, (50, 50))
        .apply([170.0 / 255.0, 150.0 / 255.0, 130.0 / 255.0], [0.5, 0.5]);
    assert!(
        (out[0] - out[1]).abs() < 0.01 && (out[2] - out[1]).abs() < 0.01,
        "{out:?}"
    );
}

#[test]
fn enhance_leaves_flat_and_good_pictures_almost_alone() {
    let space = ColorSpace::srgb();
    for v in [0u8, 128, 255] {
        let e = auto_enhance(&flat8(100, 100, [v; 3]), &space);
        assert_eq!(
            (e.black, e.white, e.exposure, e.saturation),
            (0.0, 1.0, 0.0, 0.0)
        );
    }
    let good = shaded([1.0, 1.0, 1.0], 0.0, 1.0);
    let e = auto_enhance(&good, &space);
    assert!(
        e.black < 0.03 && e.white > 0.97 && e.exposure.abs() < 0.1,
        "{e:?}"
    );
    assert_eq!(e.saturation, 0.0);
}

#[test]
fn enhance_stretches_dull_pictures_by_a_bounded_amount() {
    let space = ColorSpace::srgb();
    let dull = shaded([1.0, 0.95, 0.9], 0.3, 0.7);
    let e = auto_enhance(&dull, &space);
    assert!(
        e.black > 0.1 && e.black <= 0.15 && e.white < 0.9 && e.white >= 0.85,
        "{e:?}"
    );
    let dark = shaded([1.0, 1.0, 1.0], 0.0, 0.35);
    let e = auto_enhance(&dark, &space);
    assert!(e.exposure > 0.0 && e.exposure <= 0.5, "{e:?}");
    let mut a = Adjustments::default();
    e.apply_to(&mut a);
    assert_eq!(a.levels.white, e.white);
}

#[test]
fn the_histogram_counts_a_grid_of_about_a_million_pixels() {
    let picture = flat8(100, 80, [10, 20, 30]);
    let h = histogram(&picture);
    assert_eq!(h.total(), 8000);
    assert_eq!(
        (h.bins[0][10], h.bins[1][20], h.bins[2][30]),
        (8000, 8000, 8000)
    );
    assert!((h.mean(0) - 10.0 / 255.0).abs() < 1e-4);
    assert!((h.percentile(2, 0.5) - 30.0 / 255.0).abs() < 1e-4);
    let big = flat8(4000, 3000, [200, 200, 200]);
    let total = histogram(&big).total();
    assert!((700_000..=1_100_000).contains(&total), "{total}");
    // 16 bit pictures count by their top 8 bits.
    let wide = PixelBuf::new(
        2,
        1,
        3,
        Samples::Sixteen(vec![0x1234, 0x5678, 0xff00, 0, 0, 0]),
    )
    .unwrap();
    let h = histogram(&wide);
    assert_eq!(
        (h.bins[0][0x12], h.bins[1][0x56], h.bins[2][0xff]),
        (1, 1, 1)
    );
}
