use super::*;

#[test]
fn the_audio_window_is_fixed_in_height_and_remembers_its_width() {
    assert_eq!(audio_window_size(440, 47), (440, 207));
    assert_eq!(audio_width(None, None), theme::AUDIO_WINDOW_DEFAULT_W);
    // Never narrower than the minimum, never wider than the monitor.
    assert_eq!(audio_width(Some(100), None), theme::AUDIO_WINDOW_MIN_W);
    assert_eq!(audio_width(Some(900), Some(700)), 700);
    assert_eq!(audio_width(Some(500), Some(1920)), 500);
    assert_eq!(audio_width(Some(500), Some(200)), theme::AUDIO_WINDOW_MIN_W);
}

#[test]
fn a_music_file_opens_the_compact_window_at_once() {
    let g = audio_initial(Some(520), Some((1920, 1080)));
    assert_eq!((g.width, g.height), (520, HEADER_MIN_H + 160));
    assert!(!g.maximized && g.restored);
    let default = audio_initial(None, None);
    assert_eq!(default.width, theme::AUDIO_WINDOW_DEFAULT_W as i32);
}

#[test]
fn the_audio_width_survives_a_restart_and_ignores_bad_files() {
    let dir = std::env::temp_dir().join(format!("lanterna-audio-width-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    assert_eq!(load_audio_width(&dir), None);
    save_audio_width(&dir, 512).unwrap();
    assert_eq!(load_audio_width(&dir), Some(512));
    // Too narrow or not a number: ignored.
    std::fs::write(dir.join("audio-width"), "200").unwrap();
    assert_eq!(load_audio_width(&dir), None);
    std::fs::write(dir.join("audio-width"), "wide").unwrap();
    assert_eq!(load_audio_width(&dir), None);
    let _ = std::fs::remove_dir_all(&dir);
}
