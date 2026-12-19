use super::*;

#[test]
fn a_quarter_turn_swaps_the_shown_size() {
    assert_eq!(rotated_size((1920, 1080), 0), (1920, 1080));
    assert_eq!(rotated_size((1920, 1080), 90), (1080, 1920));
    assert_eq!(rotated_size((1920, 1080), 180), (1920, 1080));
    assert_eq!(rotated_size((1920, 1080), 270), (1080, 1920));
    assert_eq!(rotated_size((0, 0), 90), (0, 0));
}
