use super::*;

fn rect(l: i32, t: i32, r: i32, b: i32) -> RECT {
    RECT {
        left: l,
        top: t,
        right: r,
        bottom: b,
    }
}

#[test]
fn pip_resize_keeps_the_aspect_ratio() {
    let aspect = 16.0 / 9.0;
    // Dragging the right edge: the height follows, the top-left corner stays.
    let mut r = rect(100, 100, 700, 300);
    constrain_aspect(&mut r, 2, aspect, 240);
    assert_eq!((r.left, r.top, r.right, r.bottom), (100, 100, 700, 438));
    // Dragging the top edge: the width follows from the new height.
    let mut r = rect(100, 100, 500, 500);
    constrain_aspect(&mut r, WMSZ_TOP, aspect, 240);
    assert_eq!((r.right - r.left, r.bottom), (711, 500));
    // Dragging the top-left corner anchors the bottom-right corner.
    let mut r = rect(50, 60, 500, 400);
    constrain_aspect(&mut r, WMSZ_TOPLEFT, aspect, 240);
    assert_eq!((r.right, r.bottom, r.right - r.left), (500, 400, 450));
    assert_eq!(r.bottom - r.top, 253);
    // Never narrower than the minimum.
    let mut r = rect(0, 0, 100, 60);
    constrain_aspect(&mut r, 8, aspect, 240);
    assert_eq!((r.right - r.left, r.bottom - r.top), (240, 135));
}

#[test]
fn pip_edges_and_corners_are_hit() {
    let hit = |x, y| pip_hit(400, 225, x, y, 8, 16);
    assert_eq!(hit(200, 100), HTCLIENT);
    assert_eq!(hit(2, 100), HTLEFT);
    assert_eq!(hit(398, 100), HTRIGHT);
    assert_eq!(hit(200, 2), HTTOP);
    assert_eq!(hit(200, 223), HTBOTTOM);
    assert_eq!(hit(3, 3), HTTOPLEFT);
    assert_eq!(hit(12, 2), HTTOPLEFT);
    assert_eq!(hit(397, 222), HTBOTTOMRIGHT);
    assert_eq!(hit(12, 12), HTCLIENT);
}

#[test]
fn pip_size_follows_the_shared_aspect_rule() {
    assert_eq!(pip_size(144, 16.0 / 9.0, 400.0, None), (600, 338));
    // The shared aspect rule: unusable values give 16:9, extreme ones are clamped to 1:4 and 4:1.
    assert_eq!(pip_size(96, 0.0, 400.0, None), (400, 225));
    assert_eq!(pip_size(96, f32::NAN, 400.0, None), (400, 225));
    assert_eq!(pip_size(96, 0.05, 400.0, None), (400, 1600));
    assert_eq!(pip_size(96, 100.0, 400.0, None), (400, 100));
    // A tall window never passes the height cap: the width shrinks instead.
    assert_eq!(pip_size(96, 9.0 / 16.0, 400.0, Some(500)), (281, 500));
}
