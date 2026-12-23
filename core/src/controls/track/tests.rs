use super::*;

#[test]
fn a_track_is_cut_at_the_chapters_inside_it() {
    assert_eq!(track_segments(&[]), [(0.0, 1.0)]);
    assert_eq!(
        track_segments(&[0.5, 0.0, 0.25, 0.2504, 1.0]),
        [(0.0, 0.25), (0.25, 0.5), (0.5, 1.0)]
    );
}

#[test]
fn a_point_is_a_fraction_of_the_track() {
    let track = Rect::new(10.0, 0.0, 200.0, 4.0);
    assert_eq!(fraction_at(track, 60.0), 0.25);
    assert_eq!(
        (fraction_at(track, 0.0), fraction_at(track, 400.0)),
        (0.0, 1.0)
    );
    assert_eq!(fraction_at(Rect::default(), 5.0), 0.0);
}
