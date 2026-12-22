use super::*;

#[test]
fn the_width_is_kept_between_the_minimum_and_the_screen() {
    assert_eq!(fit_width(None, 660, 432, None), 660);
    assert_eq!(fit_width(Some(100), 660, 432, None), 432);
    assert_eq!(fit_width(Some(900), 660, 432, Some(800)), 800);
    assert_eq!(fit_width(Some(500), 660, 432, Some(200)), 432);
    assert_eq!(fit_width(None, 660, 432, Some(500)), 500);
}

#[test]
fn a_saved_width_comes_back_and_a_bad_file_is_ignored() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(load_width(dir.path(), 432), None);
    save_width(dir.path(), 512).unwrap();
    assert_eq!(load_width(dir.path(), 432), Some(512));
    save_width(dir.path(), 600).unwrap();
    assert_eq!(load_width(dir.path(), 432), Some(600));
    assert_eq!(
        load_width(dir.path(), 700),
        Some(700),
        "raised to the minimum"
    );
    std::fs::write(dir.path().join("audio-width"), " 640\n").unwrap();
    assert_eq!(load_width(dir.path(), 432), Some(640));
    std::fs::write(dir.path().join("audio-width"), "abc").unwrap();
    assert_eq!(load_width(dir.path(), 432), None);
}

#[test]
fn saving_creates_nothing_but_the_file() {
    let dir = tempfile::tempdir().unwrap();
    save_width(dir.path(), 500).unwrap();
    let names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["audio-width"]);
}
