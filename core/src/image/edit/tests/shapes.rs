use crate::image::edit::{Adjustments, Crop, Geometry, Ratio, Shape, fit_shape, largest_crop};

#[test]
fn the_largest_crop_has_no_empty_corner() {
    for (w, h) in [
        (2000u32, 1500u32),
        (1500, 2000),
        (1000, 1000),
        (3000, 60),
        (60, 3000),
    ] {
        for step in -9..=9 {
            let angle = step as f32 * 5.0;
            let crop = largest_crop(angle, w, h);
            let a = Adjustments {
                straighten: angle,
                crop,
                ..Adjustments::default()
            };
            let g = Geometry::new(&a, w, h);
            let (ow, oh) = g.size();
            for (x, y) in [(0, 0), (ow - 1, 0), (0, oh - 1), (ow - 1, oh - 1)] {
                let p = g.source_position(x, y);
                assert!(g.contains(p), "{w}x{h} at {angle}: corner {x},{y} -> {p:?}");
            }
            // Slightly larger and a corner is empty (unless nothing was cut).
            if crop.width < 0.99 {
                let bigger = Crop {
                    x: crop.x - crop.width * 0.03,
                    y: crop.y - crop.height * 0.03,
                    width: crop.width * 1.06,
                    height: crop.height * 1.06,
                };
                let g = Geometry::new(
                    &Adjustments {
                        straighten: angle,
                        crop: bigger,
                        ..Adjustments::default()
                    },
                    w,
                    h,
                );
                let (ow, oh) = g.size();
                let empty = [(0, 0), (ow - 1, 0), (0, oh - 1), (ow - 1, oh - 1)]
                    .iter()
                    .any(|&(x, y)| !g.contains(g.source_position(x, y)));
                assert!(empty, "{w}x{h} at {angle} is not the largest");
            }
        }
    }
}

#[test]
fn straight_pictures_need_no_cut() {
    assert_eq!(largest_crop(0.0, 400, 300), Crop::FULL);
    assert_eq!(largest_crop(f32::NAN, 400, 300), Crop::FULL);
}

#[test]
fn fixed_shapes_fit_inside_the_current_crop() {
    let turned = (4000u32, 3000u32);
    let current = Crop {
        x: 0.1,
        y: 0.2,
        width: 0.6,
        height: 0.5,
    };
    let shapes = [
        (Ratio::Original, false, 4.0 / 3.0),
        (Ratio::Square, false, 1.0),
        (Ratio::FourThree, false, 4.0 / 3.0),
        (Ratio::FourThree, true, 3.0 / 4.0),
        (Ratio::ThreeTwo, false, 1.5),
        (Ratio::ThreeTwo, true, 2.0 / 3.0),
        (Ratio::SixteenNine, false, 16.0 / 9.0),
        (Ratio::SixteenNine, true, 9.0 / 16.0),
    ];
    for (ratio, portrait, aspect) in shapes {
        let c = fit_shape(current, turned, Shape { ratio, portrait });
        let pixels = (f64::from(c.width) * 4000.0, f64::from(c.height) * 3000.0);
        assert!(
            (pixels.0 / pixels.1 - aspect).abs() < 0.005,
            "{ratio:?} {portrait}"
        );
        assert!(c.x >= current.x - 1e-6 && c.y >= current.y - 1e-6);
        assert!(c.x + c.width <= current.x + current.width + 1e-6);
        assert!(c.y + c.height <= current.y + current.height + 1e-6);
        let touches =
            (c.width - current.width).abs() < 1e-5 || (c.height - current.height).abs() < 1e-5;
        assert!(touches, "{ratio:?} {portrait}: not the largest");
    }
}
