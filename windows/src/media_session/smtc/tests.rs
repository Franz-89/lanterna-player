use super::*;

#[test]
fn button_codes_map_to_keys() {
    assert_eq!(key_of(WPARAM(0)), Some(MediaKey::Play));
    assert_eq!(key_of(WPARAM(1)), Some(MediaKey::Pause));
    assert_eq!(key_of(WPARAM(6)), Some(MediaKey::Next));
    assert_eq!(key_of(WPARAM(7)), Some(MediaKey::Previous));
    assert_eq!(key_of(WPARAM(3)), None);
    SEEK_MS.store(12_500, Ordering::Relaxed);
    assert_eq!(key_of(WPARAM(KEY_SEEK)), Some(MediaKey::Seek(12.5)));
    assert_eq!(ticks(1.5).duration, 15_000_000);
    assert_eq!(ticks(-3.0).duration, 0);
}
