use super::can_step;
use lanterna_core::Repeat;

#[test]
fn stepping_stops_at_the_ends_unless_the_folder_repeats() {
    assert!(!can_step(Some((2, 3)), Repeat::Off, true));
    assert!(!can_step(Some((0, 3)), Repeat::File, false));
    assert!(can_step(Some((1, 3)), Repeat::Off, true));
    assert!(can_step(Some((2, 3)), Repeat::Folder, true));
    assert!(can_step(Some((0, 3)), Repeat::Folder, false));
    assert!(!can_step(None, Repeat::Folder, true));
}
