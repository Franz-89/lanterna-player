use super::*;

#[test]
fn a_picture_fills_the_frame_centred_without_distortion() {
    let frame = Rect::new(10.0, 20.0, 160.0, 90.0);
    // Same aspect: it just fits.
    assert_eq!(cover_placement(320.0, 180.0, frame), (0.5, 10.0, 20.0));
    // Taller picture: the width fills, the extra height is cut evenly top and bottom.
    assert_eq!(cover_placement(160.0, 160.0, frame), (1.0, 10.0, -15.0));
    // Wider picture: the height fills, the extra width is cut evenly left and right.
    assert_eq!(cover_placement(360.0, 90.0, frame), (1.0, -90.0, 20.0));
}
