//! The pointer on the picture: the frame of the crop and the gray point.

use super::*;

const SELECTED: PartKind = PartKind::Segment { selected: true };

/// The picture is shown at a tenth of its size.
fn crop() -> Bench {
    let mut b = Bench::new();
    b.press(PartId::TabCrop);
    b.panel.set_picture(Some([100.0, 50.0, 400.0, 300.0]), 1.0);
    b
}

fn drag(b: &mut Bench, from: (f64, f64), to: (f64, f64)) {
    let out = b.panel.picture_down(from.0, from.1).unwrap();
    b.run(out);
    for i in 1..=8 {
        let k = f64::from(i) / 8.0;
        let (x, y) = (from.0 + (to.0 - from.0) * k, from.1 + (to.1 - from.1) * k);
        let out = b.panel.picture_move(x, y).unwrap();
        b.run(out);
    }
    let out = b.panel.picture_up().unwrap();
    b.run(out);
}

#[test]
fn a_drag_of_the_frame_is_one_step() {
    let mut b = crop();
    drag(&mut b, (100.0, 50.0), (200.0, 125.0));
    let c = b.a().crop;
    assert!((c.x - 0.25).abs() < 1e-4 && (c.y - 0.25).abs() < 1e-4);
    assert!((c.width - 0.75).abs() < 1e-4 && (c.height - 0.75).abs() < 1e-4);
    assert_eq!(b.steps(), 1);
    assert_eq!(b.panel.crop_frame_text().1, "3000 \u{d7} 2250");
    assert_eq!(b.panel.focus(), PartId::CropFrame);
    assert!(b.panel.picture_down(20.0, 20.0).is_none(), "beside it");
    assert!(b.panel.picture_move(30.0, 30.0).is_none());
}

#[test]
fn arrows_move_and_resize_the_frame_by_pixels_of_the_screen() {
    let mut b = crop();
    drag(&mut b, (100.0, 50.0), (200.0, 125.0));
    b.panel.focus_part(PartId::CropFrame);
    b.key(EditKey::Left);
    b.key_with(KeyPress {
        shift: true,
        ..EditKey::Up.into()
    });
    b.settle();
    let c = b.a().crop;
    assert!((c.x - 99.0 / 400.0).abs() < 1e-4, "{c:?}");
    assert!((c.y - 65.0 / 300.0).abs() < 1e-4, "{c:?}");
    assert_eq!(b.steps(), 2);
    b.key_with(KeyPress {
        alt: true,
        shift: true,
        ..EditKey::Left.into()
    });
    assert!((b.a().crop.width - 290.0 / 400.0).abs() < 1e-4);
    assert_eq!(b.a().crop.x, c.x);
}

#[test]
fn shapes_and_angles_take_nothing_away_for_good() {
    let mut b = crop();
    b.press(PartId::ShapeSquare);
    assert!((b.a().crop.width - 0.75).abs() < 1e-5);
    b.press(PartId::ShapeSixteenNine);
    assert_eq!(b.a().crop.width, 1.0, "from the whole picture again");
    assert!(b.part(PartId::Portrait).enabled);
    b.press(PartId::Portrait);
    assert_eq!(b.a().crop.height, 1.0);
    b.press(PartId::ShapeOriginal);
    assert!(!b.part(PartId::Portrait).enabled);
    let before = b.a().crop;
    for angle in [10.0, 45.0, -30.0, 0.0] {
        let out = b.panel.set_value(PartId::Straighten, angle);
        b.run(out);
        assert_eq!(b.a().crop == before, angle == 0.0, "{angle}");
    }
}

#[test]
fn a_quarter_turn_takes_the_shape_along_also_when_it_is_undone() {
    let mut b = crop();
    b.press(PartId::ShapeSixteenNine);
    let wide = b.a().crop;
    b.press(PartId::TurnRight);
    assert_eq!(b.part(PartId::Portrait).kind, SELECTED);
    assert_eq!(b.part(PartId::ShapeSixteenNine).kind, SELECTED);
    assert_eq!((b.a().crop.width, b.a().crop.height), (wide.height, 1.0));
    b.press(PartId::Undo);
    assert_eq!(b.part(PartId::Landscape).kind, SELECTED);
    assert_eq!(b.part(PartId::ShapeSixteenNine).kind, SELECTED);
    b.press(PartId::Undo);
    assert_eq!(b.part(PartId::ShapeFree).kind, SELECTED);
}

#[test]
fn a_click_on_the_picture_picks_the_gray_point_once() {
    let mut b = Bench::new();
    b.panel.set_picture(Some([100.0, 50.0, 400.0, 300.0]), 1.0);
    assert!(b.panel.picture_down(200.0, 200.0).is_none());
    b.press(PartId::TabColor);
    assert_eq!(b.press(PartId::PickGray), [EditRequest::PickGray(true)]);
    b.part(PartId::PickGrayHint);
    let cursor = b.panel.picture_cursor(200.0, 200.0);
    assert_eq!(cursor, Some(PictureCursor::Pick));
    assert!(b.panel.picture_down(10.0, 200.0).is_none(), "beside it");
    let out = b.panel.picture_down(200.0, 200.0).unwrap();
    let picked = [
        EditRequest::WhiteAt(0.25, 0.5),
        EditRequest::PickGray(false),
    ];
    assert_eq!(out, picked);
    b.press(PartId::PickGray);
    assert_eq!(b.press(PartId::TabLight), [EditRequest::PickGray(false)]);
}

#[test]
fn a_question_covers_the_frame() {
    let mut b = crop();
    b.press(PartId::Mirror);
    b.press(PartId::Close);
    assert!(b.panel.crop_frame().is_none());
    assert!(b.panel.picture_down(100.0, 50.0).is_none());
}
