use super::*;

#[test]
fn a_snapshot_belongs_to_the_load_it_was_read_for_not_to_the_same_path() {
    let first = Instant::now();
    let second = first + Duration::from_millis(5);
    assert!(read_is_current(Some(first), Some(first)));
    assert!(!read_is_current(Some(first), Some(second)));
    assert!(!read_is_current(None, None));
    assert!(!read_is_current(Some(first), None));
}
