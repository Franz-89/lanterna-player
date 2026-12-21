use super::*;

#[test]
fn every_icon_starts_with_a_move_and_stays_in_the_box() {
    for icon in Icon::ALL {
        let ops = icon.ops();
        assert!(
            matches!(ops.first(), Some(PathOp::MoveTo(_, _))),
            "{icon:?}"
        );
        for op in ops {
            let coords: Vec<f32> = match *op {
                PathOp::MoveTo(a, b) | PathOp::LineTo(a, b) => vec![a, b],
                PathOp::QuadTo(a, b, c, d) => vec![a, b, c, d],
                PathOp::CubicTo(a, b, c, d, e, f) => vec![a, b, c, d, e, f],
                PathOp::Close => vec![],
            };
            assert!(
                coords.iter().all(|v| (-0.01..=24.01).contains(v)),
                "{icon:?} leaves its box"
            );
        }
    }
}

#[test]
fn an_icon_fills_pixels_inside_its_box_only() {
    let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 40, 40).unwrap();
    let cr = cairo::Context::new(&surface).unwrap();
    append_path(&cr, Icon::PlayArrow, 8.0, 8.0, 24.0);
    let (x0, y0, x1, y1) = cr.fill_extents().unwrap();
    assert!(x0 >= 8.0 - 0.01 && y0 >= 8.0 - 0.01 && x1 <= 32.01 && y1 <= 32.01);
    assert!(x1 - x0 > 8.0 && y1 - y0 > 8.0);
}
