//! The frame of the crop by itself.

use super::*;
use crate::image::edit::{Room, Shape, fit_shape, largest_crop};

const RECT: [f64; 4] = [100.0, 50.0, 800.0, 600.0];

fn frame(a: &Adjustments, shape: Option<Shape>) -> CropFrame {
    CropFrame::new(RECT, SIZE, a, shape, 1.0).unwrap()
}

fn cropped(x: f32, y: f32, width: f32, height: f32) -> Adjustments {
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

fn near(a: [f64; 4], b: [f64; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.05)
}

/// Every way a hand may pull, far and near.
fn pulls() -> impl Iterator<Item = (f64, f64)> {
    let far = [-5000.0, -120.0, -3.0, 0.0, 4.0, 90.0, 5000.0];
    far.into_iter()
        .flat_map(move |x| far.into_iter().map(move |y| (x, y)))
}

fn grabs() -> impl Iterator<Item = Grab> {
    let handles = Handle::ALL.into_iter().map(Grab::Handle);
    handles.chain([Grab::Inside])
}

#[test]
fn the_frame_its_thirds_and_its_handles_lie_on_the_crop() {
    let f = frame(&cropped(0.25, 0.5, 0.5, 0.25), None);
    assert!(near(f.rect(), [300.0, 350.0, 400.0, 150.0]));
    let third = 300.0 + 400.0 / 3.0;
    assert!(near(f.thirds()[0], [third, 350.0, third, 500.0]));
    let handles = f.handles();
    assert!(near(handles[0].1, [294.0, 344.0, 12.0, 12.0]));
    assert_eq!(handles[4].0, Handle::BottomRight);
    assert!(near(handles[4].1, [694.0, 494.0, 12.0, 12.0]));
}

#[test]
fn corners_come_before_edges_and_edges_before_the_inside() {
    let a = cropped(0.25, 0.25, 0.5, 0.5);
    // The frame goes from (300, 200) to (700, 500).
    let f = frame(&a, None);
    let handle = |h| Some(Grab::Handle(h));
    assert_eq!(f.hit(291.0, 209.0), handle(Handle::TopLeft));
    assert_eq!(f.hit(420.0, 192.0), handle(Handle::Top));
    assert_eq!(f.hit(708.0, 260.0), handle(Handle::Right));
    assert_eq!(f.hit(500.0, 350.0), Some(Grab::Inside));
    assert_eq!(f.hit(250.0, 350.0), None);
    assert_eq!(f.hit(f64::NAN, 350.0), None);
    let cursor = |x, y| f.hit(x, y).map(Grab::cursor);
    assert_eq!(cursor(700.0, 500.0), Some(PictureCursor::ResizeFalling));
    assert_eq!(cursor(300.0, 500.0), Some(PictureCursor::ResizeRising));
    // On a dense screen the same finger covers more pixels.
    let dense = CropFrame::new(RECT, SIZE, &a, None, 2.0).unwrap();
    assert_eq!(f.hit(280.0, 350.0), None);
    assert_eq!(dense.hit(280.0, 350.0), handle(Handle::Left));
}

#[test]
fn a_small_frame_keeps_an_inside_to_hold() {
    let f = frame(&cropped(0.5, 0.5, 0.04, 0.05), None);
    let [x, y, w, h] = f.rect();
    assert_eq!(f.hit(x + w / 2.0, y + h / 2.0), Some(Grab::Inside));
}

#[test]
fn the_frame_never_gets_too_small_nor_leaves_the_picture() {
    let wide = Shape {
        ratio: Ratio::SixteenNine,
        portrait: false,
    };
    let a = cropped(0.25, 0.25, 0.5, 0.375);
    for shape in [None, Some(wide)] {
        for grab in grabs() {
            for (dx, dy) in pulls() {
                let crop = frame(&a, shape).dragged(grab, dx, dy);
                let dragged = Adjustments { crop, ..a.clone() };
                let [x, y, w, h] = frame(&dragged, None).rect();
                assert!(w > 31.9 && h > 31.9, "{grab:?} {dx} {dy}: {w} {h}");
                assert!(x > 99.9 && y > 49.9 && x + w < 900.1 && y + h < 650.1);
            }
        }
    }
}

#[test]
fn a_straightened_picture_never_shows_its_empty_corners() {
    let shapes = [
        None,
        Some((Ratio::Square, false)),
        Some((Ratio::SixteenNine, true)),
        Some((Ratio::Original, false)),
    ];
    for size in [SIZE, (3000, 4000), (10_000, 300), (64, 64)] {
        for angle in [-45.0, -10.0, 0.5, 30.0, 45.0] {
            for shape in shapes {
                let shape = shape.map(|(ratio, portrait)| Shape { ratio, portrait });
                let largest = largest_crop(angle, size.0, size.1);
                let a = Adjustments {
                    straighten: angle,
                    crop: shape.map_or(largest, |shape| fit_shape(largest, size, shape)),
                    ..Adjustments::default()
                };
                let rect = [0.0, 0.0, f64::from(size.0) / 5.0, f64::from(size.1) / 5.0];
                let room = Room::new(angle, size).unwrap();
                let f = CropFrame::new(rect, size, &a, shape, 1.0).unwrap();
                for grab in grabs() {
                    for (dx, dy) in pulls() {
                        let area = room.area(f.dragged(grab, dx, dy));
                        let inside = room.inside(&area);
                        let off = [
                            area.left - inside.left,
                            area.top - inside.top,
                            area.right - inside.right,
                            area.bottom - inside.bottom,
                        ];
                        assert!(
                            off.iter().all(|d| d.abs() < 0.1),
                            "{size:?} {angle} {shape:?} {grab:?} {dx} {dy}: {off:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn a_shape_is_kept_from_every_handle() {
    for (ratio, portrait, aspect) in [
        (Ratio::Square, false, 1.0),
        (Ratio::SixteenNine, false, 16.0 / 9.0),
        (Ratio::SixteenNine, true, 9.0 / 16.0),
        (Ratio::Original, false, 4.0 / 3.0),
    ] {
        let shape = Shape { ratio, portrait };
        let mut a = cropped(0.2, 0.2, 0.5, 0.5);
        a.crop = fit_shape(a.crop, SIZE, shape);
        for grab in grabs() {
            for (dx, dy) in pulls() {
                let crop = frame(&a, Some(shape)).dragged(grab, dx, dy);
                let (w, h) = (f64::from(crop.width) * 4.0, f64::from(crop.height) * 3.0);
                assert!((w / h / aspect - 1.0).abs() < 1e-3, "{shape:?} {grab:?}");
            }
        }
    }
}

#[test]
fn the_side_across_from_the_handle_stays() {
    let a = cropped(0.25, 0.25, 0.5, 0.5);
    let crop = frame(&a, None).dragged(Grab::Handle(Handle::TopLeft), 40.0, 30.0);
    assert!((crop.x - 0.3).abs() < 1e-5 && (crop.y - 0.3).abs() < 1e-5);
    assert!((crop.x + crop.width - 0.75).abs() < 1e-5);
    assert!((crop.y + crop.height - 0.75).abs() < 1e-5);
    let moved = frame(&a, None).dragged(Grab::Inside, -80.0, 60.0);
    assert!((moved.x - 0.15).abs() < 1e-5 && (moved.y - 0.35).abs() < 1e-5);
    assert!((moved.width - 0.5).abs() < 1e-5);
}

#[test]
fn numbers_that_make_no_sense_change_nothing() {
    let a = cropped(0.25, 0.25, 0.5, 0.5);
    let crop = frame(&a, None).dragged(Grab::Inside, f64::NAN, 1.0);
    assert_eq!(crop, a.crop);
    for rect in [[0.0; 4], [0.0, 0.0, 10.0, 0.0], [f64::NAN; 4]] {
        assert!(CropFrame::new(rect, SIZE, &a, None, 1.0).is_none());
    }
    assert!(CropFrame::new(RECT, (0, 10), &a, None, 1.0).is_none());
    let f = CropFrame::new(RECT, SIZE, &a, None, f64::NAN).unwrap();
    assert!(near(f.handles()[0].1, [294.0, 194.0, 12.0, 12.0]));
}

#[test]
fn every_handle_has_a_name() {
    for handle in Handle::ALL {
        assert!(crate::panels::text_ids().contains(&handle.name_id()));
    }
}
